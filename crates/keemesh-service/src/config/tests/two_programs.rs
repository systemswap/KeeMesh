//! Two programs with the same configuration. Usually there is only one (CFG-06).

use std::{collections::BTreeSet, process::Command, thread};

use keemesh_platform::files::LockFile;

use super::*;
use crate::{config::document::as_written_here, sync::TargetPlace};

pub(super) const FIRST: &str = "/home/user/First.kdbx";
pub(super) const SECOND: &str = "/home/user/Second.kdbx";

/// Two programs that have started with the same configuration.
pub(super) struct Two {
    pub(super) place: Place,
    one: Program,
    pub(super) other: Program,
}

pub(super) struct Program {
    store: ConfigStore,
    config: Config,
}

impl Program {
    fn start(place: &Place) -> Self {
        let (store, config, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        Self { store, config }
    }

    pub(super) fn change(&mut self, change: impl FnOnce(&mut Config)) {
        change(&mut self.config);
        self.store.save_job(&self.config).run().unwrap();
    }
}

impl Two {
    pub(super) fn with(before: impl FnOnce(&mut Config)) -> Self {
        let place = Place::new();
        Program::start(&place).change(before);
        Self {
            one: Program::start(&place),
            other: Program::start(&place),
            place,
        }
    }

    /// Each of the two changes something, one after the other.
    pub(super) fn change(
        mut self,
        one: impl FnOnce(&mut Config),
        other: impl FnOnce(&mut Config),
    ) -> (Config, Self) {
        self.one.change(one);
        self.other.change(other);
        (self.place.read(), self)
    }
}

fn names(config: &Config) -> Vec<&str> {
    let names = config.databases.iter().map(|it| it.name.as_str());
    names.collect()
}

pub(super) fn both(config: &mut Config) {
    config.register(registered(FIRST, "First"));
    config.register(registered(SECOND, "Second"));
}

fn rescue(number: u64) -> RescueCopy {
    RescueCopy {
        path: format!("/home/user/data/{number}.kdbx").into(),
        time: UNIX_EPOCH + Duration::from_secs(number),
    }
}

fn target(name: &str) -> TargetPlace {
    TargetPlace::LocalPath(Path::new("/media/share").join(name))
}

/// As everybody starts who has no configuration yet.
#[test]
fn two_programs_do_not_take_each_other_what_they_have_written() {
    let place = Place::new();
    let (mut one, mut other) = (Program::start(&place), Program::start(&place));
    one.change(|config| config.register(registered(FIRST, "First")));
    other.change(|config| config.register(registered(SECOND, "Second")));
    assert_eq!(names(&place.read()), ["First", "Second"]);
    // And again, although the first one has never seen the second database.
    one.change(|config| config.settings.theme = Theme::Dark);
    other.change(|config| config.register(registered("/home/user/Third.kdbx", "Third")));
    let found = place.read();
    assert_eq!(names(&found), ["First", "Second", "Third"]);
    assert_eq!(found.settings.theme, Theme::Dark);
}

#[test]
fn what_was_removed_does_not_come_back() {
    let second = Path::new(SECOND);
    let (found, mut two) = Two::with(both).change(
        |config| config.remove(second),
        |config| config.settings.language = Language::German,
    );
    assert_eq!(names(&found), ["First"]);
    // Not even if the other one goes on with it.
    two.other.change(|config| {
        config.register(Registered {
            key_file: Some("/home/user/second.key".into()),
            ..registered(SECOND, "Second")
        });
        config.set_expanded_groups(second, BTreeSet::new());
    });
    assert_eq!(names(&two.place.read()), ["First"]);
    // Whoever opens it anew means it.
    two.one.change(both);
    assert_eq!(names(&two.place.read()), ["First", "Second"]);
}

#[test]
fn a_removal_counts_whoever_was_last() {
    let (found, _) = Two::with(both).change(
        |config| config.register(registered("/home/user/Third.kdbx", "Third")),
        |config| config.remove(Path::new(FIRST)),
    );
    assert_eq!(names(&found), ["Second", "Third"]);
}

#[test]
fn each_setting_counts_on_its_own() {
    let (found, _) = Two::with(both).change(
        |config| {
            config.settings.language = Language::German;
            config.settings.text_size_offset = 2;
            config.window.width = Some(900);
            config.generator.length = 30;
            config.knows_first_note = true;
            config.no_invitation_before = Some(DayText("2028-07-02".to_owned()));
        },
        |config| {
            config.first_day = Some(DayText("2027-01-02".to_owned()));
            config.settings.theme = Theme::Dark;
            // Both have changed it: the last one counts.
            config.settings.text_size_offset = 3;
            config.window.height = Some(700);
            config.generator.exclude = "x".to_owned();
        },
    );
    assert_eq!(found.settings.language, Language::German);
    assert_eq!(found.settings.theme, Theme::Dark);
    assert_eq!(found.settings.text_size_offset, 3);
    let window = Window {
        width: Some(900),
        height: Some(700),
        ..Window::default()
    };
    assert_eq!(found.window, window);
    assert_eq!(found.generator.length, 30);
    assert_eq!(found.generator.exclude, "x");
    assert!(found.knows_first_note);
    let days = [found.first_day, found.no_invitation_before];
    let days = days.map(|day| day.map(|day| day.0));
    assert_eq!(
        days,
        ["2027-01-02", "2028-07-02"].map(|day| Some(day.to_owned()))
    );
}

#[test]
fn a_setting_can_have_its_default_again() {
    let (found, _) = Two::with(|config| config.settings.tree_lines = false).change(
        |config| config.settings.tree_lines = true,
        |config| config.settings.tree_entries = false,
    );
    assert!(found.settings.tree_lines && !found.settings.tree_entries);
}

#[test]
fn a_database_has_its_changes_from_both() {
    let first = Path::new(FIRST);
    let group = Uuid::from_bytes([7; 16]);
    let (found, _) = Two::with(both).change(
        |config| config.set_expanded_groups(first, BTreeSet::from([group])),
        |config| {
            config.register(Registered {
                key_file: Some("/home/user/first.key".into()),
                ..registered(FIRST, "First")
            });
        },
    );
    assert_eq!(found.expanded_groups(first), Some(&BTreeSet::from([group])));
    let key_file = found.databases[0].key_file.as_deref();
    assert_eq!(key_file, Some(Path::new("/home/user/first.key")));
}

#[test]
fn a_new_database_comes_behind_the_one_before_it() {
    let beside = Path::new("/home/user/First 2.kdbx");
    let (found, _) = Two::with(both).change(
        |config| config.register(registered("/home/user/Third.kdbx", "Third")),
        |config| config.register_beside(Path::new(FIRST), beside),
    );
    assert_eq!(names(&found), ["First", "First 2", "Second", "Third"]);
}

/// A note about a rescued state is the only way to its file.
#[test]
fn no_rescued_state_is_forgotten() {
    let first = Path::new(FIRST);
    let note = |number| {
        move |config: &mut Config| {
            config.notes_of(first).rescued.push(rescue(number));
        }
    };
    let before = |config: &mut Config| {
        both(config);
        note(1)(config);
    };
    let (found, mut two) = Two::with(before).change(note(2), |config| {
        note(3)(config);
        // The user has looked after this one.
        config.forget_rescue(first, &rescue(1).path);
    });
    assert_eq!(found.rescued(first), [rescue(2), rescue(3)]);
    // One removes the database and cannot know of the newest state.
    two.one.change(|config| config.remove(first));
    let found = two.place.read();
    assert_eq!(names(&found), ["First", "Second"]);
    assert_eq!(found.rescued(first), [rescue(2), rescue(3)]);

    let (found, _) = Two::with(before).change(|config| config.remove(first), note(4));
    assert_eq!(names(&found), ["Second", "First"]);
    assert_eq!(found.rescued(first), [rescue(1), rescue(4)]);
    let (found, _) = Two::with(before).change(note(5), |config| config.remove(first));
    assert_eq!(names(&found), ["First", "Second"]);
}

/// A message about a save waits for the user, whichever program has it from.
#[test]
fn no_message_is_forgotten() {
    let first = Path::new(FIRST);
    let message = |kind| Message {
        kind,
        file: first.to_owned(),
    };
    let note = |kind| move |config: &mut Config| config.note_message(first, message(kind));
    let before = |config: &mut Config| {
        both(config);
        note(MessageKind::Recreated)(config);
    };
    let (found, _) = Two::with(before).change(note(MessageKind::Merged), |config| {
        note(MessageKind::SavedBeside)(config);
        // The user has read this one.
        config.confirm_message(first, &message(MessageKind::Recreated));
    });
    let kinds = found.messages(first).iter().map(|message| message.kind);
    let kinds: Vec<_> = kinds.collect();
    assert_eq!(kinds, [MessageKind::Merged, MessageKind::SavedBeside]);
}

#[test]
fn each_target_counts_on_its_own() {
    let first = Path::new(FIRST);
    let mut ids = Vec::new();
    let two = Two::with(|config| {
        both(config);
        for name in ["a.kdbx", "b.kdbx", "c.kdbx"] {
            ids.push(config.add_target(first, target(name)).unwrap());
        }
    });
    let (found, _) = two.change(
        |config| {
            config.remove_target(first, ids[0]);
            config.change_target(first, ids[1], |it| it.allows_conversion = true);
        },
        |config| {
            config.change_target(first, ids[0], |it| it.status = Some("synced".into()));
            config.change_target(first, ids[2], |it| it.status = Some("synced".into()));
            config.add_target(first, target("d.kdbx")).unwrap();
        },
    );
    let targets = found.targets(first);
    let places: Vec<_> = targets.iter().map(|it| it.place().clone()).collect();
    assert_eq!(places, ["b.kdbx", "c.kdbx", "d.kdbx"].map(target));
    assert!(targets[0].allows_conversion);
    assert_eq!(targets[1].status(), Some("synced"));
}

/// What is known of the last sync is never about another place than the one that is there.
#[test]
fn a_target_stays_in_one_piece() {
    let first = Path::new(FIRST);
    for is_last in [true, false] {
        let mut id = None;
        let two = Two::with(|config| {
            both(config);
            id = config.add_target(first, target("a.kdbx")).ok();
        });
        let id = id.unwrap();
        let moves = |config: &mut Config| {
            config.change_target(first, id, |it| it.place = target("b.kdbx"));
        };
        let syncs = |config: &mut Config| {
            config.change_target(first, id, |it| {
                it.known.arrived = Some(keemesh_sync::fingerprint::Checksum::of(b"a"));
                it.status = Some("synced".into());
            });
        };
        let (_, two) = if is_last {
            two.change(syncs, moves)
        } else {
            two.change(moves, syncs)
        };
        let document = two.place.json();
        let target = &document["databases"][0]["targets"][0];
        // Written with the separator of the system.
        let moved = Path::new("/media/share").join("b.kdbx");
        assert_eq!(target["path"], moved.to_str().unwrap());
        assert!(target["arrived"].is_null() && target["status"].is_null());
    }
}

/// A database that one has moved is a new one for the other. Nothing of it is missing.
#[test]
fn what_one_has_moved_stays_moved() {
    let (from, to) = (Path::new(FIRST), Path::new("/home/user/Elsewhere.kdbx"));
    let before = |config: &mut Config| {
        both(config);
        config.add_target(from, target("a.kdbx")).unwrap();
    };
    let (found, mut two) = Two::with(before).change(
        |config| config.settings.language = Language::German,
        |config| config.relocate(from, to),
    );
    assert_eq!(names(&found), ["Second", "Elsewhere"]);
    assert_eq!(found.targets(to).len(), 1);
    two.one.change(|config| config.settings.theme = Theme::Dark);
    assert_eq!(names(&two.place.read()), ["Second", "Elsewhere"]);
}

/// The other one comes from a version that knows more.
#[test]
fn what_only_the_other_one_understands_stays() {
    let place = Place::new();
    Program::start(&place).change(both);
    let mut program = Program::start(&place);
    let mut document = place.json();
    document["later"] = json!([1]);
    document["settings"]["later"] = json!({"a": 1});
    document["databases"][0]["later"] = json!(true);
    document["databases"][0]["targets"] = json!([{"kind": "later"}]);
    let list = document["databases"].as_array_mut().unwrap();
    list.push(json!({"kind": "later"}));
    place.put("config.json", &document.to_string());

    program.change(|config| {
        config.settings.theme = Theme::Dark;
        config
            .add_target(Path::new(FIRST), target("a.kdbx"))
            .unwrap();
    });
    let found = place.json();
    assert_eq!(found["later"], json!([1]));
    assert_eq!(found["settings"]["later"], json!({"a": 1}));
    assert_eq!(found["settings"]["theme"], "dark");
    assert_eq!(found["databases"][0]["later"], true);
    let targets = found["databases"][0]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0], json!({"kind": "later"}));
    assert_eq!(found["databases"][2], json!({"kind": "later"}));
}

/// A write that has failed has not happened. The next one makes up for it, whatever the other
/// program has written meanwhile.
#[test]
fn a_failed_write_loses_nothing() {
    let Two {
        place,
        mut one,
        mut other,
    } = Two::with(both);
    one.config.remove(Path::new(FIRST));
    one.config.settings.language = Language::German;
    let full = |_| Err(io::ErrorKind::StorageFull.into());
    one.store.save_job(&one.config).run_with(&full).unwrap_err();
    other.change(|config| config.settings.theme = Theme::Dark);
    one.change(|config| config.window.width = Some(900));
    let found = place.read();
    assert_eq!(names(&found), ["Second"]);
    assert_eq!(found.settings.language, Language::German);
    assert_eq!(found.settings.theme, Theme::Dark);
}

/// While one is writing, the other one waits. If that takes too long, nothing is written.
#[test]
fn two_do_not_write_at_the_same_time() {
    let Two { place, mut one, .. } = Two::with(both);
    let before = place.text("config.json");
    let lock = LockFile::lock(&place.file("config.lock")).unwrap();
    one.config.settings.theme = Theme::Dark;
    let job = one.store.save_job(&one.config);
    let hasty = place.open().0.without_patience();
    let result = { hasty }.save_job(&full()).run();
    assert_eq!(result, Err(Error::Write(io::ErrorKind::ResourceBusy)));
    thread::scope(|scope| {
        let waiting = scope.spawn(|| job.run());
        assert_eq!(place.text("config.json"), before);
        assert!(!waiting.is_finished());
        drop(lock);
        waiting.join().unwrap().unwrap();
    });
    assert_eq!(place.read().settings.theme, Theme::Dark);
}

/// Only then, a file that nobody else has touched is known as such.
#[test]
fn the_document_is_the_same_after_another_round() {
    let first = Path::new("/example/one.kdbx");
    let mut config = full();
    config.add_target(first, target("a.kdbx")).unwrap();
    let mut document = document::Object::new();
    document::write(&mut document, &config);
    assert_eq!(as_written_here(document.clone()), document);
}

const WRITER: &str = "KEEMESH_TEST_WRITER";
const WRITES: usize = 40;

/// The part of the next test that runs in processes of their own: registers one database after
/// the other and removes every second one again.
#[test]
fn writer() {
    let Ok(task) = std::env::var(WRITER) else {
        return;
    };
    let (name, folder) = task.split_once(':').unwrap();
    let paths = AppPaths {
        config: folder.into(),
        data: folder.into(),
        documents: None,
    };
    let (store, config, _) = ConfigStore::open(&paths);
    let mut program = Program { store, config };
    for number in 0..WRITES {
        let path = format!("/home/user/{name}{number}.kdbx");
        program.change(|config| config.register(registered(&path, &format!("{name}{number}"))));
        if number % 2 == 1 {
            program.change(|config| config.remove(Path::new(&path)));
        }
    }
}

#[test]
fn two_processes_that_write_all_the_time_lose_nothing() {
    let place = Place::new();
    thread::scope(|scope| {
        for name in ["a", "b"] {
            let task = format!("{name}:{}", place.paths.config.to_str().unwrap());
            scope.spawn(move || {
                let mut command = Command::new(std::env::current_exe().unwrap());
                command.args(["--exact", "config::tests::two_programs::writer"]);
                let output = command.env(WRITER, task).output().unwrap();
                assert!(output.status.success(), "{output:?}");
            });
        }
    });
    let expected = ["a", "b"].map(|name| {
        let numbers = (0..WRITES).step_by(2);
        numbers.map(move |number| format!("{name}{number}"))
    });
    let expected: BTreeSet<String> = expected.into_iter().flatten().collect();
    let found = place.read();
    let found: BTreeSet<String> = names(&found).into_iter().map(str::to_owned).collect();
    assert_eq!(found, expected);
}
