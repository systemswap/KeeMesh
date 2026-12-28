//! The settings of a database and the times at which they changed.

use keemesh_core::{
    edit::{
        MasterKeyPolicy, ProtectedFields, note_master_key_change, note_settings_change, set_colour,
        set_default_user_name, set_description, set_entry_templates_group, set_master_key_policy,
        set_memory_protection, set_name, set_recycle_bin, set_recycle_bin_enabled,
    },
    error::EditProblem,
    model::{Colour, Database, MemoryProtection, Meta, Time, Uuid, Value},
    secret::SharedText,
};

use crate::example::{at, database, problem, uuid, with_repeated_identifier};

type Change = fn(&mut Database, Time) -> bool;

/// Every change of a setting, the time that belongs to it, and what else is
/// different afterwards.
type Case = (Change, fn(&mut Meta) -> &mut Value<Time>, fn(&mut Meta));

const CASES: [Case; 13] = [
    (
        |d, now| set_name(d, "new", now).unwrap(),
        |m| &mut m.name_changed,
        |m| m.name = Some("new".into()),
    ),
    (
        |d, now| set_description(d, "new", now).unwrap(),
        |m| &mut m.description_changed,
        |m| m.description = Some("new".into()),
    ),
    (
        |d, now| set_default_user_name(d, "new", now).unwrap(),
        |m| &mut m.default_user_name_changed,
        |m| m.default_user_name = Some("new".into()),
    ),
    (
        |d, now| set_recycle_bin_enabled(d, false, now),
        |m| &mut m.recycle_bin_changed,
        |m| m.recycle_bin_enabled = false.into(),
    ),
    (
        |d, now| set_recycle_bin(d, Some(uuid(4)), now).unwrap(),
        |m| &mut m.recycle_bin_changed,
        |m| m.recycle_bin = uuid(4).into(),
    ),
    (
        |d, now| set_entry_templates_group(d, Some(uuid(4)), now).unwrap(),
        |m| &mut m.entry_templates_group_changed,
        |m| m.entry_templates_group = uuid(4).into(),
    ),
    (
        |d, now| set_colour(d, Some([1, 2, 255]), now),
        |m| &mut m.settings_changed,
        |m| m.colour = Some(Colour::from_rgb([1, 2, 255])),
    ),
    (
        |d, now| {
            let fields = ProtectedFields {
                title: true,
                user_name: false,
                password: true,
                url: false,
                notes: true,
            };
            set_memory_protection(d, fields, now)
        },
        |m| &mut m.settings_changed,
        |m| {
            m.memory_protection = Some(MemoryProtection {
                title: true.into(),
                notes: true.into(),
                ..MemoryProtection::default()
            });
        },
    ),
    (
        |d, now| {
            let fields = ProtectedFields {
                title: false,
                user_name: false,
                password: false,
                url: false,
                notes: false,
            };
            set_memory_protection(d, fields, now)
        },
        |m| &mut m.settings_changed,
        |m| {
            m.memory_protection = Some(MemoryProtection {
                password: false.into(),
                ..MemoryProtection::default()
            });
        },
    ),
    (
        |d, now| {
            let policy = MasterKeyPolicy {
                recommended_after: Some(90),
                ..MasterKeyPolicy::of(&d.meta)
            };
            set_master_key_policy(d, policy, now)
        },
        |m| &mut m.settings_changed,
        |m| m.master_key_change_recommended = 90.into(),
    ),
    (
        |d, now| {
            let policy = MasterKeyPolicy {
                forced_after: Some(0),
                ..MasterKeyPolicy::of(&d.meta)
            };
            set_master_key_policy(d, policy, now)
        },
        |m| &mut m.settings_changed,
        |m| m.master_key_change_forced = 0.into(),
    ),
    (
        |d, now| {
            let policy = MasterKeyPolicy {
                forced_once: true,
                ..MasterKeyPolicy::of(&d.meta)
            };
            set_master_key_policy(d, policy, now)
        },
        |m| &mut m.settings_changed,
        |m| m.master_key_change_forced_once = true.into(),
    ),
    (
        |d, now| {
            let before = d.meta.history_max_items();
            keemesh_core::edit::set_history_limits(d, Some(99), Some(6 << 20), now);
            before != Some(99)
        },
        |m| &mut m.settings_changed,
        |m| m.history_max_items = 99.into(),
    ),
];

#[test]
fn a_new_setting_sets_its_own_time_and_no_other() {
    for (number, (change, time, others)) in CASES.into_iter().enumerate() {
        let mut database = database();
        let before = database.clone();
        assert!(change(&mut database, at(0)), "change {number}");
        let mut expected = before.clone();
        others(&mut expected.meta);
        *time(&mut expected.meta) = at(0).into();
        assert!(database == expected, "change {number}");
        // The same again is no change.
        assert!(!change(&mut database, at(5)), "change {number}");
        assert!(database == expected, "change {number}");
    }
}

/// Two devices with different clocks: the later choice wins, whatever the
/// clock says.
#[test]
fn a_new_setting_is_later_than_the_one_before() {
    for (change, time, _) in CASES {
        let mut database = database();
        *time(&mut database.meta) = at(700).into();
        assert!(change(&mut database, at(0)));
        assert_eq!(time(&mut database.meta).get(), Some(at(701)));
    }
    let mut database = database();
    note_master_key_change(&mut database, at(0));
    assert_eq!(database.meta.master_key_changed, at(0).into());
    note_master_key_change(&mut database, at(0));
    assert_eq!(database.meta.master_key_changed, at(1).into());
    note_settings_change(&mut database, at(0));
    note_settings_change(&mut database, at(-5));
    assert_eq!(database.meta.settings_changed, at(1).into());
}

/// A demand to change the master key once is fulfilled by the change. One
/// that comes again after some days stays.
#[test]
fn a_new_master_key_fulfils_the_demand_for_it() {
    let mut database = database();
    note_master_key_change(&mut database, at(0));
    assert_eq!(database.meta.master_key_change_forced_once, Value::Absent);

    let demand = MasterKeyPolicy {
        recommended_after: Some(100),
        forced_after: Some(200),
        forced_once: true,
    };
    assert!(set_master_key_policy(&mut database, demand, at(1)));
    note_master_key_change(&mut database, at(2));
    let rest = MasterKeyPolicy {
        forced_once: false,
        ..demand
    };
    assert_eq!(MasterKeyPolicy::of(&database.meta), rest);
}

/// What a file does not say, or says in another way, is not a change when the
/// user sees the same.
#[test]
fn a_setting_with_the_same_meaning_leaves_no_trace() {
    let mut database = database();
    database.meta.colour = Some(Colour::from(SharedText::from("#0102ff")));
    database.meta.recycle_bin_enabled = Value::Unreadable("perhaps".into());
    database.meta.recycle_bin = Uuid::ZERO.into();
    let before = database.clone();
    let now = at(0);
    assert_eq!(set_name(&mut database, "", now), Ok(false));
    assert_eq!(set_description(&mut database, "", now), Ok(false));
    assert_eq!(set_default_user_name(&mut database, "", now), Ok(false));
    assert!(!set_colour(&mut database, Some([1, 2, 255]), now));
    assert!(!set_recycle_bin_enabled(&mut database, true, now));
    assert_eq!(set_recycle_bin(&mut database, None, now), Ok(false));
    assert_eq!(
        set_entry_templates_group(&mut database, None, now),
        Ok(false)
    );
    let fields = ProtectedFields::of(&database.meta);
    assert!(fields.password && !fields.title);
    assert!(!set_memory_protection(&mut database, fields, now));
    let policy = MasterKeyPolicy::of(&database.meta);
    assert_eq!(policy.forced_after, None);
    assert!(!set_master_key_policy(&mut database, policy, now));
    assert!(database == before);

    // Taking something back.
    assert!(set_colour(&mut database, None, now));
    assert_eq!(database.meta.colour, Some(Colour::default()));
    assert!(!set_colour(&mut database, None, now));
    database.meta.colour = Some(Colour::from(SharedText::from("no colour")));
    assert!(
        set_colour(&mut database, None, now),
        "it is a text at least"
    );
    assert_eq!(set_recycle_bin(&mut database, Some(uuid(4)), now), Ok(true));
    assert_eq!(set_recycle_bin(&mut database, None, now), Ok(true));
    assert_eq!(database.meta.recycle_bin, Uuid::ZERO.into());
}

/// Limits beyond what the format can hold.
#[test]
fn large_numbers_of_days() {
    let mut database = database();
    let policy = MasterKeyPolicy {
        recommended_after: Some(u64::MAX),
        forced_after: Some(u64::MAX),
        forced_once: false,
    };
    assert!(set_master_key_policy(&mut database, policy, at(0)));
    assert_eq!(database.meta.master_key_change_forced, i64::MAX.into());
    assert!(!set_master_key_policy(&mut database, policy, at(0)));
}

#[test]
fn settings_that_are_not_possible() {
    let mut database = with_repeated_identifier();
    let before = database.clone();
    let now = at(0);
    let characters = problem(EditProblem::Characters);
    assert_eq!(set_name(&mut database, "\0", now), characters);
    assert_eq!(set_description(&mut database, "a\u{1}", now), characters);
    let set = set_default_user_name(&mut database, "\u{FFFE}", now);
    assert_eq!(set, characters);
    for (number, expected) in [
        (9, EditProblem::UnknownObject),
        (10, EditProblem::UnknownObject),
        (21, EditProblem::RepeatedIdentifier),
    ] {
        let group = Some(uuid(number));
        let set = set_recycle_bin(&mut database, group, now);
        assert_eq!(set, problem(expected));
        let set = set_entry_templates_group(&mut database, group, now);
        assert_eq!(set, problem(expected));
    }
    let set = set_recycle_bin(&mut database, Some(uuid(1)), now);
    assert_eq!(set, problem(EditProblem::TopmostGroup));
    assert!(database == before);
    // Templates can be anywhere.
    let set = set_entry_templates_group(&mut database, Some(uuid(1)), now);
    assert_eq!(set, Ok(true));
}

/// The protection of a field that is marked itself does not depend on the
/// settings.
#[test]
fn protection_of_a_marked_field_stays() {
    let mut database = database();
    let none = ProtectedFields {
        title: false,
        user_name: false,
        password: false,
        url: false,
        notes: false,
    };
    assert!(set_memory_protection(&mut database, none, at(0)));
    let version = crate::example::current(&database, 10);
    let is_protected = |name| database.is_protected(version.field(name).unwrap());
    assert!(is_protected("Password"));
    assert!(!is_protected("Title"));
}
