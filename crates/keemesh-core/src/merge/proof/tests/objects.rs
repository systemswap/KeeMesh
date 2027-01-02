//! Groups, icons, places and what the files hold beside them.

use std::sync::Arc;

use super::*;
use crate::{
    model::{CustomData, CustomDataItem, MemoryProtection, Part},
    secret::SharedText,
};

/// The groups 3 and 4 with the entries 10 and 11, the icon 90 and an item of the
/// custom data. Everything has the time 5 as its last change and 1 as its last move.
fn example() -> Database {
    let inner = |number, entry| {
        let mut inner = group(number, vec![entry], Vec::new());
        inner.times = times(5);
        inner.name = Some("old".into());
        inner
    };
    let groups = vec![
        inner(3, entry(10, "ten", 5)),
        inner(4, entry(11, "eleven", 5)),
    ];
    let mut database = Database::new(group(1, Vec::new(), groups));
    let icon = CustomIcon {
        uuid: Some(uuid(90)),
        data: Arc::new(SecretBytes::from(vec![0])).into(),
        last_modified: at(5).into(),
        ..CustomIcon::default()
    };
    database.meta.custom_icons = Some(CustomIcons {
        icons: vec![icon],
        unknown: Unknown::default(),
    });
    database.meta.custom_data = Some(CustomData {
        items: vec![CustomDataItem {
            key: Some("key".into()),
            value: Some("old".into()),
            last_modified: at(5).into(),
            unknown: Unknown::default(),
        }],
        unknown: Unknown::default(),
    });
    database.meta.master_key_changed = at(5).into();
    database
}

pub(super) fn changed(change: impl FnOnce(&mut Database)) -> Database {
    let mut database = example();
    change(&mut database);
    database
}

fn group_mut(database: &mut Database, number: u8) -> &mut Group {
    database.group_mut(uuid(number)).unwrap()
}

fn item_mut(database: &mut Database) -> &mut CustomDataItem {
    &mut database.meta.custom_data.as_mut().unwrap().items[0]
}

fn set_group(database: &mut Database, name: &str, tags: Option<&str>, changed: i64) {
    let group = group_mut(database, 3);
    group.name = Some(name.into());
    group.tags = tags.map(SharedText::from);
    group.times = times(changed);
}

fn set_item(database: &mut Database, value: &str, changed: Option<i64>) {
    let item = item_mut(database);
    item.value = Some(value.into());
    item.last_modified = changed.map_or(Value::Absent, |changed| at(changed).into());
}

/// An unknown element with this name and text.
fn add_element(unknown: &mut Unknown, name: &str, text: &str) {
    let attributes = Attributes::default();
    let name = name.into();
    for part in [
        Part::Open { name, attributes },
        Part::Text(text.into()),
        Part::Close,
    ] {
        unknown.add_content(part).unwrap();
    }
}

pub(super) fn element(name: &str, text: &str) -> Unknown {
    let mut unknown = Unknown::default();
    add_element(&mut unknown, name, text);
    unknown
}

/// What is done to the merged database, and whether the proof takes it.
pub(super) type Falsify<'f> = (&'f str, bool, &'f dyn Fn(&mut Database));

pub(super) fn check(sides: (Database, Database), cases: &[Falsify<'_>]) {
    assert!(is_proven(&sides, |_| {}));
    for (what, is_right, falsify) in cases {
        let is_proven = is_proven(&sides, |merged| falsify(&mut merged.database));
        assert_eq!(is_proven, *is_right, "{what}");
    }
}

#[test]
fn a_group_has_the_properties_of_the_newer_side() {
    let local = changed(|own| set_group(own, "newer", Some("tag"), 7));
    let remote = changed(|own| {
        set_group(own, "older", Some("other"), 6);
        group_mut(own, 4).notes = Some("new here".into());
        group_mut(own, 4).times = times(6);
    });
    let data = |value: &str| {
        let mut item = item_mut(&mut example()).clone();
        item.value = Some(value.into());
        CustomData {
            items: vec![item],
            unknown: Unknown::default(),
        }
    };
    let cases: [Falsify<'_>; 12] = [
        ("the older one", false, &|own| {
            set_group(own, "older", Some("other"), 6);
        }),
        ("the older one with the newer time", false, &|own| {
            set_group(own, "older", Some("other"), 7);
        }),
        ("another name", false, &|own| {
            set_group(own, "nobody", Some("tag"), 7);
        }),
        ("other tags", false, &|own| {
            set_group(own, "newer", Some("other"), 7);
        }),
        ("no tags", false, &|own| set_group(own, "newer", None, 7)),
        ("an older time", false, &|own| {
            set_group(own, "newer", Some("tag"), 6);
        }),
        ("a later time", true, &|own| {
            set_group(own, "newer", Some("tag"), 8);
        }),
        ("no notes", false, &|own| group_mut(own, 4).notes = None),
        ("another icon", false, &|own| {
            group_mut(own, 3).custom_icon = uuid(90).into();
        }),
        ("when it expires", false, &|own| {
            group_mut(own, 3).times.as_mut().unwrap().expiry = at(9).into();
        }),
        ("custom data", false, &|own| {
            group_mut(own, 3).custom_data = Some(data("nobody"));
        }),
        ("the state of the view", true, &|own| {
            group_mut(own, 3).expanded = true.into();
        }),
    ];
    check((local, remote), &cases);
}

/// Nothing says which side is right then. But what only one of them has is there.
#[test]
fn a_group_that_both_have_changed_is_the_one_of_any_side() {
    let local = changed(|own| {
        set_group(own, "local", Some("tag"), 7);
        group_mut(own, 3).unknown = element("New", "local");
    });
    let remote = changed(|own| set_group(own, "remote", None, 7));
    let unknown = |own: &mut Database, unknown| group_mut(own, 3).unknown = unknown;
    let cases: [Falsify<'_>; 7] = [
        ("the other one", true, &|own| {
            set_group(own, "local", Some("tag"), 7);
        }),
        ("none of them", false, &|own| {
            set_group(own, "both", Some("tag"), 7);
        }),
        ("no tags", false, &|own| set_group(own, "remote", None, 7)),
        ("other tags", false, &|own| {
            set_group(own, "remote", Some("nobody"), 7);
        }),
        ("nothing unknown", false, &|own| {
            unknown(own, Unknown::default());
        }),
        ("other unknown content", false, &|own| {
            unknown(own, element("New", "nobody"));
        }),
        ("more unknown content", false, &|own| {
            add_element(&mut group_mut(own, 3).unknown, "Newer", "nobody");
        }),
    ];
    check((local, remote), &cases);
}

/// Takes a group or an entry out of its place and puts it into another group.
fn put(database: &mut Database, number: u8, into: u8, moved: i64) {
    let mut all = vec![&mut database.root];
    let (mut inner, mut entry) = (None, None);
    while let Some(group) = all.pop() {
        let place = group.groups.iter().position(|own| own.uuid == uuid(number));
        inner = inner.or(place.map(|place| group.groups.remove(place)));
        let place = { &group.entries }
            .iter()
            .position(|own| own.uuid() == uuid(number));
        entry = entry.or(place.map(|place| group.entries.remove(place)));
        all.extend(&mut group.groups);
    }
    let set = |times: &mut Option<Times>| {
        times.as_mut().unwrap().location_changed = at(moved).into();
    };
    if let Some(mut inner) = inner {
        set(&mut inner.times);
        group_mut(database, into).groups.push(inner);
    }
    if let Some(mut entry) = entry {
        set(&mut entry.current.times);
        group_mut(database, into).entries.push(entry);
    }
}

#[test]
fn everything_is_where_the_newer_move_has_put_it() {
    for number in [10, 11] {
        let local = changed(|own| put(own, number, 1, 7));
        let remote = changed(|own| {
            put(own, number, if number == 10 { 4 } else { 3 }, 6);
        });
        let cases: [Falsify<'_>; 5] = [
            ("the older move", false, &|own| put(own, number, 4, 6)),
            ("the older one with the newer time", false, &|own| {
                put(own, number, if number == 10 { 4 } else { 3 }, 7);
            }),
            ("an older time", false, &|own| put(own, number, 1, 6)),
            ("a time of nobody", false, &|own| put(own, number, 1, 8)),
            ("where it is", true, &|own| put(own, number, 1, 7)),
        ];
        check((local, remote), &cases);
    }
    // A move of a group that nobody has discarded.
    let local = changed(|own| put(own, 3, 4, 7));
    let cases: [Falsify<'_>; 2] = [
        ("the older place", false, &|own| put(own, 3, 1, 7)),
        ("the older time", false, &|own| put(own, 3, 4, 1)),
    ];
    check((local, example()), &cases);
}

/// Two moves that exclude each other. The log says which one does not count.
#[test]
fn a_group_is_elsewhere_only_if_the_log_says_so() {
    let local = changed(|own| put(own, 3, 4, 7));
    let remote = changed(|own| put(own, 4, 3, 6));
    let sides = (local, remote);
    assert!(is_proven(&sides, |merged| {
        assert_eq!(merged.log.discarded_moves.len(), 1);
    }));
    assert!(!is_proven(&sides, |merged| {
        merged.log.discarded_moves.clear();
    }));
    assert!(!is_proven(&sides, |merged| {
        let group = merged.log.discarded_moves[0].group;
        let times = &mut merged.database.group_mut(group).unwrap().times;
        times.as_mut().unwrap().location_changed = at(1).into();
    }));
}

#[test]
fn every_item_of_the_custom_data_is_there() {
    let add = |own: &mut Database, key: Option<&str>, value: &str| {
        let data = own.meta.custom_data.as_mut().unwrap();
        data.items.push(CustomDataItem {
            key: key.map(SharedText::from),
            value: Some(value.into()),
            ..CustomDataItem::default()
        });
    };
    let local = changed(|own| {
        set_item(own, "newer", Some(7));
        add(own, Some("local"), "only here");
        add(own, Some("both"), "one");
        add(own, None, "without a name");
    });
    let remote = changed(|own| {
        set_item(own, "older", Some(6));
        add(own, Some("remote"), "only there");
        add(own, Some("both"), "two");
    });
    let without = |key: Option<&'static str>| {
        move |own: &mut Database| {
            let data = own.meta.custom_data.as_mut().unwrap();
            let is_it = |item: &CustomDataItem| item.key == key.map(SharedText::from);
            assert!(data.items.iter().any(is_it));
            data.items.retain(|item| !is_it(item));
        }
    };
    let set_both = |value: &'static str| {
        move |own: &mut Database| {
            without(Some("both"))(own);
            add(own, Some("both"), value);
        }
    };
    let cases: [Falsify<'_>; 11] = [
        (
            "without one of the local side",
            false,
            &without(Some("local")),
        ),
        (
            "without one of the other side",
            false,
            &without(Some("remote")),
        ),
        ("without one that has no name", false, &without(None)),
        ("without all", false, &|own| own.meta.custom_data = None),
        ("the older value", false, &|own| {
            set_item(own, "older", Some(7));
        }),
        ("another value", false, &|own| {
            set_item(own, "nobody", Some(7));
        }),
        ("an older time", false, &|own| {
            set_item(own, "newer", Some(6));
        }),
        ("one of two values", true, &set_both("one")),
        ("the other one of two values", true, &set_both("two")),
        ("none of two values", false, &set_both("three")),
        ("an item of nobody", false, &|own| {
            add(own, Some("nobody"), "new");
        }),
    ];
    check((local, remote), &cases);
}

#[test]
fn everything_unknown_of_both_sides_is_there() {
    type Place = fn(&mut Database) -> &mut Unknown;
    let places: [Place; 7] = [
        |own| &mut own.unknown,
        |own| &mut own.root_unknown,
        |own| &mut own.meta.unknown,
        |own| {
            let protection = &mut own.meta.memory_protection;
            &mut protection
                .get_or_insert_with(MemoryProtection::default)
                .unknown
        },
        |own| &mut own.meta.custom_data.as_mut().unwrap().unknown,
        |own| &mut own.meta.custom_icons.as_mut().unwrap().unknown,
        |own| {
            let deleted = &mut own.deleted_objects;
            &mut deleted.get_or_insert_with(DeletedObjects::default).unknown
        },
    ];
    let with = |elements: &[(&str, &str)]| {
        let mut unknown = Unknown::default();
        for (name, text) in elements {
            add_element(&mut unknown, name, text);
        }
        unknown
    };
    for place in places {
        let local = [("Own", "1"), ("Both", "1"), ("List", "1"), ("List", "2")];
        let local = changed(|own| *place(own) = with(&local));
        let remote = [("Other", "1"), ("Both", "2"), ("List", "3")];
        let remote = changed(|own| *place(own) = with(&remote));
        let all = |both| {
            [
                ("Own", "1"),
                ("Both", both),
                ("List", "1"),
                ("List", "2"),
                ("List", "3"),
                ("Other", "1"),
            ]
        };
        let cases: [Falsify<'_>; 8] = [
            ("all", true, &|own| *place(own) = with(&all("1"))),
            ("the other value", true, &|own| {
                *place(own) = with(&all("2"));
            }),
            ("a value of nobody", false, &|own| {
                *place(own) = with(&all("3"));
            }),
            ("without the first one", false, &|own| {
                *place(own) = with(&all("1")[1..]);
            }),
            ("without the last one", false, &|own| {
                *place(own) = with(&all("1")[..5]);
            }),
            ("without one of a list", false, &|own| {
                let mut all = all("1").to_vec();
                all.remove(3);
                *place(own) = with(&all);
            }),
            ("nothing", false, &|own| *place(own) = Unknown::default()),
            ("more", false, &|own| {
                add_element(place(own), "Nobody", "1");
            }),
        ];
        check((local, remote), &cases);
    }

    let attribute = |name: &str, value: &str| Attribute {
        name: name.into(),
        value: value.into(),
    };
    let with = |all: &[(&str, &str)]| {
        let mut unknown = Unknown::default();
        for (name, value) in all {
            unknown.add_attribute(attribute(name, value)).unwrap();
        }
        unknown.settle().unwrap();
        unknown
    };
    let local = changed(|own| own.unknown = with(&[("a", "1"), ("b", "1")]));
    let remote = changed(|own| own.unknown = with(&[("b", "2"), ("c", "1")]));
    let cases: [Falsify<'_>; 4] = [
        ("all attributes", true, &|own| {
            own.unknown = with(&[("a", "1"), ("b", "1"), ("c", "1")]);
        }),
        ("without one of them", false, &|own| {
            own.unknown = with(&[("b", "1"), ("c", "1")]);
        }),
        ("another value", false, &|own| {
            own.unknown = with(&[("a", "1"), ("b", "3"), ("c", "1")]);
        }),
        ("one more", false, &|own| {
            own.unknown = with(&[("a", "1"), ("b", "1"), ("c", "1"), ("d", "1")]);
        }),
    ];
    check((local, remote), &cases);
}

#[test]
fn the_last_change_of_the_master_key_is_not_older() {
    for changes in [(7, 6), (6, 7)] {
        let with =
            |changed: i64| self::changed(|own| own.meta.master_key_changed = at(changed).into());
        let set = |time: Value<Time>| {
            move |own: &mut Database| own.meta.master_key_changed.clone_from(&time)
        };
        let cases: [Falsify<'_>; 3] = [
            ("the older one", false, &set(at(6).into())),
            ("none", false, &set(Value::Absent)),
            ("the newer one", true, &set(at(7).into())),
        ];
        check((with(changes.0), with(changes.1)), &cases);
    }
}
