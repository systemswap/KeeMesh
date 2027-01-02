//! Every single thing that the configuration remembers, changed by one program while
//! another one changes something else (CFG-05).

use keemesh_sync::fingerprint::Checksum;

use super::{targets::known, *};
use crate::sync::{TargetId, TargetPlace};

const ONE: &str = "/example/one.kdbx";
const TWO: &str = "/example/two.kdbx";

fn id(number: u8) -> TargetId {
    TargetId(Uuid::from_bytes([number; 16]))
}

fn add_target(config: &mut Config, database: &str, number: u8) {
    let place = format!("/example/share/{number}.kdbx");
    let database = Path::new(database);
    config
        .add_target(database, TargetPlace::LocalPath(place.into()))
        .unwrap();
    config.notes_of(database).targets.last_mut().unwrap().id = id(number);
}

fn on_target(config: &mut Config, number: u8, change: impl FnOnce(&mut Target)) {
    config.change_target(Path::new(ONE), id(number), change);
}

/// Everything at once, with targets for all kinds of changes.
fn before(config: &mut Config) {
    *config = full();
    for number in 1..=6 {
        add_target(config, ONE, number);
    }
    add_target(config, TWO, 7);
    config.notes_of(Path::new(TWO)).pending_since = Some(UNIX_EPOCH + Duration::from_secs(5));
}

fn copy(number: u64) -> RescueCopy {
    RescueCopy {
        path: format!("/example/data/{number}.kdbx").into(),
        time: UNIX_EPOCH + Duration::from_secs(number),
    }
}

type Change = (&'static str, fn(&mut Config));

/// Changes that have nothing to do with each other.
const CHANGES: &[Change] = &[
    ("language", |it| it.settings.language = Language::English),
    ("theme", |it| it.settings.theme = Theme::Light),
    ("scheme", |it| it.settings.colour_scheme = "other".into()),
    ("layout", |it| it.settings.layout = Layout::Compact),
    ("lock", |it| it.settings.lock_after_minutes = Some(7)),
    ("screen", |it| it.settings.lock_with_screen = true),
    ("clipboard", |it| {
        it.settings.clear_clipboard_after_seconds = 99
    }),
    ("saving", |it| it.settings.save_automatically = true),
    ("text size", |it| it.settings.text_size_offset = -1),
    ("lines", |it| it.settings.tree_lines = true),
    ("entries", |it| it.settings.tree_entries = true),
    ("sorting", |it| it.settings.sort_tree_by_title = false),
    ("first note", |it| it.knows_first_note = false),
    ("width", |it| it.window.width = Some(901)),
    ("height", |it| it.window.height = None),
    ("tree width", |it| it.window.tree_width = Some(211)),
    ("list height", |it| it.window.list_height = Some(222)),
    ("length", |it| it.generator.length = 12),
    ("groups", |it| {
        it.generator.groups.set(CharacterGroup::Digits, true)
    }),
    ("include", |it| it.generator.also_include = "+".into()),
    ("exclude", |it| it.generator.exclude = String::new()),
    ("repetition", |it| it.generator.no_repetition = false),
    ("a new database", |it| {
        it.register(registered("/example/new.kdbx", "New"))
    }),
    ("key file", |it| {
        it.find(Path::new(ONE)).unwrap().key_file = Some("/example/1".into())
    }),
    ("name", |it| {
        it.find(Path::new(ONE)).unwrap().name = "Another".into()
    }),
    ("expanded", |it| {
        it.set_expanded_groups(Path::new(ONE), BTreeSet::new())
    }),
    ("rescued", |it| {
        it.notes_of(Path::new(ONE)).rescued.push(copy(8))
    }),
    ("rescue confirmed", |it| {
        it.notes_of(Path::new(ONE))
            .rescued
            .retain(|it| *it == copy(8))
    }),
    ("message", |it| it.note_message(Path::new(TWO), message())),
    ("message confirmed", |it| {
        let first = it.messages(Path::new(ONE))[0].clone();
        it.confirm_message(Path::new(ONE), &first);
    }),
    ("finding", |it| {
        it.note_finding(Path::new(ONE), None);
    }),
    ("former", |it| {
        it.notes_of(Path::new(ONE)).former.push(FormerFile {
            path: "/example/former.kdbx".into(),
            content: Checksum::of(b"former"),
        });
    }),
    ("conversion", |it| it.allow_conversion(Path::new(ONE))),
    ("pending", |it| {
        it.notes_of(Path::new(ONE)).pending_since = Some(UNIX_EPOCH)
    }),
    ("pending no more", |it| {
        it.notes_of(Path::new(TWO)).pending_since = None
    }),
    ("a new target", |it| add_target(it, TWO, 9)),
    ("removed target", |it| {
        it.remove_target(Path::new(ONE), id(1))
    }),
    ("permission", |it| {
        on_target(it, 2, |it| it.allows_other_clock = true)
    }),
    ("last sync", |it| {
        on_target(it, 3, |it| {
            it.known = known();
            it.status = Some("synced".into());
            it.last = Some(UNIX_EPOCH + Duration::from_secs(77));
        });
    }),
    ("sending", |it| {
        on_target(it, 4, |it| it.known.sent = known().sent)
    }),
    ("server", |it| {
        on_target(it, 5, |it| {
            it.place = server();
        });
    }),
    ("direct", |it| {
        on_target(it, 6, |it| it.overwrites_directly = true)
    }),
];

/// A place on a server with a note of where its password is kept.
fn server() -> TargetPlace {
    let target = json!({
        "id": "0b".repeat(16), "kind": "webdav", "user": "maria", "secret": "0c".repeat(16),
        "addresses": [{"address": "https://example.org/a.kdbx"}],
    });
    let document = json!({"databases": [{"working_copy": ONE, "targets": [target]}]});
    let config = document::read(document.as_object().unwrap());
    let place = config.targets(Path::new(ONE))[0].place().clone();
    assert!(place.server().unwrap().secret.is_some());
    place
}

fn message() -> Message {
    Message {
        kind: MessageKind::Recreated,
        file: TWO.into(),
    }
}

/// Without the order, which is only for the eye.
fn sorted(mut config: Config) -> Config {
    config
        .databases
        .sort_by(|one, other| one.path.cmp(&other.path));
    for notes in config.notes.values_mut() {
        notes.targets.sort_by_key(|target| target.id);
        notes.rescued.sort_by_key(|copy| copy.time);
        notes.messages.sort_by_key(|message| format!("{message:?}"));
    }
    config.notes.retain(|_, notes| *notes != Notes::default());
    config
}

/// The document after these changes, as it is in the file.
fn document_after(changes: &[fn(&mut Config)]) -> document::Object {
    let mut config = Config::default();
    before(&mut config);
    for change in changes {
        change(&mut config);
    }
    let mut document = document::Object::new();
    document::write(&mut document, &config);
    document
}

/// One program has written its change, and the other one comes with its own.
#[test]
fn each_change_survives_beside_each_other_one() {
    let known = document_after(&[]);
    let after: Vec<_> = CHANGES.iter().map(|it| document_after(&[it.1])).collect();
    for (found, (one, change)) in after.iter().zip(CHANGES) {
        assert!(*found != known, "{one} changes nothing");
        for (own, (other, change_other)) in after.iter().zip(CHANGES) {
            if one == other {
                continue;
            }
            let merged = document::read(&merge::merge(&known, own, found));
            let expected = document::read(&document_after(&[*change, *change_other]));
            assert_eq!(sorted(merged), sorted(expected), "{one}, then {other}");
        }
    }
}

/// Puts a value that this version does not know into every object of a document.
fn add_unknown(value: &mut Value, count: &mut usize) {
    match value {
        Value::Object(object) => {
            for inner in object.values_mut() {
                add_unknown(inner, count);
            }
            object.insert("from later".to_owned(), json!({"a": [1, null]}));
            *count += 1;
        }
        Value::Array(list) => {
            for inner in list {
                add_unknown(inner, count);
            }
        }
        _ => {}
    }
}

fn count_unknown(value: &Value) -> usize {
    match value {
        Value::Object(object) => {
            let inner: usize = object
                .iter()
                .filter(|(name, _)| *name != "from later")
                .map(|(_, inner)| count_unknown(inner))
                .sum();
            inner + usize::from(object.contains_key("from later"))
        }
        Value::Array(list) => list.iter().map(count_unknown).sum(),
        _ => 0,
    }
}

/// A newer version has left something in every object, and this one changes one thing.
#[test]
fn what_a_newer_version_has_written_stays_whatever_is_changed() {
    for (name, change) in CHANGES {
        let place = Place::new();
        let (mut store, mut config, _) = place.open();
        before(&mut config);
        store.save_job(&config).run().unwrap();
        let mut document = place.json();
        let mut count = 0;
        add_unknown(&mut document, &mut count);
        place.put("config.json", &document.to_string());
        let (mut store, mut config, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        change(&mut config);
        store.save_job(&config).run().unwrap();
        // A target that is gone and a finding that is over take their own with them. In a
        // list of values that only come and go, each one is written anew.
        let expected = match *name {
            "finding" | "removed target" => 1,
            "rescued" | "rescue confirmed" => 1,
            "message confirmed" => 3,
            _ => 0,
        };
        let lost = count - count_unknown(&place.json());
        assert_eq!(lost, expected, "{name}: of {count}");
    }
}
