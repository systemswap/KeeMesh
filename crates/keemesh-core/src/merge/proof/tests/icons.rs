//! The images and the names of the icons.

use std::sync::Arc;

use super::{
    objects::{Falsify, changed, check, element},
    *,
};
use crate::secret::SharedText;

fn icon_mut(database: &mut Database) -> &mut CustomIcon {
    &mut database.meta.custom_icons.as_mut().unwrap().icons[0]
}

fn set_icon(database: &mut Database, image: u8, name: Option<&str>, changed: i64) {
    let icon = icon_mut(database);
    icon.data = Arc::new(SecretBytes::from(vec![image])).into();
    icon.name = name.map(SharedText::from);
    icon.last_modified = at(changed).into();
}

#[test]
fn an_icon_has_the_image_and_the_name_of_the_newer_side() {
    let local = changed(|own| set_icon(own, 1, Some("newer"), 7));
    let remote = changed(|own| set_icon(own, 2, Some("older"), 6));
    let cases: [Falsify<'_>; 6] = [
        ("the older one", false, &|own| {
            set_icon(own, 2, Some("older"), 6);
        }),
        ("the older image", false, &|own| {
            set_icon(own, 2, Some("newer"), 7);
        }),
        ("the older name", false, &|own| {
            set_icon(own, 1, Some("older"), 7);
        }),
        ("no name", false, &|own| set_icon(own, 1, None, 7)),
        ("an older time", false, &|own| {
            set_icon(own, 1, Some("newer"), 6);
        }),
        ("a later time", true, &|own| {
            set_icon(own, 1, Some("newer"), 8);
        }),
    ];
    check((local, remote), &cases);

    // In the same second it can be any of them, but the name stays.
    let local = changed(|own| {
        set_icon(own, 1, Some("name"), 7);
        icon_mut(own).unknown = element("New", "local");
    });
    let remote = changed(|own| set_icon(own, 2, None, 7));
    let cases: [Falsify<'_>; 4] = [
        ("the other one", true, &|own| {
            set_icon(own, 1, Some("name"), 7);
        }),
        ("another image", false, &|own| {
            set_icon(own, 3, Some("name"), 7);
        }),
        ("no name", false, &|own| set_icon(own, 2, None, 7)),
        ("nothing unknown", false, &|own| {
            icon_mut(own).unknown = Unknown::default();
        }),
    ];
    check((local, remote), &cases);
}

/// A program that does not know the name of an icon drops its time as well.
#[test]
fn an_icon_without_a_time_can_be_the_same_one() {
    let without_time = |own: &mut Database, image: u8, name: Option<&str>| {
        set_icon(own, image, name, 0);
        icon_mut(own).last_modified = Value::Absent;
    };
    let local = changed(|own| {
        set_icon(own, 1, Some("name"), 7);
        icon_mut(own).unknown = Unknown::default();
    });
    let remote = changed(|own| without_time(own, 1, None));
    let no_name: [Falsify<'_>; 1] = [("no name", false, &|own| set_icon(own, 1, None, 7))];
    check((local.clone(), remote), &no_name);

    // Each of them has something that the other one lacks.
    let unnamed = changed(|own| {
        set_icon(own, 1, None, 7);
        icon_mut(own).unknown = element("New", "local");
    });
    let remote = changed(|own| without_time(own, 1, Some("name")));
    let cases: [Falsify<'_>; 2] = [
        ("no name", false, &|own| set_icon(own, 1, None, 7)),
        ("nothing unknown", false, &|own| {
            icon_mut(own).unknown = Unknown::default();
        }),
    ];
    check((unnamed.clone(), remote), &cases);

    // With two unknown elements it can be the same one or not.
    let remote = changed(|own| {
        without_time(own, 1, Some("name"));
        icon_mut(own).unknown = element("Other", "remote");
    });
    let cases: [Falsify<'_>; 2] = [
        ("the one with the time", true, &|own| {
            set_icon(own, 1, None, 7);
            icon_mut(own).unknown = element("New", "local");
        }),
        ("nothing unknown", false, &|own| {
            icon_mut(own).unknown = Unknown::default();
        }),
    ];
    check((unnamed, remote), &cases);

    // With another image, another name or a text that is no time it is another version,
    // and nothing of it is taken.
    let no_time = Value::Unreadable("yesterday".into());
    let others = [
        (2, "name", Value::Absent),
        (1, "other", Value::Absent),
        (1, "name", no_time),
    ];
    for (image, name, time) in others {
        let remote = changed(|own| {
            set_icon(own, image, Some(name), 0);
            icon_mut(own).last_modified = time;
            icon_mut(own).unknown = element("New", "remote");
        });
        check((local.clone(), remote), &no_name);
    }
}
