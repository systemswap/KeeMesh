//! The sync targets and what is remembered of them (CFG-07). What is lost costs
//! a loading. What is wrong would cost data.

use keemesh_sync::{
    fingerprint::{Checksum, Fingerprint, Known, SaveMark, Sent, SentFile},
    target::{Attributes, Look, Moment, Version},
};

use super::*;
use crate::sync::{TargetId, TargetPlace};

const DATABASE: &str = "/example/one.kdbx";

fn sum(number: u8) -> Checksum {
    Checksum::of(&[number])
}

/// Everything that can be known, with numbers that need every digit.
pub(super) fn known() -> Known {
    let moment = |seconds, nanoseconds| Moment::new(seconds, nanoseconds);
    Known {
        fingerprint: Some(Fingerprint {
            look: Look {
                attributes: Attributes {
                    size: Some(u64::MAX),
                    modified: moment(1_800_000_000, 1),
                    changed: moment(-5, 999_999_999),
                    id: Some(u128::MAX - 7),
                    version: Some(Version {
                        value: "\"a\\b\"".into(),
                        is_weak: true,
                    }),
                },
                clock: moment(1_800_000_001, 120_000_000),
            },
            seen_at: moment(1_799_999_998, 7),
            checksum: sum(1),
            is_old_format: true,
        }),
        arrived: Some(sum(2)),
        includes: Some(sum(3)),
        sent: Some(Sent {
            files: [0xA5, 9]
                .map(|byte| SentFile {
                    mark: SaveMark::from_bytes([byte; 32]),
                    checksum: sum(byte),
                })
                .into(),
            included_in: sum(4),
        }),
    }
}

/// A configuration with one database, one target, and everything about it.
fn with_target() -> (Config, TargetId) {
    let mut config = Config::default();
    config.register(registered(DATABASE, "One"));
    let place = TargetPlace::LocalPath("/example/share/\u{E4} \"x\".kdbx".into());
    let id = config.add_target(Path::new(DATABASE), place).unwrap();
    config.change_target(Path::new(DATABASE), id, |target| {
        target.overwrites_directly = true;
        target.allows_other_clock = true;
        target.allows_conversion = true;
        target.mount_point = Some("/example".into());
        target.known = known();
        target.status = Some("synced".into());
        target.last = Some(UNIX_EPOCH + Duration::from_secs(1_800_000_002));
    });
    let since = Some(UNIX_EPOCH + Duration::from_secs(1_800_000_003));
    config.notes_of(Path::new(DATABASE)).pending_since = since;
    (config, id)
}

/// The document that [`with_target`] becomes.
fn document() -> (Place, Value) {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    store.save_job(&with_target().0).run().unwrap();
    let document = place.json();
    (place, document)
}

fn only_target(config: &Config) -> &Target {
    let [target] = config.targets(Path::new(DATABASE)) else {
        panic!("one target");
    };
    target
}

fn version_of(known: &Known) -> Option<&Version> {
    let look = &known.fingerprint.as_ref()?.look;
    look.attributes.version.as_ref()
}

#[test]
fn everything_about_a_target_comes_back() {
    let (place, document) = document();
    let config = place.read();
    let target = only_target(&config);
    // Without the comparison of the targets, which uses the document itself.
    assert!(target.overwrites_directly && target.allows_other_clock && target.allows_conversion);
    assert_eq!(target.mount_point, Some("/example".into()));
    assert_eq!(target.status(), Some("synced"));
    let last = UNIX_EPOCH + Duration::from_secs(1_800_000_002);
    assert_eq!(target.last_synced(), Some(last));
    assert_eq!(format!("{:?}", target.known), format!("{:?}", known()));
    let (version, expected) = (version_of(&target.known).unwrap(), known());
    let expected = version_of(&expected).unwrap();
    assert_eq!(version.value, expected.value);
    assert_eq!(version.is_weak, expected.is_weak);
    let expected = TargetPlace::LocalPath("/example/share/\u{E4} \"x\".kdbx".into());
    assert_eq!(target.place(), &expected);
    let since = config.pending_since(Path::new(DATABASE));
    assert_eq!(since, Some(last + Duration::from_secs(1)));
    assert_eq!(document["databases"][0]["targets"][0]["kind"], "local");

    // It is the same after another round, and without a fingerprint.
    let (mut store, mut config, _) = place.open();
    store.save_job(&config).run().unwrap();
    assert_eq!(place.json(), document);
    let id = only_target(&config).id();
    let database = Path::new(DATABASE);
    config.change_target(database, id, |target| target.known = Known::default());
    store.save_job(&config).run().unwrap();
    let known = only_target(&place.read()).known.clone();
    assert!(known.fingerprint.is_none() && known.arrived.is_none() && known.includes.is_none());
    assert!(known.sent.is_none());
}

/// What was sent is known as a whole or not at all: with a part of it, a file could seem
/// to come from somebody else, and with a wrong one from here.
#[test]
fn what_was_sent_is_complete_or_forgotten() {
    let (place, document) = document();
    let sent = |document: &Value| document["databases"][0]["targets"][0]["sent"].clone();
    let good = sent(&document);
    let (file, included_in) = (&good["files"][0], &good["included_in"]);
    let (mark, checksum) = (&file["mark"], &file["checksum"]);
    for (is_known, value) in [
        (true, good.clone()),
        (false, Value::Null),
        (false, json!([])),
        (false, json!({ "files": [file] })),
        (false, json!({ "included_in": included_in })),
        (false, json!({ "files": file, "included_in": included_in })),
        (
            false,
            json!({ "files": [file, 7], "included_in": included_in }),
        ),
        (false, json!({ "files": [file], "included_in": "ab" })),
        (
            false,
            json!({ "files": [{ "mark": mark }], "included_in": included_in }),
        ),
        (
            false,
            json!({ "files": [{ "checksum": checksum }], "included_in": included_in }),
        ),
        (
            false,
            json!({ "files": [file, { "mark": "ab", "checksum": checksum }], "included_in": included_in }),
        ),
    ] {
        let mut changed = document.clone();
        changed["databases"][0]["targets"][0]["sent"] = value.clone();
        place.put("config.json", &changed.to_string());
        let known = only_target(&place.read()).known.clone();
        assert_eq!(known.sent.is_some(), is_known, "{value}");
        assert!(known.fingerprint.is_some() && known.includes.is_some());
    }
    // It does not need a fingerprint: of the first file only a part can have arrived.
    let mut changed = document.clone();
    changed["databases"][0]["targets"][0]["fingerprint"] = Value::Null;
    place.put("config.json", &changed.to_string());
    let known = only_target(&place.read()).known.clone();
    assert!(known.sent.is_some() && known.includes.is_none());
}

/// What a target does not tell is remembered as such.
#[test]
fn what_a_target_does_not_tell_comes_back() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    let (mut config, id) = with_target();
    config.change_target(Path::new(DATABASE), id, |target| {
        let fingerprint = target.known.fingerprint.as_mut().unwrap();
        fingerprint.look = Look {
            attributes: Attributes {
                size: None,
                modified: None,
                changed: None,
                id: None,
                version: None,
            },
            clock: None,
        };
    });
    store.save_job(&config).run().unwrap();
    let read = place.read();
    let fingerprint = |config| only_target(config).known.fingerprint.clone();
    let [read, expected] = [&read, &config].map(|config| format!("{:?}", fingerprint(config)));
    assert_eq!(read, expected);
}

/// A part of a fingerprint is none. Every part, missing and with every kind of
/// wrong value. Only the time of this device may be missing.
#[test]
fn an_incomplete_fingerprint_says_nothing() {
    let (place, document) = document();
    let names: Vec<String> = document["databases"][0]["targets"][0]["fingerprint"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(names.len(), 10);
    let wrong = [
        json!([]),
        json!({}),
        json!(-1),
        json!(1.5),
        json!("no value\u{0}"),
    ];
    for name in &names {
        let mut variants = vec![None];
        variants.extend(wrong.iter().cloned().map(Some));
        for variant in variants {
            let mut changed = document.clone();
            let target = &mut changed["databases"][0]["targets"][0];
            let fingerprint = target["fingerprint"].as_object_mut().unwrap();
            match variant.clone() {
                None => fingerprint.remove(name),
                Some(value) => fingerprint.insert(name.clone(), value),
            };
            assert_ne!(changed, document);
            place.put("config.json", &changed.to_string());
            let config = place.read();
            let target = only_target(&config);
            let known = &target.known;
            if name == "version" && matches!(variant, Some(Value::String(_))) {
                // This one is any text.
                assert!(known.fingerprint.is_some());
                continue;
            }
            let what = format!("{name}: {variant:?}");
            if name == "seen_at" {
                assert_only_the_time_is_missing(known, &what);
                continue;
            }
            assert!(known.fingerprint.is_none(), "{what}");
            // They belong to it.
            assert!(known.arrived.is_none() && known.includes.is_none());
            // The target itself is still there.
            assert_eq!(target.status(), Some("synced"));
        }
    }
}

/// Without the time of this device the attributes prove nothing. Everything else is
/// still known: that there was a file, and which working copy includes it.
fn assert_only_the_time_is_missing(read: &Known, what: &str) {
    let mut expected = known();
    let fingerprint = expected.fingerprint.as_mut().unwrap();
    fingerprint.seen_at = None;
    assert_eq!(format!("{read:?}"), format!("{expected:?}"), "{what}");
}

/// Written by an earlier version, which did not note the time of this device, or by
/// a later one, which notes more.
#[test]
fn a_fingerprint_of_another_version_is_read() {
    let (place, document) = document();
    let database = Path::new(DATABASE);
    for is_earlier in [true, false] {
        let mut changed = document.clone();
        let fingerprint = &mut changed["databases"][0]["targets"][0]["fingerprint"];
        let fingerprint = fingerprint.as_object_mut().unwrap();
        if is_earlier {
            fingerprint.remove("seen_at").unwrap();
        } else {
            fingerprint.insert("later".to_owned(), json!({ "a": [1] }));
        }
        place.put("config.json", &changed.to_string());
        let (mut store, mut config, _) = place.open();
        let target = only_target(&config);
        let id = target.id();
        if is_earlier {
            assert_only_the_time_is_missing(&target.known, "an earlier version");
        } else {
            assert_eq!(format!("{:?}", target.known), format!("{:?}", known()));
        }
        // With the next sync it is known. What the later version has noted belonged
        // to the look before.
        config.change_target(database, id, |target| target.known = known());
        store.save_job(&config).run().unwrap();
        assert_eq!(place.json(), document);
    }
}

#[test]
fn a_wrong_checksum_is_none() {
    let (place, document) = document();
    let good = sum(2).to_string();
    for (name, value) in [
        ("arrived", json!(good[1..])),
        ("arrived", json!(good.to_uppercase() + "0")),
        ("includes", json!("")),
        ("includes", json!(7)),
        ("includes", Value::Null),
    ] {
        let mut changed = document.clone();
        changed["databases"][0]["targets"][0][name] = value.clone();
        place.put("config.json", &changed.to_string());
        let config = place.read();
        let known = &only_target(&config).known;
        assert!(known.fingerprint.is_some());
        let (wrong, right) = match name {
            "arrived" => (known.arrived, known.includes),
            _ => (known.includes, known.arrived),
        };
        assert!(wrong.is_none(), "{name}: {value}");
        assert!(right.is_some());
    }
}

/// Moments and numbers in a form that this program does not write.
#[test]
fn numbers_have_one_form() {
    let (place, document) = document();
    for (name, value) in [
        ("written", "1800000000"),
        ("written", "1800000000.1"),
        ("written", "1800000000.0000000001"),
        ("written", "1800000000.+00000001"),
        ("written", ".000000001"),
        ("written", "99999999999999999999.000000001"),
        ("clock", "x.000000001"),
        ("file_id", ""),
        ("file_id", "+f"),
        ("file_id", "fffffffffffffffffffffffffffffffff"),
        ("file_id", "0x1"),
    ] {
        let mut changed = document.clone();
        changed["databases"][0]["targets"][0]["fingerprint"][name] = json!(value);
        place.put("config.json", &changed.to_string());
        let known = only_target(&place.read()).known.clone();
        assert!(known.fingerprint.is_none(), "{name}: {value}");
    }
}

/// Written by a later version, which knows other kinds and more settings.
#[test]
fn targets_that_are_unknown_stay() {
    let (place, mut document) = document();
    let targets = &mut document["databases"][0]["targets"];
    targets[0]["rules"] = json!(["home"]);
    let others = [
        json!({ "id": "x", "kind": "webdav", "url": "https://example.org" }),
        json!({ "kind": "local", "path": "/example/without a number" }),
        json!(7),
    ];
    targets.as_array_mut().unwrap().extend(others.clone());
    place.put("config.json", &document.to_string());
    let (mut store, mut config, _) = place.open();
    let id = only_target(&config).id();
    let database = Path::new(DATABASE);
    let new = TargetPlace::LocalPath("/example/new".into());
    config.add_target(database, new).unwrap();
    config.change_target(database, id, |target| target.allows_other_clock = false);
    for _ in 0..2 {
        store.save_job(&config).run().unwrap();
        let document = place.json();
        let targets = document["databases"][0]["targets"].as_array().unwrap();
        assert_eq!(targets.len(), 5);
        assert_eq!(targets[0]["rules"], json!(["home"]));
        assert_ne!(targets[0]["allow_other_clock"], true);
        assert_eq!(targets[1]["path"], "/example/new");
        assert_eq!(targets[2..], others);
    }
    // Only what the user removes goes away.
    config.remove_target(database, id);
    store.save_job(&config).run().unwrap();
    let document = place.json();
    let targets = document["databases"][0]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 4);
    assert_eq!(targets[0]["path"], "/example/new");
    // They are still there without any other target, and after the next start.
    let (mut store, mut config, _) = place.open();
    let id = only_target(&config).id();
    config.remove_target(database, id);
    store.save_job(&config).run().unwrap();
    assert_eq!(place.json()["databases"][0]["targets"], json!(others));
}

/// Two targets with one number would get the knowledge of each other.
#[test]
fn a_number_belongs_to_one_target() {
    let (place, mut document) = document();
    let targets = document["databases"][0]["targets"].as_array_mut().unwrap();
    let mut copy = targets[0].clone();
    copy["path"] = json!("/example/copied by hand");
    targets.push(copy);
    place.put("config.json", &document.to_string());
    let config = place.read();
    let expected = TargetPlace::LocalPath("/example/share/\u{E4} \"x\".kdbx".into());
    assert_eq!(only_target(&config).place(), &expected);
}

/// It is shown, or it stands for a text that is.
#[test]
fn a_state_is_a_code() {
    let (place, document) = document();
    let long = "a".repeat(65);
    for (value, expected) in [
        (json!("target-later-1"), Some("target-later-1")),
        (json!(""), None),
        (json!("Synced"), None),
        (json!("a b"), None),
        (json!("\u{E4}"), None),
        (json!(long), None),
        (json!(1), None),
    ] {
        let mut changed = document.clone();
        changed["databases"][0]["targets"][0]["status"] = value;
        place.put("config.json", &changed.to_string());
        assert_eq!(only_target(&place.read()).status(), expected);
    }
}

#[cfg(unix)]
#[test]
fn the_place_of_a_target_need_not_be_text() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    config.register(registered(DATABASE, "One"));
    let path = PathBuf::from(OsString::from_vec(b"/example/F\xE4milie.kdbx".to_vec()));
    let target = TargetPlace::LocalPath(path);
    config
        .add_target(Path::new(DATABASE), target.clone())
        .unwrap();
    store.save_job(&config).run().unwrap();
    assert_eq!(only_target(&place.read()).place(), &target);
}

/// The new file lacks what the old one has. If it counted as sent, it would
/// replace that at the targets.
#[test]
fn a_file_beside_knows_nothing_of_the_targets() {
    let (mut config, id) = with_target();
    let (original, beside) = (Path::new(DATABASE), Path::new("/example/beside.kdbx"));
    config.register_beside(original, beside);
    let [target] = config.targets(beside) else {
        panic!("one target");
    };
    assert_eq!(target.id(), id);
    assert_eq!(target.place(), only_target(&config).place());
    assert!(target.known.arrived.is_none() && target.known.includes.is_none());
    assert!(target.known.sent.is_none());
    // Without this, a file that has disappeared would be created again.
    assert!(target.known.fingerprint.is_some());
    assert_eq!(target.status(), Some("pending"));
    assert_eq!(target.last_synced(), only_target(&config).last_synced());
    assert!(config.pending_since(beside).is_some());
    // The old one stays as it is.
    assert_eq!(config.notes[original], with_same_id(id).notes[original]);
    config.remove(original);
    assert!(config.targets(original).is_empty());
    assert_eq!(config.targets(beside).len(), 1);
}

fn with_same_id(id: TargetId) -> Config {
    let (mut config, other) = with_target();
    config.change_target(Path::new(DATABASE), other, |target| target.id = id);
    config
}

/// A value of another target must not say that they are the same.
#[test]
fn targets_differ_in_everything() {
    let (config, id) = with_target();
    let changes: [fn(&mut Target); 14] = [
        |it| it.place = TargetPlace::LocalPath("/other".into()),
        |it| it.overwrites_directly = false,
        |it| it.allows_other_clock = false,
        |it| it.allows_conversion = false,
        |it| it.mount_point = None,
        |it| it.known.arrived = None,
        |it| it.known.includes = Some(sum(9)),
        |it| it.known.fingerprint = None,
        |it| it.known.sent = None,
        |it| it.known.sent.as_mut().unwrap().files.truncate(1),
        |it| it.known.fingerprint.as_mut().unwrap().is_old_format = false,
        |it| it.known.fingerprint.as_mut().unwrap().seen_at = None,
        |it| it.status = None,
        |it| it.last = None,
    ];
    for change in changes {
        let mut other = config.clone();
        assert_eq!(other, config);
        other.change_target(Path::new(DATABASE), id, change);
        assert_ne!(other, config);
    }
}
