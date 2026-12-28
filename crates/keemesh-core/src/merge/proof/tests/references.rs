//! A reference to an icon can be another one on each side, although nobody has
//! changed the version. Only then the one of the local side may be gone.

use super::*;

/// The entry 10 with a current version and this earlier one, with these icons.
fn with_icons(current: u8, earlier: &[u8]) -> Database {
    let mut changed = entry(10, "current", 8);
    changed.current.custom_icon = uuid(current).into();
    let earlier = earlier.iter().map(|icon| {
        let mut version = version(10, "earlier", 5);
        version.custom_icon = uuid(*icon).into();
        version
    });
    changed.history.as_mut().unwrap().versions = earlier.collect();
    Database::new(group(1, vec![changed], Vec::new()))
}

fn earlier(merged: &mut Merged) -> &mut Vec<EntryVersion> {
    &mut entry_mut(merged, 10).history.as_mut().unwrap().versions
}

#[test]
fn an_earlier_version_has_the_icon_of_the_remote_side() {
    let sides = (with_icons(90, &[91]), with_icons(90, &[92]));
    assert!(is_proven(&sides, |merged| {
        let versions = earlier(merged);
        assert!(versions.len() == 1 && versions[0].custom_icon() == Some(uuid(92)));
    }));
    // Neither the local one nor a third one nor none.
    for icon in [Some(91), Some(93), None] {
        assert!(!is_proven(&sides, |merged| {
            let icon = icon.map_or(Value::Absent, |icon| uuid(icon).into());
            earlier(merged)[0].custom_icon = icon;
        }));
    }
    assert!(!is_proven(&sides, |merged| {
        earlier(merged)[0].set_field("PIN", "1111".into(), true);
    }));
}

/// A side with both of them needs both.
#[test]
fn a_side_with_two_icons_needs_both() {
    let (one, both) = (with_icons(90, &[91]), with_icons(90, &[91, 92]));
    for sides in [(one.clone(), both.clone()), (both, one)] {
        assert!(is_proven(&sides, |merged| assert_eq!(
            earlier(merged).len(),
            2
        )));
        for number in [0, 1] {
            assert!(!is_proven(&sides, |merged| {
                earlier(merged).remove(number);
            }));
        }
    }
}

/// Of the current versions both are needed, whichever of them has lost.
#[test]
fn the_icon_of_a_current_version_is_needed() {
    for (local, remote) in [(90, 91), (91, 90)] {
        let sides = (with_icons(local, &[]), with_icons(remote, &[]));
        assert!(is_proven(&sides, |merged| assert_eq!(
            earlier(merged).len(),
            1
        )));
        assert!(!is_proven(&sides, |merged| earlier(merged).clear()));
        // The remote one alone is not enough either.
        assert!(!is_proven(&sides, |merged| {
            earlier(merged).clear();
            entry_mut(merged, 10).current.custom_icon = uuid(remote).into();
        }));
    }
}

/// The remote side has deleted the icon of an earlier version, and one of the sides
/// lacks some of it. The remote one also has it with another icon, which is a version
/// of its own. The reference that is gone says nothing about which of them
/// belong together, so both can be there, and one of them in the fuller form.
#[test]
fn a_poorer_form_without_the_deleted_icon() {
    for is_local_poorer in [false, true] {
        let mut local = with_icons(91, &[90]);
        local.meta.custom_icons = Some(CustomIcons {
            icons: vec![CustomIcon {
                uuid: Some(uuid(90)),
                last_modified: at(2).into(),
                ..CustomIcon::default()
            }],
            unknown: Unknown::default(),
        });
        let mut remote = with_icons(91, &[92, 93]);
        let versions = |database: &mut Database, change: fn(&mut EntryVersion)| {
            let entry = database.entry_mut(uuid(10)).unwrap();
            let versions = entry.history.as_mut().unwrap().versions.iter_mut();
            versions.for_each(change);
        };
        versions(&mut remote, |version| {
            if version.custom_icon() == Some(uuid(92)) {
                version.custom_icon = Value::Absent;
            }
        });
        let fuller = if is_local_poorer {
            &mut remote
        } else {
            &mut local
        };
        versions(fuller, |version| version.quality_check = false.into());
        *records(&mut remote) = vec![record(90, 9)];
        let sides = (local, remote);
        let full = |merged: &mut Merged| {
            let versions = earlier(merged);
            assert_eq!(versions.len(), 2);
            let number = usize::from(versions[1].custom_icon().is_none());
            assert_eq!(versions[number].custom_icon(), None);
            assert!(!versions[number].is_quality_checked());
            number
        };
        assert!(is_proven(&sides, |merged| {
            full(merged);
        }));
        assert!(!is_proven(&sides, |merged| {
            let full = full(merged);
            earlier(merged)[full].quality_check = Value::Absent;
        }));
        for number in [0, 1] {
            assert!(!is_proven(&sides, |merged| {
                earlier(merged).remove(number);
            }));
        }
    }
}
