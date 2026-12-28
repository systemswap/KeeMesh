//! New entries, changes and the versions in the history (KDBX-10, TEST-26).

use keemesh_core::{
    Error,
    edit::{
        GroupProperties, ProtectedFields, add_entry, add_group, add_icon, change_entry,
        delete_permanently, is_same_content, new_entry, remove_versions, restore_version,
        set_memory_protection,
    },
    error::EditProblem,
    model::{
        Association, Database, EntryVersion, History, Times, Unknown, Uuid, Value, field_name,
    },
    secret::SecretBytes,
};

use crate::example::{
    at, attachment, current, database, entries_of, known, old_times, problem, times, uuid, uuids,
    with_repeated_identifier,
};

/// The current version of an entry with another title.
fn with_title(database: &Database, entry: u8, title: &str) -> EntryVersion {
    let mut version = current(database, entry).clone();
    version.set_field("Title", title.into(), false);
    version
}

fn change(database: &mut Database, entry: u8, title: &str, now: i64) {
    let version = with_title(database, entry, title);
    assert_eq!(
        change_entry(database, uuid(entry), version, at(now)),
        Ok(true)
    );
}

fn titles(database: &Database, entry: u8) -> Vec<String> {
    let entry = database.entry(uuid(entry)).unwrap();
    let versions = entry.earlier_versions().iter();
    versions.map(|version| version.title().to_owned()).collect()
}

#[test]
fn a_new_entry_starts_outside_of_the_database() {
    let mut database = database();
    database.meta.default_user_name = Some("default".into());
    let before = database.clone();
    let version = new_entry(&database).unwrap();
    assert!(database == before);

    assert!(!version.uuid.is_zero());
    let fields: Vec<(&str, &str, bool)> = version
        .fields
        .iter()
        .map(|field| {
            let (name, value) = (field.name.expose(), field.value.expose());
            (name, value, field.protected)
        })
        .collect();
    let expected = [
        ("Title", "", false),
        ("UserName", "default", false),
        ("Password", "", true),
        ("URL", "", false),
        ("Notes", "", false),
    ];
    assert_eq!(fields, expected);
    // Nothing was entered as long as it is the same as another new one.
    assert!(is_same_content(&version, &new_entry(&database).unwrap()).unwrap());
}

#[test]
fn new_entries_are_protected_as_the_settings_say() {
    let mut database = database();
    let fields = ProtectedFields {
        title: false,
        user_name: true,
        password: false,
        url: false,
        notes: true,
    };
    assert!(set_memory_protection(&mut database, fields, at(0)));
    let protected = |version: &EntryVersion| {
        field_name::STANDARD.map(|name| version.field(name).unwrap().protected)
    };
    let version = new_entry(&database).unwrap();
    let expected = [false, true, false, false, true];
    assert_eq!(protected(&version), expected);

    // Also if the caller has built the content itself.
    let mut own = EntryVersion::with_uuid(uuid(50));
    own.set_field("Notes", "own".into(), false);
    own.set_field("Other", "own".into(), false);
    add_entry(&mut database, uuid(4), own, at(0)).unwrap();
    let added = current(&database, 50);
    assert_eq!(protected(added), expected);
    assert!(!added.field("Other").unwrap().protected);
    assert_eq!(added.text("Notes"), "own");
}

#[test]
fn an_added_entry_is_new_in_every_respect() {
    let mut database = database();
    let mut version = new_entry(&database).unwrap();
    version.uuid = uuid(50);
    version.set_field("Title", "new".into(), false);
    version.previous_parent = uuid(3).into();
    version.times = Some(old_times());
    let before = database.clone();
    assert_eq!(
        add_entry(&mut database, uuid(4), version.clone(), at(0)),
        Ok(uuid(50))
    );

    assert_eq!(entries_of(&database, 4), uuids([40, 50]));
    let entry = database.entry(uuid(50)).unwrap();
    assert_eq!(entry.history, Some(History::default()));
    let expected = Times {
        created: at(0).into(),
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 0.into(),
        location_changed: at(0).into(),
        // The expiry is something the user enters.
        expiry: at(5000).into(),
        expires: false.into(),
        unknown: Unknown::default(),
    };
    assert_eq!(entry.current.times, Some(expected));
    assert_eq!(entry.current.previous_parent, Value::Absent);
    assert!(is_same_content(&entry.current, &version).unwrap());

    let group = database.group_mut(uuid(4)).unwrap();
    group.entries.pop();
    assert!(database == before, "nothing else has changed");
}

/// An entry without anything gets what the original always writes.
#[test]
fn an_added_entry_has_all_times_and_standard_fields() {
    let mut database = database();
    let empty = EntryVersion::with_uuid(Uuid::ZERO);
    let added = add_entry(&mut database, uuid(1), empty, at(0)).unwrap();
    assert!(!added.is_zero(), "the identifier of zeros means none");
    assert_eq!(database.root.entries.last().unwrap().uuid(), added);
    let version = &database.entry(added).unwrap().current;
    let names: Vec<&str> = version.fields.iter().map(|f| f.name.expose()).collect();
    assert_eq!(names, field_name::STANDARD);
    let times = version.times.as_ref().unwrap();
    assert_eq!(times.expiry, known(at(0)));
    assert_eq!(times.expires, known(false));
}

#[test]
fn an_entry_that_cannot_be_added() {
    let mut database = database();
    let version = || new_entry(&crate::example::database()).unwrap();
    let with_uuid = |number| EntryVersion {
        uuid: uuid(number),
        ..version()
    };
    delete_permanently(&mut database, uuid(21), at(0)).unwrap();
    let icon = SecretBytes::from(vec![1]);
    let icon = add_icon(&mut database, icon, "icon", at(0)).unwrap();
    let with_icon = EntryVersion {
        uuid: icon,
        ..version()
    };
    let before = database.clone();
    for (group, version, expected) in [
        (9, version(), EditProblem::UnknownObject),
        // An entry is no group.
        (10, version(), EditProblem::UnknownObject),
        (4, with_uuid(10), EditProblem::IdentifierInUse),
        (4, with_uuid(3), EditProblem::IdentifierInUse),
        // It was deleted, and the next merge would delete the new one too.
        (4, with_uuid(21), EditProblem::IdentifierInUse),
        // The deletion of the icon would delete the entry.
        (4, with_icon, EditProblem::IdentifierInUse),
    ] {
        let result = add_entry(&mut database, uuid(group), version, at(0));
        assert_eq!(result, problem(expected));
    }
    assert!(database == before);
}

#[test]
fn a_change_keeps_the_version_before_at_the_end_of_the_history() {
    let mut database = database();
    let before = database.clone();
    change(&mut database, 30, "new", 0);

    let entry = database.entry(uuid(30)).unwrap();
    assert_eq!(entry.current.title(), "new");
    let expected = Times {
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 4.into(),
        ..old_times()
    };
    assert_eq!(entry.current.times, Some(expected));
    let old = before.entry(uuid(30)).unwrap();
    let mut versions = old.earlier_versions().to_vec();
    versions.push(old.current.clone());
    assert_eq!(entry.earlier_versions(), versions);

    // Nothing else has changed, not even the groups above.
    let mut rest = database.clone();
    *rest.entry_mut(uuid(30)).unwrap() = old.clone();
    assert!(rest == before);
}

/// Saving an editor in which nothing was changed leaves no trace.
#[test]
fn the_same_content_leaves_no_trace() {
    let mut database = database();
    let before = database.clone();
    let mut same = current(&database, 20).clone();
    let mut filled_in = same.clone();
    for name in field_name::STANDARD {
        let value = same.text(name).to_owned();
        filled_in.set_field(name, value.into(), false);
    }
    filled_in.set_tags(&[]).unwrap();
    filled_in.override_url = Some("".into());
    // What a change sets is not up to the caller.
    same.times.as_mut().unwrap().last_modified = at(77).into();
    same.times.as_mut().unwrap().usage_count = 99.into();
    same.previous_parent = uuid(4).into();
    same.uuid = uuid(99);
    for version in [same, filled_in] {
        let result = change_entry(&mut database, uuid(20), version, at(0));
        assert_eq!(result, Ok(false));
        assert!(database == before);
    }
}

#[test]
fn a_change_cannot_touch_what_the_entry_is_recognised_by() {
    let mut database = database();
    database
        .entry_mut(uuid(20))
        .unwrap()
        .current
        .previous_parent = uuid(5).into();
    let mut version = with_title(&database, 20, "new");
    version.uuid = uuid(99);
    version.previous_parent = uuid(4).into();
    version.times = Some(Times {
        created: at(1).into(),
        last_modified: at(2).into(),
        last_accessed: at(3).into(),
        usage_count: 99.into(),
        location_changed: at(4).into(),
        expiry: at(6000).into(),
        expires: true.into(),
        ..Times::default()
    });
    change_entry(&mut database, uuid(20), version, at(0)).unwrap();
    let found = current(&database, 20);
    assert_eq!(found.previous_parent(), Some(uuid(5)));
    let expected = Times {
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 4.into(),
        expiry: at(6000).into(),
        expires: true.into(),
        ..old_times()
    };
    assert_eq!(*times(&database, 20), expected);
}

/// A clock that is behind never makes a change look older than the version
/// before it.
#[test]
fn a_change_is_later_than_the_one_before_whatever_the_clock_says() {
    let mut database = database();
    change(&mut database, 20, "a", 100);
    for (now, expected) in [(100, 101), (99, 102), (-5000, 103), (104, 104)] {
        change(&mut database, 20, &format!("at {now}"), now);
        let times = times(&database, 20);
        assert_eq!(times.last_modified.get(), Some(at(expected)));
        assert_eq!(times.last_accessed.get(), Some(at(expected)));
    }
    // Every version in the history has a time of its own.
    let entry = database.entry(uuid(20)).unwrap();
    let times: Vec<_> = entry
        .earlier_versions()
        .iter()
        .map(|version| version.times.as_ref().unwrap().last_modified.get())
        .collect();
    let expected = [-950, -900, 100, 101, 102, 103].map(|seconds| Some(at(seconds)));
    assert_eq!(times, expected);
    assert_eq!(*crate::example::times(&database, 2), old_times());
}

#[test]
fn an_entry_without_times_gets_those_of_the_change() {
    let mut database = database();
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.current.times = None;
    entry.history = None;
    change(&mut database, 20, "new", 0);
    let expected = Times {
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 1.into(),
        ..Times::default()
    };
    assert_eq!(*times(&database, 20), expected);
    let entry = database.entry(uuid(20)).unwrap();
    assert_eq!(entry.earlier_versions()[0].times, None);
}

#[test]
fn an_earlier_version_can_be_restored() {
    let mut database = database();
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.current.set_attachment("file", attachment("content"));
    entry.current.times.as_mut().unwrap().expires = true.into();
    let state = entry.current.clone();
    let earlier = entry.earlier_versions()[0].clone();
    assert_eq!(restore_version(&mut database, uuid(20), 0, at(0)), Ok(true));

    let entry = database.entry(uuid(20)).unwrap();
    assert!(is_same_content(&entry.current, &earlier).unwrap());
    let expected = Times {
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 4.into(),
        ..old_times()
    };
    assert_eq!(entry.current.times, Some(expected));
    assert_eq!(entry.earlier_versions(), [earlier, state]);

    // Once more there is nothing to restore.
    let before = database.clone();
    assert_eq!(
        restore_version(&mut database, uuid(20), 0, at(9)),
        Ok(false)
    );
    let result = restore_version(&mut database, uuid(20), 2, at(9));
    assert_eq!(result, problem(EditProblem::UnknownVersion));
    assert!(database == before);
}

#[test]
fn earlier_versions_can_be_removed() {
    let mut database = database();
    for (title, now) in [("a", 1), ("b", 2), ("c", 3)] {
        change(&mut database, 20, title, now);
    }
    assert_eq!(
        titles(&database, 20),
        ["Earlier 20", "Example 20", "a", "b"]
    );
    let before = database.clone();
    let none = remove_versions(&mut database, uuid(20), |_| false, at(9));
    assert_eq!(none, Ok(0));
    assert!(database == before);

    let is_unwanted = |version: &EntryVersion| ["Example 20", "b"].contains(&version.title());
    let removed = remove_versions(&mut database, uuid(20), is_unwanted, at(9));
    assert_eq!(removed, Ok(2));
    assert_eq!(titles(&database, 20), ["Earlier 20", "a"]);
    let found = times(&database, 20);
    assert_eq!(found.last_modified.get(), Some(at(9)));
    assert_eq!(found.usage_count.get(), Some(7));
    assert_eq!(times(&database, 1), times(&before, 1));
    let content = current(&before, 20);
    assert!(is_same_content(current(&database, 20), content).unwrap());

    database.entry_mut(uuid(20)).unwrap().history = None;
    let none = remove_versions(&mut database, uuid(20), |_| true, at(9));
    assert_eq!(none, Ok(0));
}

/// Characters that the format cannot hold are refused where they would get
/// lost, and only if they are new.
#[test]
fn texts_that_would_not_survive_are_refused() {
    let mut database = database();
    let before = database.clone();
    let bad = "a\u{1}b";
    let association = |window: &str, sequence: &str| Association {
        window: Some(window.into()),
        sequence: Some(sequence.into()),
        unknown: Unknown::default(),
    };
    let changes: [&dyn Fn(&mut EntryVersion); 11] = [
        &|v| v.set_field(bad, "value".into(), false),
        &|v| v.set_attachment(bad, attachment("x")),
        &|v| v.override_url = Some(bad.into()),
        &|v| v.set_tags(&["good", bad]).unwrap(),
        &|v| v.foreground = Some(keemesh_core::secret::SharedText::from(bad).into()),
        &|v| v.background = Some(keemesh_core::secret::SharedText::from(bad).into()),
        &|v| {
            v.auto_type.get_or_insert_default().default_sequence = Some(bad.into());
        },
        &|v| {
            let auto_type = v.auto_type.get_or_insert_default();
            auto_type.associations.push(association(bad, "good"));
        },
        &|v| {
            let auto_type = v.auto_type.get_or_insert_default();
            auto_type.associations.push(association("good", bad));
        },
        &|v| {
            let data = v.custom_data.get_or_insert_default();
            data.set(&"key".into(), bad.into(), Value::Absent);
        },
        &|v| {
            let data = v.custom_data.get_or_insert_default();
            data.set(&bad.into(), "value".into(), Value::Absent);
        },
    ];
    for change in changes {
        let mut version = current(&database, 20).clone();
        change(&mut version);
        let result = change_entry(&mut database, uuid(20), version.clone(), at(0));
        assert_eq!(result, problem(EditProblem::Characters));
        version.uuid = uuid(50);
        let result = add_entry(&mut database, uuid(4), version, at(0));
        assert_eq!(result, problem(EditProblem::Characters));
    }
    assert!(database == before);

    // The value of a field can be encrypted.
    let mut version = current(&database, 20).clone();
    version.set_field("Notes", bad.into(), false);
    assert_eq!(
        change_entry(&mut database, uuid(20), version, at(0)),
        Ok(true)
    );
    // What is there already does not stand in the way of another change.
    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.current.override_url = Some(bad.into());
    change(&mut database, 20, "still possible", 1);
}

/// Other programs refuse a file with two fields of the same name.
#[test]
fn names_that_occur_twice_are_refused() {
    let mut database = database();
    let mut version = current(&database, 20).clone();
    version.fields.push(version.fields[0].clone());
    let result = change_entry(&mut database, uuid(20), version.clone(), at(0));
    assert_eq!(result, problem(EditProblem::RepeatedName));

    let entry = database.entry_mut(uuid(20)).unwrap();
    entry.current = version.clone();
    change(&mut database, 20, "removes the repeated one", 0);
    assert_eq!(current(&database, 20).fields.len(), 5);
    database.entry_mut(uuid(20)).unwrap().current = version.clone();
    version.set_attachment("file", attachment("a"));
    let result = change_entry(&mut database, uuid(20), version.clone(), at(0));
    assert_eq!(result, Ok(true), "it was there before");
    version.attachments.push(version.attachments[0].clone());
    let result = change_entry(&mut database, uuid(20), version, at(0));
    assert_eq!(result, problem(EditProblem::RepeatedName));
}

/// The original takes "Straße" and "Strasse" for the same name and would lose
/// one of the two.
#[test]
fn names_that_the_original_takes_for_one_are_refused() {
    type Name = fn(&mut EntryVersion, &str);
    let field: Name = |version, name| version.set_field(name, "value".into(), false);
    let file: Name = |version, name| version.set_attachment(name, attachment("content"));
    let item: Name = |version, name| {
        let data = version.custom_data.get_or_insert_default();
        data.set(&name.into(), "value".into(), Value::Absent);
    };
    for (name, expected) in [
        (field, EditProblem::SimilarName),
        (file, EditProblem::RepeatedName),
        (item, EditProblem::SimilarName),
    ] {
        let mut database = database();
        let with = |database: &Database, names: &[&str]| {
            let mut version = current(database, 20).clone();
            names.iter().for_each(|new| name(&mut version, new));
            version
        };
        let set = |database: &mut Database, version| {
            let before = database.clone();
            let result = change_entry(database, uuid(20), version, at(0));
            assert!(result.is_ok() || *database == before);
            result
        };
        let both = with(&database, &["Straße", "Strasse"]);
        assert_eq!(set(&mut database, both.clone()), problem(expected));
        let mut new = both.clone();
        new.uuid = Uuid::ZERO;
        let before = database.clone();
        let result = add_entry(&mut database, uuid(1), new, at(0));
        assert_eq!(result, problem(expected));
        assert!(database == before);

        let one = with(&database, &["Straße", "STRASSE", "Strase"]);
        assert_eq!(set(&mut database, one), Ok(true));
        let other = with(&database, &["Strasse"]);
        assert_eq!(set(&mut database, other), problem(expected));

        // What is there already stays and does not stand in the way.
        database.entry_mut(uuid(20)).unwrap().current = both;
        change(&mut database, 20, "still possible", 1);
        let third = with(&database, &["Stra\u{17F}se"]);
        assert_eq!(set(&mut database, third), problem(expected));
        let fourth = with(&database, &["Straßen"]);
        assert_eq!(set(&mut database, fourth), Ok(true));
    }
}

/// The standard fields are added to a new entry if they are missing.
#[test]
fn a_new_entry_has_no_name_like_that_of_a_standard_field() {
    let mut database = database();
    let mut version = EntryVersion::with_uuid(Uuid::ZERO);
    version.set_field("U\u{200D}RL", "value".into(), false);
    let result = add_entry(&mut database, uuid(1), version, at(0));
    assert_eq!(result, problem(EditProblem::SimilarName));
}

#[test]
fn entries_that_cannot_be_changed() {
    let mut database = with_repeated_identifier();
    let before = database.clone();
    let version = || EntryVersion::with_uuid(Uuid::ZERO);
    for (number, expected) in [
        (9, EditProblem::UnknownObject),
        (3, EditProblem::UnknownObject),
        (21, EditProblem::RepeatedIdentifier),
    ] {
        let entry = uuid(number);
        let changed = change_entry(&mut database, entry, version(), at(0));
        assert_eq!(changed, problem(expected));
        let restored = restore_version(&mut database, entry, 0, at(0));
        assert_eq!(restored, problem(expected));
        let removed = remove_versions(&mut database, entry, |_| true, at(0));
        assert_eq!(removed, problem(expected));
    }
    assert!(database == before);
}

/// Unknown content that is nested as deeply as the format allows would be too
/// deep in the history. Such a file could not be opened again.
#[test]
fn a_version_that_does_not_fit_into_the_history_is_refused() {
    let read = |levels: usize| {
        let unknown = format!("{}{}", "<New>".repeat(levels), "</New>".repeat(levels));
        crate::doc::read(&crate::doc::with_entry(&unknown))
            .unwrap()
            .0
    };
    // The last level can also be a reference to the content of an attachment.
    let read_with_reference = |levels: usize| {
        let (start, end) = ("<New>".repeat(levels - 1), "</New>".repeat(levels - 1));
        let unknown = format!("{start}<Value Ref=\"0\"/>{end}");
        let document = crate::doc::with_entry(&unknown);
        crate::doc::read_with(&document, &[attachment("x")])
            .unwrap()
            .0
    };
    // The entry is the fourth element inside the others.
    let cases = [(1018, true), (1019, false), (1020, false)];
    let databases = cases.map(|(levels, fits)| (read(levels), fits));
    let others = cases.map(|(levels, fits)| (read_with_reference(levels), fits));
    for (mut database, fits) in databases.into_iter().chain(others) {
        let entry = database.root.entries[0].uuid();
        let mut version = database.root.entries[0].current.clone();
        version.set_field("Title", "new".into(), false);
        let before = database.clone();
        let result = change_entry(&mut database, entry, version, at(0));
        if fits {
            assert_eq!(result, Ok(true));
        } else {
            assert!(matches!(result, Err(Error::LimitExceeded { .. })));
            assert!(database == before);
        }
        crate::doc::write_with(&database);
    }
    // An entry that is copied to a deeper group.
    let mut database = read(1020);
    let mut version = database.root.entries[0].current.clone();
    let root = database.root.uuid;
    let group = add_group(&mut database, root, &GroupProperties::default(), at(0)).unwrap();
    version.uuid = Uuid::ZERO;
    let result = add_entry(&mut database, group, version, at(0));
    assert!(matches!(result, Err(Error::LimitExceeded { .. })));
}
