//! The setup of the user survives (CFG-01 to CFG-07).

mod conversion;
mod each_field;
mod messages;
mod moved;
#[cfg(unix)]
mod odd_files;
#[cfg(unix)]
mod power;
mod targets;
mod two_programs;

use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use keemesh_core::generator::CharacterGroup;
use keemesh_platform::{AppPaths, testing::TestFolder};
use serde_json::{Value, json};

use super::*;
use crate::error::Error;

struct Place {
    folder: TestFolder,
    paths: AppPaths,
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let paths = AppPaths {
            config: folder.path().join("config"),
            data: folder.path().join("data"),
            documents: None,
        };
        Self { folder, paths }
    }

    /// A place with a file of this content.
    fn with(content: &str) -> Self {
        let place = Self::new();
        place.put("config.json", content);
        place
    }

    fn put(&self, name: &str, content: &str) {
        fs::create_dir_all(&self.paths.config).unwrap();
        fs::write(self.file(name), content).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths.config.join(name)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.text("config.json")).unwrap()
    }

    /// Without the file that is there only for its lock.
    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.paths.config).unwrap();
        let name =
            |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name().into_string().unwrap();
        let mut names: Vec<String> = entries.map(name).collect();
        names.retain(|name| name != "config.lock");
        names.sort();
        names
    }

    fn open(&self) -> (ConfigStore, Config, ConfigNotice) {
        ConfigStore::open(&self.paths)
    }

    /// The configuration that the next start finds.
    fn read(&self) -> Config {
        self.open().1
    }
}

fn registered(path: impl Into<PathBuf>, name: &str) -> Registered {
    Registered {
        name: name.into(),
        path: path.into(),
        key_file: None,
    }
}

/// A configuration in which nothing has its default.
fn full() -> Config {
    let mut config = Config {
        settings: Settings {
            language: Language::German,
            theme: Theme::Dark,
            colour_scheme: "mountain-lake".to_owned(),
            layout: Layout::Wide,
            lock_after_minutes: None,
            lock_with_screen: false,
            clear_clipboard_after_seconds: 30,
            save_automatically: false,
            text_size_offset: 4,
            tree_lines: false,
            tree_entries: false,
            sort_tree_by_title: true,
        },
        knows_first_note: true,
        first_day: Some(DayText("2027-01-02".to_owned())),
        no_invitation_before: Some(DayText("2028-07-02".to_owned())),
        databases: vec![
            registered("/example/one.kdbx", "One"),
            Registered {
                key_file: Some("/example/two.key".into()),
                ..registered("/example/two.kdbx", "Two \u{201C}quoted\u{201D}")
            },
        ],
        window: Window {
            width: Some(1200),
            height: Some(800),
            tree_width: Some(250),
            list_height: Some(300),
        },
        ..Config::default()
    };
    config.generator.length = 77;
    config.generator.groups.set(CharacterGroup::Space, true);
    config.generator.groups.set(CharacterGroup::Digits, false);
    config.generator.also_include = "\u{E4}".into();
    config.generator.exclude = "xyz".into();
    config.generator.no_repetition = true;
    let one = Path::new("/example/one.kdbx");
    let group = |number| Uuid::from_bytes([number; 16]);
    config.set_expanded_groups(one, BTreeSet::from([group(1), group(0xAB)]));
    config.notes_of(one).rescued.push(RescueCopy {
        path: "/example/data/one (KeeMesh 1).kdbx".into(),
        time: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    });
    for kind in [
        MessageKind::SavedBeside,
        MessageKind::Merged,
        MessageKind::Recreated,
    ] {
        let file = "/example/one.kdbx".into();
        config.note_message(one, Message { kind, file });
    }
    let mut remarks = keemesh_core::file::Remarks::default();
    remarks.document.unreadable_values = 3;
    config.note_finding(one, crate::Finding::of(&remarks));
    config.allow_conversion(Path::new("/example/two.kdbx"));
    config
}

#[test]
fn the_first_start_writes_nothing() {
    let place = Place::new();
    let (_, config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Fine);
    assert_eq!(config, Config::default());
    assert!(config.settings.save_automatically && config.settings.lock_with_screen);
    assert!(config.settings.tree_lines && config.settings.tree_entries);
    assert!(!config.settings.sort_tree_by_title);
    assert!(!place.paths.config.exists());
}

#[test]
fn everything_comes_back() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    store.save_job(&full()).run().unwrap();
    let (_, config, notice) = place.open();
    assert_eq!(config, full());
    assert_eq!(notice, ConfigNotice::Fine);
    assert_eq!(place.names(), ["config.json"]);
    let content = place.json();
    assert_eq!(content["schema"], 1);
    assert_eq!(content["knows_first_note"], true);
    assert_eq!(content["first_day"], "2027-01-02");
    assert_eq!(content["no_invitation_before"], "2028-07-02");
    assert_eq!(
        content["settings"],
        json!({
            "language": "de", "theme": "dark", "colour_scheme": "mountain-lake",
            "layout": "wide", "lock_min": null,
            "text_size_offset": 4, "tree_lines": false, "tree_entries": false,
            "sort_tree_by_title": true,
            "lock_with_screen": false, "clear_clipboard_s": 30,
            "save_automatically": false,
        })
    );
    let two = &content["databases"][1];
    assert_eq!(two["working_copy"], "/example/two.kdbx");
    assert_eq!(two["key_file"], "/example/two.key");
    assert_eq!(two["allow_conversion"], true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&place.file("config.json")), 0o600);
        assert_eq!(mode(&place.paths.config), 0o700);
    }
}

#[cfg(unix)]
#[test]
fn a_path_that_is_no_text_comes_back() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    let path = PathBuf::from(OsString::from_vec(b"/example/\xFF\xFE.kdbx".to_vec()));
    config.register(registered(path.clone(), "Odd"));
    store.save_job(&config).run().unwrap();
    assert_eq!(place.read().databases[0].path, path);
}

#[test]
fn what_is_unknown_stays() {
    let place = Place::with(
        r#"{ "schema": 1, "later": [1, {"a": null}],
             "settings": { "language": "fr", "lock_on_standby": false, "lock_min": 7 },
             "window": { "maximized": true },
             "generator": { "kind": "words" },
             "databases": [
               { "working_copy": "/example/a.kdbx", "name": "A", "counter": 42,
                 "targets": [ { "kind": "webdav" } ] },
               { "id": "something without a file" },
               { "working_copy": "/example/b.kdbx", "name": "B", "counter": 7 } ] }"#,
    );
    let (mut store, mut config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Fine);
    assert_eq!(config.settings.language, Language::Automatic);
    assert_eq!(config.settings.lock_after_minutes, Some(7));
    // A field that is missing has its default.
    assert!(config.settings.save_automatically && config.settings.lock_with_screen);
    assert!(config.settings.tree_lines && config.settings.tree_entries);
    assert!(!config.settings.sort_tree_by_title);
    assert_eq!(config.databases.len(), 2);

    config.settings.theme = Theme::Light;
    config.remove(Path::new("/example/b.kdbx"));
    config.register(registered("/example/c.kdbx", "C"));
    for _ in 0..2 {
        store.save_job(&config).run().unwrap();
        let content = place.json();
        assert_eq!(content["later"], json!([1, {"a": null}]));
        // Not understood, and not changed by the user either.
        assert_eq!(content["settings"]["language"], "fr");
        assert_eq!(content["settings"]["lock_on_standby"], false);
        assert_eq!(content["settings"]["theme"], "light");
        assert_eq!(content["window"]["maximized"], true);
        assert_eq!(content["generator"]["kind"], "words");
        let databases = content["databases"].as_array().unwrap();
        assert_eq!(databases.len(), 3);
        assert_eq!(databases[0]["counter"], 42);
        assert_eq!(databases[0]["targets"], json!([{ "kind": "webdav" }]));
        assert_eq!(databases[1]["name"], "C");
        assert_eq!(databases[1]["counter"], Value::Null);
        assert_eq!(databases[2], json!({ "id": "something without a file" }));
    }
    config.settings.language = Language::English;
    store.save_job(&config).run().unwrap();
    assert_eq!(place.json()["settings"]["language"], "en");
}

#[test]
fn one_wrong_value_takes_nothing_else_with_it() {
    let place = Place::with(
        r#"{ "schema": 1, "window": 7,
             "settings": { "language": 3, "theme": "dark", "lock_min": "x", "lock_with_screen": 0,
                           "clear_clipboard_s": -1, "save_automatically": "no", "tree_lines": 0,
                           "tree_entries": "all",
                           "sort_tree_by_title": 1 },
             "generator": { "length": 100000, "digits": 1, "exclude": "abc" },
             "databases": [ null, 5, { "name": "no file" }, { "working_copy": "" },
               { "working_copy": "/example/a.kdbx", "name": 5, "key_file": [],
                 "expanded_groups": [ "zz", "0102", "01010101010101010101010101010101" ],
                 "rescued": [ {}, { "path": "/example/r.kdbx" } ] },
               { "working_copy": "/example/a.kdbx", "name": "twice" } ] }"#,
    );
    let config = place.read();
    let settings = Settings {
        theme: Theme::Dark,
        ..Settings::default()
    };
    assert_eq!(config.settings, settings);
    assert_eq!(config.window, Window::default());
    assert_eq!(config.generator.length, generator::MAX_LENGTH);
    assert_eq!(config.generator.exclude, "abc");
    assert_eq!(
        config.generator.groups,
        generator::Settings::default().groups
    );
    assert_eq!(config.databases, [registered("/example/a.kdbx", "a")]);
    let path = Path::new("/example/a.kdbx");
    let groups = config.expanded_groups(path).unwrap();
    assert_eq!(*groups, BTreeSet::from([Uuid::from_bytes([1; 16])]));
    assert_eq!(config.rescued(path).len(), 1);
}

/// Whoever asks for the day learns that there is something, and it stays in the
/// file until there is another one.
#[test]
fn a_day_that_cannot_be_read_is_not_a_missing_one() {
    let text = |text: &str| Some(DayText(text.to_owned()));
    for (written, expected) in [
        (json!("2027-01-02"), text("2027-01-02")),
        (json!("soon"), text("soon")),
        (json!(""), text("")),
        (json!(20_270_102), text("20270102")),
        (json!({ "year": 2027 }), text("{\"year\":2027}")),
        (json!(null), None),
    ] {
        let content = json!({ "schema": 1, "first_day": written, "no_invitation_before": written });
        let place = Place::with(&content.to_string());
        let (mut store, mut config, _) = place.open();
        assert_eq!(config.first_day, expected, "{written}");
        assert_eq!(config.no_invitation_before, expected, "{written}");
        config.settings.theme = Theme::Dark;
        store.save_job(&config).run().unwrap();
        assert_eq!(place.json()["first_day"], written);
        config.no_invitation_before = text("2028-07-02");
        store.save_job(&config).run().unwrap();
        assert_eq!(place.json()["no_invitation_before"], "2028-07-02");
    }
    assert_eq!(Place::with("{ \"schema\": 1 }").read().first_day, None);
}

#[test]
fn times_stay_in_their_range() {
    for (lock, clipboard, expected) in [
        (json!(0), json!(0), (Some(1), 5)),
        (json!(1), json!(5), (Some(1), 5)),
        (json!(120), json!(120), (Some(120), 120)),
        (json!(121), json!(4_000_000_000_u32), (Some(120), 120)),
        (json!(null), json!(12), (None, 12)),
        // Does not fit: the default.
        (json!(1_u64 << 40), json!(1.5), (Some(5), 12)),
    ] {
        let settings = json!({ "lock_min": lock, "clear_clipboard_s": clipboard });
        let place = Place::with(&json!({ "schema": 1, "settings": settings }).to_string());
        let found = place.read().settings;
        let found = (
            found.lock_after_minutes,
            found.clear_clipboard_after_seconds,
        );
        assert_eq!(found, expected, "{settings}");
    }
}

#[test]
fn the_size_of_the_texts_stays_in_its_range() {
    for (written, expected) in [
        (json!(-2), -2),
        (json!(3), 3),
        (json!(6), 6),
        (json!(-3), -2),
        (json!(7), 6),
        (json!(u64::MAX), 6),
        (json!(i64::MIN), -2),
        // Makes no sense: the default.
        (json!("2"), 0),
        (json!(1.5), 0),
        (json!(null), 0),
    ] {
        let settings = json!({ "text_size_offset": written });
        let place = Place::with(&json!({ "schema": 1, "settings": settings }).to_string());
        assert_eq!(
            place.read().settings.text_size_offset,
            expected,
            "{written}"
        );
    }
    let place = Place::with("{ \"schema\": 1 }");
    assert_eq!(place.read().settings.text_size_offset, 0);
}

/// What a damaged file can look like.
const DAMAGED: [&str; 7] = [
    "",
    "\0\0\0\0",
    "{ \"schema\": 1, \"settings\": {",
    "[]",
    "{}",
    "{ \"schema\": 0 }",
    "{ \"schema\": \"1\" }",
];

#[test]
fn a_damaged_file_gives_way_to_the_backup() {
    for damaged in DAMAGED {
        let place = Place::new();
        let (mut store, _, _) = place.open();
        store.save_job(&full()).run().unwrap();
        fs::rename(place.file("config.json"), place.file("config.json.bak")).unwrap();
        place.put("config.json", damaged);

        let (mut store, config, notice) = place.open();
        let kept = Some(place.file("config.damaged-1.json"));
        assert_eq!(notice, ConfigNotice::BackupUsed { kept }, "{damaged}");
        assert_eq!(config, full());
        assert_eq!(place.text("config.damaged-1.json"), damaged);
        // The backup stays until there is something better.
        store.save_job(&config).run().unwrap();
        let (_, config, notice) = place.open();
        assert_eq!((config, notice), (full(), ConfigNotice::Fine));
        let names = ["config.damaged-1.json", "config.json", "config.json.bak"];
        assert_eq!(place.names(), names);
    }
}

#[test]
fn without_a_backup_the_program_starts_anew() {
    for damaged in DAMAGED {
        let place = Place::with(damaged);
        let (mut store, config, notice) = place.open();
        let kept = place.file("config.damaged-1.json");
        assert_eq!(notice, ConfigNotice::Lost { kept: kept.clone() });
        assert_eq!(config, Config::default());
        store.save_job(&full()).run().unwrap();
        assert_eq!(place.read(), full());
        assert_eq!(fs::read_to_string(kept).unwrap(), damaged);

        // A second time, and the backup is damaged as well.
        place.put("config.json", damaged);
        place.put("config.json.bak", damaged);
        let (_, _, notice) = place.open();
        let kept = place.file("config.damaged-2.json");
        assert_eq!(notice, ConfigNotice::Lost { kept });
        assert_eq!(place.names().len(), 3);
    }
}

#[test]
fn a_missing_file_gives_way_to_the_backup() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    store.save_job(&full()).run().unwrap();
    fs::rename(place.file("config.json"), place.file("config.json.bak")).unwrap();
    let (_, config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::BackupUsed { kept: None });
    assert_eq!(config, full());
    // Only a damaged backup is left.
    place.put("config.json.bak", "?");
    let (_, _, notice) = place.open();
    let kept = place.file("config.json.damaged-1.bak");
    assert_eq!(notice, ConfigNotice::Lost { kept });
}

/// Every piece of a file is either damaged or, without the end of its last
/// line, the whole configuration.
#[test]
fn a_file_that_was_cut_off_is_noticed() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    store.save_job(&full()).run().unwrap();
    let whole = place.text("config.json");
    for (end, _) in whole.char_indices() {
        let place = Place::with(&whole[..end]);
        let (_, config, notice) = place.open();
        if end < whole.len() - 1 {
            assert!(matches!(notice, ConfigNotice::Lost { .. }), "{end}");
        } else {
            assert_eq!(config, full());
        }
    }
}

#[test]
fn the_last_version_becomes_the_backup() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    for length in [10, 11, 12] {
        config.generator.length = length;
        store.save_job(&config).run().unwrap();
    }
    let backup: Value = serde_json::from_str(&place.text("config.json.bak")).unwrap();
    assert_eq!(backup["generator"]["length"], 11);
    assert_eq!(place.json()["generator"]["length"], 12);
    // The same once more must not make both the same.
    store.save_job(&config).run().unwrap();
    let backup: Value = serde_json::from_str(&place.text("config.json.bak")).unwrap();
    assert_eq!(backup["generator"]["length"], 11);
}

/// Another program has damaged the file while this one was running. The
/// damaged content does not become the backup.
#[test]
fn damage_during_the_run_does_not_reach_the_backup() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    store.save_job(&config).run().unwrap();
    config.generator.length = 11;
    store.save_job(&config).run().unwrap();
    let backup = place.text("config.json.bak");
    place.put("config.json", "damaged");
    config.generator.length = 12;
    store.save_job(&config).run().unwrap();
    assert_eq!(place.text("config.json.bak"), backup);
    assert_eq!(place.text("config.damaged-1.json"), "damaged");
    assert_eq!(place.read(), config);
}

/// A save writes two files. Whatever step fails, the next start finds the old
/// or the new configuration without a word.
#[test]
fn an_error_at_any_step_leaves_a_configuration() {
    let steps = Cell::new(0);
    for number in 0.. {
        let place = Place::new();
        let (mut store, old, _) = place.open();
        store.save_job(&old).run().unwrap();
        steps.set(0);
        let fail = |_| {
            steps.set(steps.get() + 1);
            if steps.get() == number + 1 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        let result = store.save_job(&full()).run_with(&fail);
        let (_, found, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        if number == steps.get() {
            result.unwrap();
            assert_eq!(found, full());
            break;
        }
        assert_eq!(result, Err(Error::Write(io::ErrorKind::StorageFull)));
        assert!(found == old || found == full(), "step {number}");
        assert!(
            place
                .names()
                .iter()
                .all(|name| name.starts_with("config.json"))
        );
        store.save_job(&full()).run().unwrap();
        assert_eq!(place.read(), full());
    }
    assert!(steps.get() >= 14, "{}", steps.get());
}

#[test]
fn a_newer_version_is_used_and_never_written() {
    let newer = r#"{ "schema": 2, "settings": { "theme": "dark" }, "new": 1 }"#;
    let place = Place::with(newer);
    let (mut store, config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Newer);
    assert_eq!(config.settings.theme, Theme::Dark);
    assert_eq!(store.save_job(&config).run(), Err(Error::NewerConfig));
    assert_eq!(place.text("config.json"), newer);

    // It appears while this version is running.
    let place = Place::new();
    let (mut store, config, _) = place.open();
    store.save_job(&config).run().unwrap();
    place.put("config.json", newer);
    assert_eq!(store.save_job(&full()).run(), Err(Error::NewerConfig));
    assert_eq!(place.text("config.json"), newer);

    // Only the backup is left of it.
    let place = Place::with("damaged");
    place.put("config.json.bak", newer);
    let (mut store, config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Newer);
    assert_eq!(store.save_job(&config).run(), Err(Error::NewerConfig));
    assert_eq!(place.text("config.json.bak"), newer);
}

/// Something is there, but nobody knows what. It could be the whole setup.
#[test]
fn what_cannot_be_read_is_not_replaced() {
    for name in ["config.json", "config.json.bak"] {
        let place = Place::new();
        fs::create_dir_all(place.file(name)).unwrap();
        let (mut store, config, notice) = place.open();
        assert!(matches!(notice, ConfigNotice::Unreadable(_)), "{notice:?}");
        assert_eq!(config, Config::default());
        // Also if it can be read a moment later.
        fs::remove_dir(place.file(name)).unwrap();
        place.put(name, r#"{ "schema": 1 }"#);
        let result = store.save_job(&full()).run();
        assert!(matches!(result, Err(Error::Write(_))), "{result:?}");
        assert_eq!(place.names(), [name]);
        assert_eq!(place.text(name), r#"{ "schema": 1 }"#);
    }
}

#[test]
fn an_older_job_never_wins() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    config.generator.length = 10;
    let first = store.save_job(&config);
    config.generator.length = 20;
    let second = store.save_job(&config);
    second.run().unwrap();
    first.run().unwrap();
    assert_eq!(place.read().generator.length, 20);
}

#[cfg(unix)]
#[test]
fn a_link_to_the_configuration_stays() {
    let place = Place::with(r#"{ "schema": 1 }"#);
    let real = place.folder.path().join("elsewhere.json");
    fs::rename(place.file("config.json"), &real).unwrap();
    std::os::unix::fs::symlink(&real, place.file("config.json")).unwrap();
    let (mut store, _, _) = place.open();
    store.save_job(&full()).run().unwrap();
    assert_eq!(fs::read_link(place.file("config.json")).unwrap(), real);
    assert_eq!(place.read(), full());
}

#[test]
fn a_database_is_in_the_list_once() {
    let mut config = Config::default();
    let (one, two) = (
        Path::new("/example/one.kdbx"),
        Path::new("/example/two.kdbx"),
    );
    config.register(registered(one, "One"));
    config.register(registered(two, "Two"));
    config.register(Registered {
        key_file: Some("/example/key".into()),
        ..registered(one, "Other")
    });
    let names = |config: &Config| {
        let names = config
            .databases
            .iter()
            .map(|database| database.name.clone());
        names.collect::<Vec<_>>()
    };
    assert_eq!(names(&config), ["Other", "Two"]);

    // The second state stands behind the first one, with the same key file.
    let group = BTreeSet::from([Uuid::from_bytes([1; 16])]);
    config.set_expanded_groups(one, group.clone());
    let beside = Path::new("/example/one (KeeMesh 1).kdbx");
    for _ in 0..2 {
        config.register_beside(one, beside);
        assert_eq!(names(&config), ["Other", "one (KeeMesh 1)", "Two"]);
    }
    assert_eq!(config.databases[1].key_file, Some("/example/key".into()));
    assert_eq!(config.expanded_groups(beside), Some(&group));
    config.register_beside(
        Path::new("/example/gone.kdbx"),
        Path::new("/example/new.kdbx"),
    );
    assert_eq!(names(&config).last().unwrap(), "new");

    config.remove(one);
    assert_eq!(names(&config), ["one (KeeMesh 1)", "Two", "new"]);
    assert_eq!(config.expanded_groups(one), None);
}

#[test]
fn a_tree_that_was_closed_is_not_a_new_one() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    let path = Path::new("/example/one.kdbx");
    config.register(registered(path, "One"));
    store.save_job(&config).run().unwrap();
    assert_eq!(place.read().expanded_groups(path), None);
    config.set_expanded_groups(path, BTreeSet::new());
    store.save_job(&config).run().unwrap();
    assert_eq!(place.read().expanded_groups(path), Some(&BTreeSet::new()));
}

/// A rescued state is not forgotten at the end of the program.
#[test]
fn rescued_states_are_remembered() {
    let place = Place::new();
    let database = place.folder.path().join("example.kdbx");
    let mut session = crate::testing::open(&database);
    crate::testing::add(&mut session, "Mail");
    let rescued = session.rescue_job(&place.paths).unwrap().run().unwrap();

    let (mut store, mut config, _) = place.open();
    assert!(config.rescued(&database).is_empty());
    // Also if the database was taken from the start page while it was open.
    config.note_rescue(&database, &rescued);
    assert_eq!(config.databases, [registered(&database, "example")]);
    store.save_job(&config).run().unwrap();

    let mut config = place.read();
    let [copy] = config.rescued(&database) else {
        panic!("{config:?}");
    };
    let copy = copy.clone();
    assert_eq!(copy.path, rescued.path());
    let distance = rescued.time().duration_since(copy.time).unwrap();
    assert!(distance < Duration::from_secs(1));
    assert_eq!(
        databases_in_data_folder(&place.paths),
        std::slice::from_ref(&copy.path)
    );
    config.forget_rescue(&database, &copy.path);
    assert!(config.rescued(&database).is_empty());
    assert!(copy.path.exists());
}

#[test]
fn databases_in_the_data_folder_are_found() {
    let place = Place::new();
    assert!(databases_in_data_folder(&place.paths).is_empty());
    fs::create_dir_all(place.paths.data.join("folder.kdbx")).unwrap();
    for name in [
        "b.kdbx",
        "a.KDBX",
        "note.txt",
        "kdbx",
        ".b.kdbx.0123456789abcdef.keemesh.tmp",
    ] {
        fs::write(place.paths.data.join(name), "").unwrap();
    }
    let found = databases_in_data_folder(&place.paths);
    let expected = ["a.KDBX", "b.kdbx"].map(|name| place.paths.data.join(name));
    assert_eq!(found, expected);
}
