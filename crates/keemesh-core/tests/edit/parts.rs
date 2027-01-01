//! What has changed between two versions of an entry, and taking back a single
//! part of it (UI-54, SYNC-21a).

use keemesh_core::{
    Error,
    edit::{
        EntryPart, change_entry, delete_icons, differences, is_same_content, members, restore_part,
        restore_version, set_history_limits,
    },
    error::EditProblem,
    kdbx::Limits,
    merge::checksum,
    model::{
        AutoType, Colour, CustomData, Database, Entry, EntryVersion, Field, Group, Time, Unknown,
        Uuid, Value,
    },
    totp::{Setup, store},
    xml,
};

use crate::{
    example::{as_saved, at, attachment, current, database, problem, reopened, uuid},
    maker::Maker,
    rules::check,
    steps::{Kind, Step},
};

fn field(name: &str) -> EntryPart {
    EntryPart::Field(name.into())
}

/// Changes the entry 20 with `change`. The version before is then the last
/// one of its history.
fn changed(database: &mut Database, now: i64, change: impl FnOnce(&mut EntryVersion)) {
    let mut version = current(database, 20).clone();
    change(&mut version);
    assert_eq!(change_entry(database, uuid(20), version, at(now)), Ok(true));
}

fn earlier(database: &Database) -> &[EntryVersion] {
    database.entry(uuid(20)).unwrap().earlier_versions()
}

/// Each kind of change is named by the part to which it belongs. Taking back
/// that part gives the content before, and the change is in the history.
#[test]
fn every_change_has_a_name_and_can_be_taken_back() {
    type Change = fn(&mut EntryVersion);
    let changes: [(EntryPart, Change); 18] = [
        (field("Password"), |v| {
            v.set_field("Password", "new".into(), true)
        }),
        (field("Title"), |v| {
            v.fields.retain(|f| f.name.expose() != "Title")
        }),
        (field("Own"), |v| v.set_field("Own", "".into(), false)),
        (field("PIN"), |v| {
            v.fields.retain(|field| field.name.expose() != "PIN");
        }),
        (field("PIN"), |v| {
            let pin = v.fields.iter_mut().find(|f| f.name.expose() == "PIN");
            pin.unwrap().protected = false;
        }),
        (EntryPart::Attachment("letter".into()), |v| {
            v.set_attachment("letter", attachment("another"));
        }),
        (EntryPart::Attachment("letter".into()), |v| {
            v.attachments.clear()
        }),
        (EntryPart::Attachment("picture".into()), |v| {
            v.set_attachment("picture", attachment("new"));
        }),
        (EntryPart::Tags, |v| v.set_tags(&["one", "two"]).unwrap()),
        (EntryPart::Icon, |v| v.icon = 7.into()),
        (EntryPart::Foreground, |v| {
            v.foreground = Some(Colour::from_rgb([1, 2, 3]))
        }),
        (EntryPart::Background, |v| {
            v.background = Some(Colour::from_rgb([1, 2, 3]))
        }),
        (EntryPart::OverrideUrl, |v| {
            v.override_url = Some("https://example.org/a".into())
        }),
        (EntryPart::QualityCheck, |v| v.quality_check = false.into()),
        (EntryPart::Expiry, |v| {
            v.times.as_mut().unwrap().expires = true.into();
        }),
        (EntryPart::AutoType, |v| {
            v.auto_type = Some(AutoType {
                enabled: false.into(),
                ..AutoType::default()
            });
        }),
        (EntryPart::CustomData, |v| {
            let mut data = CustomData::default();
            data.set(&"plugin".into(), "value".into(), Value::Absent);
            v.custom_data = Some(data);
        }),
        // Several fields at once.
        (EntryPart::OneTimeCode, |v| {
            store_code(v, "GEZDGNBVGY3TQOJQ")
        }),
    ];
    for (part, change) in changes {
        let mut database = database();
        changed(&mut database, 0, |version| {
            version.set_field("PIN", "1234".into(), true);
            version.set_attachment("letter", attachment("content"));
        });
        let before = current(&database, 20).clone();
        changed(&mut database, 10, change);
        let after = current(&database, 20).clone();
        assert_eq!(
            differences(&before, &after).unwrap(),
            std::slice::from_ref(&part)
        );
        assert_eq!(
            differences(&after, &before).unwrap(),
            std::slice::from_ref(&part)
        );
        assert_eq!(differences(&before, &before).unwrap(), []);

        let index = earlier(&database).len() - 1;
        assert_eq!(
            restore_part(&mut database, uuid(20), index, &part, at(20)),
            Ok(true)
        );
        assert!(
            is_same_content(current(&database, 20), &before).unwrap(),
            "{part:?}"
        );
        assert!(earlier(&database).last() == Some(&after));
        assert!(reopened(&database) == as_saved(&database));
        // Once more there is nothing to take back.
        let same = database.clone();
        assert_eq!(
            restore_part(&mut database, uuid(20), index, &part, at(30)),
            Ok(false)
        );
        assert!(database == same);
    }
}

/// Another device has changed the password, this one a little later the notes.
/// After the merge the password of the other device is only in the history.
#[test]
fn the_password_of_another_device_comes_back_without_losing_the_own_notes() {
    let mut database = database();
    let mut other = current(&database, 20).clone();
    other.set_field("Password", "of the other device".into(), true);
    other.times.as_mut().unwrap().last_modified = at(0).into();
    changed(&mut database, 5, |version| {
        version.set_field("Notes", "own".into(), false);
    });
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.history.as_mut().unwrap().versions.push(other);

    let index = earlier(&database).len() - 1;
    let found = differences(&earlier(&database)[index], current(&database, 20)).unwrap();
    assert_eq!(found, [field("Notes"), field("Password")]);
    let count = earlier(&database).len();
    assert_eq!(
        restore_part(&mut database, uuid(20), index, &found[1], at(9)),
        Ok(true)
    );
    let now = current(&database, 20);
    assert_eq!(now.text("Password"), "of the other device");
    assert_eq!(now.text("Notes"), "own");
    assert_eq!(earlier(&database).len(), count + 1);
}

/// The fields come first and then the attachments, each in the order of the
/// names, whatever their order in the entry is.
#[test]
fn the_names_are_in_a_fixed_order() {
    let mut left = EntryVersion::with_uuid(uuid(1));
    for name in ["b", "Title", "a"] {
        left.set_field(name, name.into(), false);
        left.set_attachment(name, attachment(name));
    }
    left.icon = 1.into();
    left.set_tags(&["tag"]).unwrap();
    let right = EntryVersion::with_uuid(uuid(1));
    let file = |name: &str| EntryPart::Attachment(name.into());
    let expected = [
        field("Title"),
        field("a"),
        field("b"),
        file("Title"),
        file("a"),
        file("b"),
        EntryPart::Tags,
        EntryPart::Icon,
    ];
    assert_eq!(differences(&left, &right).unwrap(), expected);
    left.fields.reverse();
    left.attachments.rotate_left(1);
    assert_eq!(differences(&right, &left).unwrap(), expected);
}

fn store_code(version: &mut EntryVersion, key: &str) {
    store(version, &Setup::from_key(key).unwrap()).unwrap();
}

/// The fields of a one-time code are one part, whichever of them differ, and
/// come back together. A field that only looks like one of them is not hidden.
#[test]
fn the_fields_of_a_one_time_code_belong_together() {
    let mut database = database();
    changed(&mut database, 0, |version| {
        store_code(version, "JBSWY3DPEHPK3PXP");
        version.set_field("TimeOtp-Other", "one".into(), false);
        version.set_field("HmacOtp-Counter", "1".into(), false);
    });
    let before = current(&database, 20).clone();
    changed(&mut database, 10, |version| {
        store_code(version, "GEZDGNBVGY3TQOJQ");
        // The key stays in one of the places only, and something else is new.
        version.fields.retain(|field| field.name.expose() != "otp");
        version.set_field("TimeOtp-Period", "60".into(), false);
        version.set_field("TimeOtp-Other", "two".into(), false);
        version.set_field("HmacOtp-Counter", "2".into(), false);
    });
    let after = current(&database, 20).clone();
    let expected = [
        field("HmacOtp-Counter"),
        field("TimeOtp-Other"),
        EntryPart::OneTimeCode,
    ];
    assert_eq!(differences(&before, &after).unwrap(), expected);

    let index = earlier(&database).len() - 1;
    let part = EntryPart::OneTimeCode;
    assert_eq!(
        restore_part(&mut database, uuid(20), index, &part, at(20)),
        Ok(true)
    );
    let now = current(&database, 20);
    assert_eq!(differences(&before, now).unwrap(), expected[..2]);
    for name in ["TimeOtp-Secret-Base32", "TimeOtp-Period", "otp"] {
        assert_eq!(now.text(name), before.text(name), "{name}");
    }
    assert_eq!(now.text("TimeOtp-Other"), "two");
}

/// What the program cannot use is shown as it is, on both sides.
#[test]
fn the_fields_of_an_unusable_code_are_parts_of_their_own() {
    let mut good = EntryVersion::with_uuid(uuid(1));
    store_code(&mut good, "JBSWY3DPEHPK3PXP");
    let mut bad = EntryVersion::with_uuid(uuid(1));
    bad.set_field("otp", "otpauth://nothing".into(), true);
    for (left, right) in [(&good, &bad), (&bad, &good)] {
        let found = differences(left, right).unwrap();
        assert!(!found.contains(&EntryPart::OneTimeCode));
        assert!(found.contains(&field("otp")));
        assert!(found.contains(&field("TimeOtp-Secret-Base32")));
        assert!(
            !members(left, right)
                .unwrap()
                .contains(&EntryPart::OneTimeCode)
        );
    }
}

/// A list of both versions side by side has everything that one of them has, and
/// nothing twice.
#[test]
fn all_fields_and_attachments_of_two_versions_are_listed_once() {
    let file = |name: &str| EntryPart::Attachment(name.into());
    let mut first = EntryVersion::with_uuid(uuid(1));
    for name in ["b", "Title", "both"] {
        first.set_field(name, name.into(), false);
        first.set_attachment(name, attachment(name));
    }
    let mut second = EntryVersion::with_uuid(uuid(1));
    store_code(&mut second, "JBSWY3DPEHPK3PXP");
    for name in ["a", "both"] {
        second.set_field(name, name.into(), false);
        second.set_attachment(name, attachment(name));
    }
    let expected = [
        field("b"),
        field("Title"),
        field("both"),
        field("a"),
        EntryPart::OneTimeCode,
        file("b"),
        file("Title"),
        file("both"),
        file("a"),
    ];
    assert_eq!(members(&first, &second).unwrap(), expected);
    let parts = members(&second, &first).unwrap();
    assert_eq!(parts.len(), expected.len());
    for part in differences(&first, &second).unwrap() {
        assert!(parts.contains(&part), "{part:?}");
    }
    let nothing = EntryVersion::with_uuid(uuid(1));
    assert_eq!(members(&nothing, &nothing).unwrap(), []);
}

/// Other programs can write a file in which several fields have the same name.
#[test]
fn a_repeated_name_is_one_difference() {
    let twice = |values: [&str; 2]| {
        let mut version = EntryVersion::with_uuid(uuid(1));
        version.fields = values
            .map(|value| Field {
                name: "Own".into(),
                value: value.into(),
                protected: false,
                unknown: Unknown::default(),
            })
            .into();
        version
    };
    let (left, right) = (twice(["a", "b"]), twice(["b", "a"]));
    assert_eq!(differences(&left, &right).unwrap(), [field("Own")]);
    assert_eq!(differences(&left, &left).unwrap(), []);

    // The entry cannot get them again one by one, only with the whole version.
    let mut database = database();
    let mut version = left.clone();
    version.uuid = uuid(20);
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.history.as_mut().unwrap().versions.push(version);
    let before = database.clone();
    assert_eq!(
        restore_part(&mut database, uuid(20), 1, &field("Own"), at(0)),
        problem(EditProblem::RepeatedName)
    );
    assert!(database == before);
    assert_eq!(restore_version(&mut database, uuid(20), 1, at(0)), Ok(true));
    assert_eq!(current(&database, 20).fields.len(), 2);
}

/// The entry has got a name since then that the original takes for the one of
/// the earlier version.
#[test]
fn a_part_does_not_come_back_beside_a_similar_name() {
    let mut database = database();
    let mut earlier = current(&database, 20).clone();
    earlier.set_field("Straße", "1".into(), false);
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.current.set_field("Strasse", "2".into(), false);
    entry.history.as_mut().unwrap().versions.push(earlier);
    let before = database.clone();
    assert_eq!(
        restore_part(&mut database, uuid(20), 1, &field("Straße"), at(0)),
        problem(EditProblem::SimilarName)
    );
    assert!(database == before);
    assert_eq!(restore_version(&mut database, uuid(20), 1, at(0)), Ok(true));
}

#[test]
fn a_field_keeps_its_place() {
    let mut database = database();
    let names = |database: &Database| {
        let fields = current(database, 20).fields.iter();
        let names = fields.map(|field| field.name.expose().to_owned());
        names.collect::<Vec<_>>()
    };
    let before = names(&database);
    changed(&mut database, 0, |version| {
        version.set_field("UserName", "another".into(), false);
        version.fields.retain(|field| field.name.expose() != "URL");
    });
    for (part, expected) in [
        (
            field("UserName"),
            ["Title", "UserName", "Password", "Notes"].to_vec(),
        ),
        (
            field("URL"),
            ["Title", "UserName", "Password", "Notes", "URL"].to_vec(),
        ),
    ] {
        assert_eq!(
            restore_part(&mut database, uuid(20), 1, &part, at(1)),
            Ok(true)
        );
        assert_eq!(names(&database), expected);
    }
    assert_eq!(before.len(), 5);
    assert_eq!(current(&database, 20).text("UserName"), "somebody");
}

/// The earlier version has an icon that was deleted in the meantime.
#[test]
fn an_icon_that_is_gone_does_not_come_back() {
    let mut database = database();
    let icon = keemesh_core::edit::add_icon(&mut database, vec![1u8].into(), "", at(0)).unwrap();
    changed(&mut database, 1, |version| {
        version.icon = 3.into();
        version.custom_icon = icon.into();
    });
    changed(&mut database, 2, |version| version.icon = 4.into());
    delete_icons(&mut database, &[icon], None, at(3)).unwrap();
    assert_eq!(
        restore_part(&mut database, uuid(20), 2, &EntryPart::Icon, at(4)),
        Ok(true)
    );
    let now = current(&database, 20);
    assert_eq!((now.icon(), now.custom_icon()), (3, None));
}

#[test]
fn what_does_not_exist_cannot_be_taken_back() {
    let mut database = database();
    let before = database.clone();
    let mut try_with = |entry: u8, index, part: &EntryPart| {
        let result = restore_part(&mut database, uuid(entry), index, part, at(0));
        assert!(database == before);
        result
    };
    let part = field("Title");
    assert_eq!(try_with(20, 1, &part), problem(EditProblem::UnknownVersion));
    assert_eq!(try_with(99, 0, &part), problem(EditProblem::UnknownObject));
    assert_eq!(try_with(2, 0, &part), problem(EditProblem::UnknownObject));
    // Neither version has it.
    assert_eq!(try_with(20, 0, &field("Nobody has it")), Ok(false));
}

/// Takes back one part and checks that nothing else happens.
fn take_back(
    database: &mut Database,
    (entry, index): (Uuid, usize),
    part: &EntryPart,
    now: Time,
) -> Result<bool, Error> {
    let before = database.clone();
    let result = restore_part(database, entry, index, part, now);
    let current = database.entry(entry).unwrap().current.clone();
    let step = Step {
        name: "restore part",
        kind: Kind::Content(entry, Some(Box::new(current))),
        result: result.clone(),
    };
    check(&before, database, &step, now);
    result
}

/// The names of the elements in a version that this program does not know, at
/// all places.
fn unknown_elements(version: &EntryVersion) -> Vec<String> {
    let mut database = Database::new(Group::with_uuid(uuid(1)));
    database.root.entries.push(Entry {
        current: version.clone(),
        history: None,
    });
    let document = xml::write(&database, &Limits::DESKTOP).unwrap().xml;
    let document = String::from_utf8(document.expose().to_vec()).unwrap();
    let parts = document.split("<New").skip(1);
    let mut names: Vec<String> = parts
        .map(|part| part.split(' ').next().unwrap().to_owned())
        .collect();
    names.sort_unstable();
    names
}

/// Every version of every entry in random databases, some of them with
/// everything that other programs could write. Taking back one part after the
/// other leads to the earlier version, each step changes only what it says,
/// and nothing is lost on the way. No value of a version is without a part:
/// whoever changes only that value would be told that there is no change, and
/// it would not be stored.
#[test]
fn all_parts_together_are_the_whole_version() {
    let (taken, refused) = std::thread::scope(|scope| {
        let parts = [0..15, 15..30, 30..45, 45..60];
        let threads = parts.map(|seeds| scope.spawn(|| take_back_everything(seeds)));
        threads
            .map(|thread| thread.join().unwrap())
            .into_iter()
            .fold((0, 0), |sum, own| (sum.0 + own.0, sum.1 + own.1))
    });
    assert!(taken > 1000, "{taken}");
    assert!(refused > 0);
}

/// Returns how many parts were taken back and how many were refused.
fn take_back_everything(seeds: core::ops::Range<u64>) -> (usize, usize) {
    let (mut taken, mut refused) = (0, 0);
    for seed in seeds {
        // Once saved and opened, so that nothing is left of attributes whose
        // value is not there. They have no place in a file.
        let mut database = reopened(&Maker::new(seed, seed % 2 == 1).database(0));
        set_history_limits(&mut database, None, None, at(0));
        let entries: Vec<(Uuid, usize)> = database
            .entries()
            .map(|entry| (entry.uuid(), entry.earlier_versions().len()))
            .collect();
        for (entry, count) in entries {
            for index in 0..count {
                let now = at(20_000 + i64::try_from(index).unwrap());
                let current = |database: &Database| database.entry(entry).unwrap().current.clone();
                let wanted = database.entry(entry).unwrap().earlier_versions()[index].clone();
                let open = differences(&wanted, &current(&database)).unwrap();
                assert_eq!(
                    open.is_empty(),
                    is_same_content(&wanted, &current(&database)).unwrap()
                );
                assert_eq!(open, differences(&current(&database), &wanted).unwrap());

                // A text with characters that XML cannot hold has to be
                // encrypted in the file. What says so is another part, the
                // last one, so such a text can follow only after it.
                let mut later = Vec::new();
                for (number, part) in open.iter().enumerate() {
                    match take_back(&mut database, (entry, index), part, now) {
                        Err(Error::Edit(EditProblem::Characters)) => {
                            refused += 1;
                            later.push(part.clone());
                        }
                        result => {
                            result.unwrap();
                            taken += 1;
                        }
                    }
                    // Attributes that nobody knows belong to the unknown part,
                    // but go with their value. That part can therefore change
                    // earlier, and stay different if only one of the versions
                    // has a value that is no content, such as a default.
                    let is_known = |part: &&EntryPart| **part != EntryPart::Unknown;
                    let rest = differences(&wanted, &current(&database)).unwrap();
                    let expected = later.iter().chain(&open[number + 1..]);
                    let expected: Vec<_> = expected.filter(is_known).collect();
                    let count = rest.iter().filter(is_known).count();
                    assert_eq!(count, expected.len());
                    assert!(expected.iter().all(|part| rest.contains(part)));
                }
                if later.is_empty() {
                    let found = current(&database);
                    assert_eq!(unknown_elements(&wanted), unknown_elements(&found));
                    let is_same = is_same_content(&wanted, &found).unwrap();
                    assert!(is_same || seed % 2 == 1);
                    // The checksum names every value of a version by itself, so
                    // it finds what no part stands for.
                    let checksums = [&wanted, &found].map(|version| checksum(version).unwrap());
                    assert!(!is_same || checksums[0] == checksums[1]);
                }
            }
        }
        // Every version is in the file.
        let saved = reopened(&database);
        for (entry, saved) in database.entries().zip(saved.entries()) {
            assert!(entry.versions().count() == saved.versions().count());
            let mut versions = entry.versions().zip(saved.versions());
            assert!(versions.all(|(version, saved)| is_same_content(version, saved).unwrap()));
        }
        assert!(reopened(&saved) == saved);
    }
    (taken, refused)
}
