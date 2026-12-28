//! What a change leaves in memory is what comes back from the file. A merge
//! compares both: a difference would look like a change that nobody has made.

use keemesh_core::{
    edit::{
        GroupProperties, ProtectedFields, add_entry, change_entry, change_group, delete_icons,
        is_same_content, new_database, new_entry, set_default_user_name, set_memory_protection,
    },
    error::EditProblem,
    model::{Database, Entry, EntryVersion, Uuid, Value},
};

use crate::{
    doc::{ENTRY, OTHER, read, read_with, with_entry, with_group, write, write_with},
    example::{as_saved, at, problem},
};

fn reopened(database: &Database) -> Database {
    let (document, attachments) = write_with(database);
    read_with(&document, &attachments).unwrap().0
}

/// A database made only by functions of the core, with an entry that has this
/// content on top of what is in a new one.
fn with_new_entry(edit: impl Fn(&mut EntryVersion)) -> (Database, Uuid) {
    let mut database = new_database("name", "Top", at(0)).unwrap();
    let mut version = new_entry(&database).unwrap();
    version.set_field("Title", "title".into(), false);
    version.set_field("UserName", "somebody".into(), false);
    edit(&mut version);
    let root = database.root.uuid;
    let entry = add_entry(&mut database, root, version, at(0)).unwrap();
    (database, entry)
}

/// Every version is the same in memory and in the file, and writing the one
/// from the file into the entry is no change.
fn assert_same_in_file(mut database: Database, entry: Uuid, what: &str) {
    let saved = reopened(&database);
    let other = saved.entry(entry).unwrap();
    let own = database.entry(entry).unwrap().versions();
    for (own, other) in own.zip(other.versions()) {
        assert!(is_same_content(own, other).unwrap(), "{what}");
    }
    let result = change_entry(&mut database, entry, other.current.clone(), at(500));
    assert_eq!(result, Ok(false), "{what}");
    assert!(reopened(&saved) == saved, "{what}");
}

#[test]
fn an_entry_is_the_same_as_the_one_from_its_file() {
    let (database, entry) = with_new_entry(|_| {});
    assert_same_in_file(database, entry, "a new entry");

    let (mut database, entry) = with_new_entry(|_| {});
    let fields = ProtectedFields {
        user_name: true,
        notes: true,
        ..ProtectedFields::of(&database.meta)
    };
    assert!(set_memory_protection(&mut database, fields, at(1)));
    assert_same_in_file(database, entry, "other settings");

    type Edit = fn(&mut EntryVersion);
    let edits: [(&str, Edit); 5] = [
        ("a value that XML cannot hold", |version| {
            version.set_field("Notes", "copied\u{B}from a table".into(), false);
        }),
        ("the same in an own field", |version| {
            version.set_field("Own", "copied\u{B}from a table".into(), false);
        }),
        ("a password without the mark", |version| {
            version
                .fields
                .retain(|field| field.name.expose() != "Password");
            version.set_field("Password", "secret".into(), false);
        }),
        ("a mark that no setting asks for", |version| {
            version
                .fields
                .retain(|field| field.name.expose() != "Title");
            version.set_field("Title", "secret".into(), true);
        }),
        ("an own field with a mark", |version| {
            version.set_field("PIN", "0000".into(), true);
        }),
    ];
    for (what, edit) in edits {
        let (database, entry) = with_new_entry(edit);
        assert_same_in_file(database, entry, what);
        // The same as a change of an entry, with a version in the history.
        let (mut database, entry) = with_new_entry(|_| {});
        let mut version = database.entry(entry).unwrap().current.clone();
        edit(&mut version);
        change_entry(&mut database, entry, version, at(2)).unwrap();
        assert_same_in_file(database, entry, what);
    }
}

/// The mark of an own field is content as long as a file can do without it.
#[test]
fn the_mark_of_an_own_field_can_be_changed() {
    for (value, has_changed) in [("0000", true), ("00\u{B}00", false)] {
        let (mut database, entry) = with_new_entry(|version| {
            version.set_field("PIN", value.into(), false);
        });
        let mut version = database.entry(entry).unwrap().current.clone();
        version.fields.retain(|field| field.name.expose() != "PIN");
        version.set_field("PIN", value.into(), true);
        let result = change_entry(&mut database, entry, version, at(1));
        assert_eq!(result, Ok(has_changed));
        assert_same_in_file(database, entry, value);
    }
}

fn only_entry(database: &Database) -> &Entry {
    &database.root.entries[0]
}

/// A text that was encrypted in the file can have characters that XML cannot
/// hold, because it is encrypted again. At another place it would lose them.
#[test]
fn a_secret_text_keeps_its_characters_only_at_its_place() {
    let document = with_entry(
        "<OverrideURL Protected=\"True\">[[a\u{1}b]]</OverrideURL><Tags>t</Tags>\
         <AutoType><DefaultSequence Protected=\"True\">[[c\u{2}d]]</DefaultSequence></AutoType>",
    );
    let (mut database, _) = read(&document).unwrap();
    let before = database.clone();
    let entry = only_entry(&database).uuid();
    let version = only_entry(&database).current.clone();
    let secret = version.override_url.clone();
    let moves: [&dyn Fn(&mut EntryVersion); 4] = [
        &|version| version.tags = secret.clone(),
        &|version| version.background = secret.clone().map(Into::into),
        &|version| {
            let data = version.custom_data.get_or_insert_default();
            data.set(&"key".into(), secret.clone().unwrap(), Value::Absent);
        },
        &|version| version.fields[0].name = secret.clone().unwrap(),
    ];
    for change in moves {
        let mut version = version.clone();
        version.set_field("Title", "x".into(), false);
        change(&mut version);
        let result = change_entry(&mut database, entry, version, at(0));
        assert_eq!(result, problem(EditProblem::Characters));
        assert!(database == before);
    }
    // At its own place it can stay, and even be replaced by another one.
    let mut changed = version.clone();
    changed.set_field("Title", "x".into(), false);
    changed.override_url = Some("e\u{3}f".into());
    assert_eq!(change_entry(&mut database, entry, changed, at(0)), Ok(true));
    assert!(reopened(&database) == as_saved(&database));
    let text = only_entry(&database).current.override_url.as_ref();
    assert_eq!(text.unwrap().expose(), "e\u{3}f");
    // A new entry with the same content has the marks as well.
    let mut copy = only_entry(&database).current.clone();
    copy.uuid = Uuid::ZERO;
    let root = database.root.uuid;
    add_entry(&mut database, root, copy, at(1)).unwrap();
    assert!(reopened(&database) == as_saved(&database));

    // The same for a group.
    let document = with_group("<Name Protected=\"True\">[[a\u{1}b]]</Name>");
    let (mut database, _) = read(&document).unwrap();
    let group = database.root.groups[0].uuid;
    let properties = GroupProperties::of(&database.root.groups[0]).unwrap();
    let moved = GroupProperties {
        notes: properties.name.clone(),
        ..properties.clone()
    };
    let result = change_group(&mut database, group, &moved, at(0));
    assert_eq!(result, problem(EditProblem::Characters));
    let other = GroupProperties {
        name: "c\u{2}".into(),
        notes: "notes".into(),
        ..properties
    };
    assert_eq!(change_group(&mut database, group, &other, at(0)), Ok(true));
    assert_eq!(database.root.groups[0].name(), "c\u{2}");
    assert!(reopened(&database) == as_saved(&database));
}

/// Every text can be encrypted in a file, and with it every character stays.
#[test]
fn every_text_of_an_entry_can_be_a_secret() {
    let secret = |name: &str| format!("<{name} Protected=\"True\">[[{name}\u{1}]]</{name}>");
    let texts = |names: &[&str]| names.iter().map(|name| secret(name)).collect::<String>();
    let document = with_entry(&format!(
        "{}<String>{}<Value>v</Value></String><Binary>{}<Value>AAAA</Value></Binary>\
         <AutoType>{}<Association>{}</Association></AutoType>\
         <CustomData><Item>{}</Item></CustomData>",
        texts(&["ForegroundColor", "BackgroundColor", "OverrideURL", "Tags"]),
        secret("Key"),
        secret("Key"),
        secret("DefaultSequence"),
        texts(&["Window", "KeystrokeSequence"]),
        texts(&["Key", "Value"]),
    ));
    let (mut database, _) = read(&document).unwrap();
    let mut copy = only_entry(&database).current.clone();
    copy.uuid = Uuid::ZERO;
    let root = database.root.uuid;
    add_entry(&mut database, root, copy, at(1)).unwrap();
    let saved = reopened(&database);
    assert!(saved == as_saved(&database));
    let (written, _) = write_with(&saved);
    assert_eq!(written.matches("\u{1}]]").count(), 2 * 11);

    let names = ["Name", "Notes", "DefaultAutoTypeSequence", "Tags"];
    let (mut database, _) = read(&with_group(&texts(&names))).unwrap();
    let group = database.root.groups[0].uuid;
    let properties = GroupProperties {
        name: "a\u{1}".into(),
        notes: "b\u{1}".into(),
        default_auto_type_sequence: "c\u{1}".into(),
        tags: vec!["d\u{1}".into()],
        ..GroupProperties::of(&database.root.groups[0]).unwrap()
    };
    let changed = change_group(&mut database, group, &properties, at(0));
    assert_eq!(changed, Ok(true));
    let saved = reopened(&database);
    assert!(saved == as_saved(&database));
    assert_eq!(write(&saved).matches("\u{1}]]").count(), 4);
}

/// The name for new entries can be a secret as well, and gets into a field
/// without its mark.
#[test]
fn a_secret_user_name_for_new_entries() {
    let name = "<DefaultUserName Protected=\"True\">[[a\u{1}b]]</DefaultUserName>";
    let (mut database, _) = read(&crate::doc::with_meta(name)).unwrap();
    let version = new_entry(&database).unwrap();
    let root = database.root.uuid;
    let entry = add_entry(&mut database, root, version, at(0)).unwrap();
    let current = &database.entry(entry).unwrap().current;
    assert_eq!(current.text("UserName"), "a\u{1}b");
    assert_same_in_file(database.clone(), entry, name);
    assert_eq!(set_default_user_name(&mut database, "x", at(1)), Ok(true));
    assert!(reopened(&database) == as_saved(&database));
}

/// An attribute that nobody knows belongs to the element of a value. Without
/// the value there is no element, neither in memory nor in the file.
#[test]
fn attributes_of_a_value_go_with_it() {
    let document = with_entry(
        "<IconID a=\"1\">1</IconID><Tags a=\"2\">t</Tags>\
         <Times><ExpiryTime a=\"3\">JXQl3Q4AAAA=</ExpiryTime></Times>\
         <AutoType><DefaultSequence a=\"4\">s</DefaultSequence></AutoType>",
    );
    let (mut database, _) = read(&document).unwrap();
    let entry = only_entry(&database).uuid();
    let mut version = only_entry(&database).current.clone();
    version.icon = Value::Absent;
    version.tags = None;
    version.times.as_mut().unwrap().expiry = Value::Absent;
    version.auto_type.as_mut().unwrap().default_sequence = None;
    let wanted = version.clone();
    assert_eq!(change_entry(&mut database, entry, version, at(0)), Ok(true));
    assert!(reopened(&database) == as_saved(&database));
    assert!(!format!("{:?}", only_entry(&database).current).contains("1 attributes"));
    // The same once more is no change.
    let again = change_entry(&mut database, entry, wanted, at(1));
    assert_eq!(again, Ok(false));
    // The version before still has them.
    let written = write(&database);
    for number in 1..=4 {
        let count = written.matches(&format!(" a=\"{number}\"")).count();
        assert_eq!(count, 1, "{number}");
    }

    // A copy of an entry was never in another group.
    let group = format!("<PreviousParentGroup a=\"1\">{OTHER}</PreviousParentGroup>");
    let (mut database, _) = read(&with_entry(&group)).unwrap();
    let mut copy = only_entry(&database).current.clone();
    copy.uuid = Uuid::ZERO;
    let root = database.root.uuid;
    add_entry(&mut database, root, copy, at(0)).unwrap();
    assert!(reopened(&database) == as_saved(&database));
    assert_eq!(write(&database).matches(" a=\"1\"").count(), 1);

    // The same for a group that loses its icon.
    let icon = format!("<CustomIconUUID a=\"1\">{OTHER}</CustomIconUUID>");
    let (mut database, _) = read(&with_group(&icon)).unwrap();
    let group = &database.root.groups[0];
    let properties = GroupProperties {
        custom_icon: None,
        ..GroupProperties::of(group).unwrap()
    };
    let group = group.uuid;
    let changed = change_group(&mut database, group, &properties, at(0));
    assert_eq!(changed, Ok(true));
    assert!(reopened(&database) == as_saved(&database));
    assert!(!write(&database).contains("CustomIconUUID"));

    // What an editor cannot take away from an entry keeps its attributes.
    let document = with_entry(&format!(
        "<PreviousParentGroup a=\"1\">{OTHER}</PreviousParentGroup>\
         <Times><UsageCount a=\"2\">7</UsageCount></Times>"
    ));
    let (mut database, _) = read(&document).unwrap();
    let before = database.clone();
    let entry = only_entry(&database).uuid();
    let mut version = only_entry(&database).current.clone();
    version.previous_parent = Value::Absent;
    version.times.as_mut().unwrap().usage_count = Value::Absent;
    let result = change_entry(&mut database, entry, version, at(0));
    assert_eq!(result, Ok(false));
    assert!(database == before);

    // The reference to a custom icon goes when the icon is deleted.
    let meta = format!(
        "<Meta><CustomIcons><Icon><UUID>{OTHER}</UUID><Data></Data></Icon></CustomIcons></Meta>"
    );
    for document in [
        with_group(&icon),
        with_entry(&icon),
        with_entry(&format!(
            "<History><Entry><UUID>{ENTRY}</UUID>{icon}</Entry></History>"
        )),
    ] {
        let document = document.replace("<Meta></Meta>", &meta);
        let (mut database, _) = read(&document).unwrap();
        let icons = &database.meta.custom_icons.as_ref().unwrap().icons;
        let icon = icons[0].uuid.unwrap();
        delete_icons(&mut database, &[icon], None, at(0)).unwrap();
        assert!(reopened(&database) == as_saved(&database));
        assert!(!write(&database).contains("CustomIconUUID"));
    }
}
