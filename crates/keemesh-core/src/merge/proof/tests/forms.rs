//! Versions that are the same although their files differ. The proof must not
//! fail for them: such an entry could never be merged again.

use super::*;

/// The version with the icon 90 and with an attribute at the reference to it.
fn with_attribute(mut version: EntryVersion, value: &str) -> EntryVersion {
    version.custom_icon = uuid(90).into();
    let attribute = Attribute {
        name: "note".into(),
        value: value.into(),
    };
    let attributes = Attributes::new(vec![attribute]).unwrap();
    let unknown = &mut version.unknown;
    let set = unknown.set_value_attributes(CUSTOM_ICON.into(), attributes);
    set.unwrap();
    version
}

/// The other side has replaced a version and has the reference to a deleted icon
/// in its history, with attributes. No history is kept, so this list is the only
/// place where the version can be found.
#[test]
fn a_replaced_version_with_the_reference_to_a_deleted_icon() {
    let mut sides = sides();
    let earlier = with_attribute(version(10, "older", 5), "x");
    let entry = sides.0.entry_mut(uuid(10)).unwrap();
    entry.current = version(10, "newest", 7);
    entry.history.as_mut().unwrap().versions = vec![earlier];
    sides.1.entry_mut(uuid(10)).unwrap().current = version(10, "older", 5);
    records(&mut sides.1).push(record(90, 9));
    sides.1.meta.history_max_items = 0.into();
    sides.1.meta.settings_changed = at(9).into();
    assert!(is_proven(&sides, |merged| {
        assert_eq!(merged.log, Log::default());
        assert!(entry_mut(merged, 10).earlier_versions().is_empty());
    }));
}

/// A history can have versions of the same second with the same icon that
/// differ in nothing but the attributes of the reference to it. The proof must
/// find each of them, also if it was moved on the other side.
#[test]
fn versions_that_differ_only_in_an_attribute_of_the_icon() {
    let forms = ["a", "b", "c", "d", "e"];
    let forms = forms.map(|value| with_attribute(version(10, "first", 1), value));
    let moved = |mut version: EntryVersion| {
        version.times.as_mut().unwrap().location_changed = at(3).into();
        version
    };
    for own in &forms {
        let mut sides = sides();
        let history = |versions: Vec<EntryVersion>| {
            Some(History {
                versions,
                ..History::default()
            })
        };
        sides.0.entry_mut(uuid(10)).unwrap().history = history(vec![own.clone()]);
        let both = forms.clone().map(moved).into();
        sides.1.entry_mut(uuid(10)).unwrap().history = history(both);
        assert!(is_proven(&sides, |merged| {
            assert_eq!(versions_mut(merged).len(), 6);
        }));
        assert!(!is_proven(&sides, |merged| {
            let is_other = |version: &EntryVersion| {
                differences(version, own).is_ok_and(|parts| !parts.is_empty())
            };
            versions_mut(merged).retain(is_other);
        }));
    }
}

/// An icon that is gone takes the references to it with it, and a mark for
/// protection spreads. Nothing of that is a loss.
#[test]
fn what_a_merge_may_change_in_a_version() {
    let mut sides = sides();
    records(&mut sides.1).push(record(90, 9));
    assert!(is_proven(&sides, |merged| {
        assert_eq!(entry_mut(merged, 11).current.custom_icon(), None);
    }));
    // A reference to an icon that is not there is one.
    assert!(!is_proven(&sides, |merged| {
        entry_mut(merged, 11).current.custom_icon = uuid(90).into();
    }));
    let mut same = version(10, "older", 5);
    same.fields[1].protected = false;
    sides.1.entry_mut(uuid(10)).unwrap().current = same;
    assert!(is_proven(&sides, |merged| {
        let entry = entry_mut(merged, 10);
        assert!(entry.current.fields[1].protected);
        assert!(entry.earlier_versions().is_empty());
    }));
}

fn attribute(name: &str) -> Attributes {
    let attribute = Attribute {
        name: name.into(),
        value: "True".into(),
    };
    Attributes::new(vec![attribute]).unwrap()
}

/// Another program can write attributes at values that are no content, or say of
/// a value that it is encrypted in the file. The next one may not write them
/// again, and no time tells that. Such versions are the same.
#[test]
fn versions_with_attributes_that_are_no_content() {
    type Add = fn(&mut EntryVersion);
    let cases: [Add; 7] = [
        |own| {
            let set = own
                .unknown
                .set_value_attributes(PREVIOUS_PARENT.into(), attribute("x"));
            set.unwrap();
        },
        |own| {
            own.previous_parent = uuid(3).into();
            let set = own
                .unknown
                .set_value_attributes(PREVIOUS_PARENT.into(), attribute("x"));
            set.unwrap();
        },
        |own| {
            let unknown = &mut own.times.as_mut().unwrap().unknown;
            let set = unknown.set_value_attributes(LOCATION_CHANGED.into(), attribute("x"));
            set.unwrap();
        },
        |own| {
            let unknown = &mut own.times.as_mut().unwrap().unknown;
            let set = unknown.set_value_attributes(LAST_ACCESSED.into(), attribute("x"));
            set.unwrap();
        },
        |own| {
            let set = own
                .unknown
                .set_value_attributes("IconID".into(), attribute(PROTECTED));
            set.unwrap();
        },
        |own| {
            let unknown = &mut own.fields[0].unknown;
            let set = unknown.set_value_attributes("Key".into(), attribute(PROTECTED));
            set.unwrap();
        },
        |own| {
            own.attachments[0].content = Attachment::new(SecretBytes::from(b"older".to_vec()), true)
        },
    ];
    for (number, add) in cases.into_iter().enumerate() {
        for changed_later in [0, 1] {
            let mut sides = sides();
            let mut with_more = version(10, "older", 5);
            add(&mut with_more);
            // The same content a second later, and no room for both versions.
            with_more.times.as_mut().unwrap().last_modified = at(5 + changed_later).into();
            sides.1.entry_mut(uuid(10)).unwrap().current = with_more;
            for meta in [&mut sides.0.meta, &mut sides.1.meta] {
                meta.history_max_items = 1.into();
            }
            for database in [&mut sides.0, &mut sides.1] {
                let history = &mut database.entry_mut(uuid(10)).unwrap().history;
                history.as_mut().unwrap().versions = vec![version(10, "first", 1)];
            }
            for (one, other) in [(&sides.0, &sides.1), (&sides.1, &sides.0)] {
                let merged = merge(one, other).unwrap();
                assert_eq!(merged.log, Log::default(), "{number}");
                for side in [one, other] {
                    let again = merge(&merged.database, side).unwrap();
                    assert!(again.database == merged.database, "{number}");
                    assert!(again.local.is_empty(), "{number}");
                }
            }
        }
    }
}

/// The other program has not protected the fields of a version that the current
/// one replaced. No history is kept, so the version goes with its marks.
#[test]
fn the_marks_of_a_version_that_nobody_keeps() {
    let mut sides = sides();
    let entry = sides.0.entry_mut(uuid(10)).unwrap();
    entry.current = version(10, "newest", 7);
    let mut earlier = version(10, "older", 5);
    earlier.fields[1].protected = false;
    entry.history.as_mut().unwrap().versions = vec![earlier];
    for database in [&mut sides.0, &mut sides.1] {
        database.meta.history_max_items = 0.into();
    }
    sides.1.entry_mut(uuid(10)).unwrap().current = version(10, "older", 5);
    assert!(is_proven(&sides, |merged| {
        assert_eq!(merged.log, Log::default());
        assert!(entry_mut(merged, 10).earlier_versions().is_empty());
    }));
}

/// Somebody has taken the protection of a field away. That is newer than the
/// protection on the other side, although the content is the same.
#[test]
fn a_protection_that_was_taken_away() {
    let mut sides = sides();
    let mut newer = version(10, "older", 6);
    newer.fields[1].protected = false;
    sides.1.entry_mut(uuid(10)).unwrap().current = newer;
    // No room for the older version.
    for database in [&mut sides.0, &mut sides.1] {
        database.meta.history_max_items = 0.into();
    }
    assert!(is_proven(&sides, |merged| {
        assert_eq!(merged.log, Log::default());
        let entry = entry_mut(merged, 10);
        assert!(!entry.current.fields[1].protected);
        assert!(entry.earlier_versions().is_empty());
    }));
}

/// One side has deleted an icon and lost the reference to it, but the other one
/// has changed the icon later. The version gets its reference back. The other
/// side has more versions that differ from it in the icon alone, or in the
/// attributes of the reference, and they protect less.
#[test]
fn a_version_with_more_marks_and_an_icon_that_is_back() {
    for has_one_without_icon in [false, true] {
        let mut versions: Vec<_> = ["a", "b", "c", "d", "e"]
            .map(|value| with_attribute(version(10, "first", 1), value))
            .into();
        if has_one_without_icon {
            versions.push(version(10, "first", 1));
        }
        for version in &mut versions {
            version.fields[1].protected = false;
        }
        let count = versions.len();
        let mut sides = sides();
        for (database, versions) in [
            (&mut sides.0, versions),
            (&mut sides.1, vec![version(10, "first", 1)]),
        ] {
            let entry = database.entry_mut(uuid(10)).unwrap();
            entry.history.as_mut().unwrap().versions = versions;
        }
        records(&mut sides.1).push(record(90, 1));
        let is_first = |version: &EntryVersion| changed(version) == Some(at(1));
        assert!(is_proven(&sides, |merged| {
            let versions = versions_mut(merged).iter();
            let first = versions.filter(|version| is_first(version));
            assert_eq!(first.clone().count(), count + 1);
            let with_icon = first.filter(|version| version.custom_icon().is_some());
            assert_eq!(with_icon.count(), 6);
        }));
        assert!(!is_proven(&sides, |merged| {
            versions_mut(merged).retain(|version| !is_first(version));
        }));
    }
}
