//! A version can be in the result in a fuller form. Whatever a side has must be
//! in it all the same.

use super::*;
use crate::model::{CustomData, CustomDataItem};

fn attribute(value: &str) -> Unknown {
    let mut unknown = Unknown::default();
    let attribute = Attribute {
        name: "note".into(),
        value: value.into(),
    };
    unknown.add_attribute(attribute).unwrap();
    unknown
}

/// Both sides have the same version of the entry 10. The file of the remote one
/// lacks some of it, that of the local one something else.
fn sides_with_two_forms() -> (Database, Database) {
    let form = |is_local: bool| {
        let mut entry = entry(10, "same", 5);
        let version = &mut entry.current;
        version.custom_data = Some(CustomData {
            items: vec![CustomDataItem {
                key: Some("key".into()),
                last_modified: if is_local {
                    at(3).into()
                } else {
                    Value::Absent
                },
                ..CustomDataItem::default()
            }],
            unknown: Unknown::default(),
        });
        if is_local {
            version.quality_check = false.into();
            version.unknown = attribute("version");
        } else {
            version.fields[1].unknown = attribute("field");
        }
        entry
    };
    let sides = [true, false].map(|is_local| {
        Database::new(group(1, vec![form(is_local), entry(11, "", 5)], Vec::new()))
    });
    let [local, remote] = sides;
    (local, remote)
}

#[test]
fn every_part_of_a_fuller_form_is_needed() {
    let sides = sides_with_two_forms();
    assert!(is_proven(&sides, |merged| {
        let current = &entry_mut(merged, 10).current;
        assert!(!current.is_quality_checked() && !current.fields[1].unknown.is_empty());
    }));
    type Falsify = fn(&mut EntryVersion);
    let cases: [(&str, Falsify); 7] = [
        ("the quality", |own| own.quality_check = Value::Absent),
        ("an attribute", |own| own.unknown = Unknown::default()),
        ("the value of an attribute", |own| {
            own.unknown = attribute("other")
        }),
        ("an attribute of a field", |own| {
            own.fields[1].unknown = Unknown::default();
        }),
        ("the time of an item", |own| {
            let data = own.custom_data.as_mut().unwrap();
            data.items[0].last_modified = Value::Absent;
        }),
        ("a mark", |own| own.fields[0].protected = false),
        ("the content", |own| {
            own.set_field("PIN", "1111".into(), true)
        }),
    ];
    for (what, falsify) in cases {
        let is_proven = is_proven(&sides, |merged| {
            falsify(&mut entry_mut(merged, 10).current);
        });
        assert!(!is_proven, "{what}");
    }
}

/// If one side has both forms, it has them for a reason.
#[test]
fn a_side_with_two_forms_needs_both() {
    let (mut local, mut remote) = sides_with_two_forms();
    let poorer = &mut remote.entry_mut(uuid(10)).unwrap().current;
    poorer.fields[1].unknown = Unknown::default();
    let poorer = poorer.clone();
    let history = &mut local.entry_mut(uuid(10)).unwrap().history;
    history.as_mut().unwrap().versions.push(poorer);
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        assert_eq!(entry_mut(merged, 10).earlier_versions().len(), 1);
    }));
    assert!(!is_proven(&sides, |merged| entry_mut(merged, 10).history = None));
}

/// A device has deleted an icon, and the other one still needs it. The earlier version
/// gets its reference back, and then the current one is the only form without an icon.
#[test]
fn one_of_two_forms_gets_its_icon_back() {
    let poorer = version(10, "same", 5);
    let mut fuller = poorer.clone();
    fuller.unknown = attribute("version");
    let mut with_icon = fuller.clone();
    with_icon.custom_icon = uuid(90).into();
    let side = |current: EntryVersion, earlier: EntryVersion| {
        let mut entry = entry(10, "", 5);
        entry.current = current;
        entry.history.as_mut().unwrap().versions.push(earlier);
        Database::new(group(1, vec![entry], Vec::new()))
    };
    let mut local = side(poorer, fuller.clone());
    records(&mut local).push(record(90, 3));
    let mut remote = side(fuller, with_icon);
    remote.meta.custom_icons = Some(CustomIcons {
        icons: vec![CustomIcon {
            uuid: Some(uuid(90)),
            last_modified: at(4).into(),
            ..CustomIcon::default()
        }],
        unknown: Unknown::default(),
    });
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        let entry = entry_mut(merged, 10);
        assert!(!entry.current.unknown.is_empty());
        assert_eq!(entry.earlier_versions()[0].custom_icon(), Some(uuid(90)));
    }));
    assert!(!is_proven(&sides, |merged| {
        let entry = entry_mut(merged, 10);
        entry.current.unknown = Unknown::default();
        entry.history.as_mut().unwrap().versions[0].unknown = Unknown::default();
    }));
}

/// An earlier version can be there in a fuller form as well.
#[test]
fn an_earlier_version_in_a_fuller_form() {
    let (mut local, mut remote) = sides_with_two_forms();
    for database in [&mut local, &mut remote] {
        let entry = database.entry_mut(uuid(10)).unwrap();
        let old = core::mem::replace(&mut entry.current, version(10, "newer", 8));
        entry.history.as_mut().unwrap().versions.push(old);
    }
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        let versions = entry_mut(merged, 10).earlier_versions();
        assert!(versions.len() == 1 && !versions[0].is_quality_checked());
    }));
    assert!(!is_proven(&sides, |merged| {
        let history = entry_mut(merged, 10).history.as_mut().unwrap();
        history.versions[0].quality_check = Value::Absent;
    }));
}

/// Without a history, a version that the other side has replaced goes like every
/// other one, also if it is there in another form.
#[test]
fn a_replaced_version_without_a_history() {
    let (mut local, mut remote) = sides_with_two_forms();
    for database in [&mut local, &mut remote] {
        database.meta.history_max_items = 0.into();
    }
    let entry = local.entry_mut(uuid(10)).unwrap();
    let old = core::mem::replace(&mut entry.current, version(10, "newer", 8));
    entry.history.as_mut().unwrap().versions.push(old);
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        assert!(entry_mut(merged, 10).earlier_versions().is_empty());
        assert_eq!(merged.log, Log::default());
    }));
}

/// An entry that came back after its deletion gets a later time. It is still the
/// same version, and a file can lack something of it as well. If that were not
/// proven, both files could never be merged again.
#[test]
fn an_entry_that_came_back_in_a_fuller_form() {
    for has_local_record in [false, true] {
        let (mut local, mut remote) = sides_with_two_forms();
        let side = if has_local_record {
            &mut local
        } else {
            &mut remote
        };
        records(side).push(record(10, 7));
        let sides = (local, remote);
        assert!(is_proven(&sides, |merged| {
            let current = &entry_mut(merged, 10).current;
            assert_eq!(changed(current), Some(at(8)));
            assert!(!current.is_quality_checked() && !current.fields[1].unknown.is_empty());
        }));
        assert!(!is_proven(&sides, |merged| {
            entry_mut(merged, 10).current.quality_check = Value::Absent;
        }));
        assert!(!is_proven(&sides, |merged| {
            entry_mut(merged, 10).current.fields[1].unknown = Unknown::default();
        }));
    }
}

/// Without its protection, a version can be the current one and an earlier one of
/// the same second as well. Both are in the result then, and each has its own
/// marks.
#[test]
fn a_form_that_is_there_with_and_without_protection() {
    let mut open = version(10, "same", 5);
    for field in &mut open.fields {
        field.protected = false;
    }
    let fuller = EntryVersion {
        unknown: attribute("version"),
        ..open.clone()
    };
    let database = |current: EntryVersion, earlier: EntryVersion| {
        let versions = vec![earlier];
        let history = Some(History {
            versions,
            ..History::default()
        });
        Database::new(group(1, vec![Entry { current, history }], Vec::new()))
    };
    let local = database(open, version(10, "same", 5));
    let remote = database(version(10, "old", 3), fuller);
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        let entry = entry_mut(merged, 10);
        assert!(!entry.current.unknown.is_empty() && !entry.current.fields[0].protected);
        let earlier = entry.earlier_versions().last().unwrap();
        assert!(!earlier.unknown.is_empty() && earlier.fields[0].protected);
    }));
    assert!(!is_proven(&sides, |merged| {
        let history = entry_mut(merged, 10).history.as_mut().unwrap();
        for field in &mut history.versions.last_mut().unwrap().fields {
            field.protected = false;
        }
    }));
}
