//! Groups and entries without an identifier get one that follows from the
//! document, so that everybody who opens it finds the same objects.

use std::collections::BTreeSet;

use keemesh_core::{
    kdbx::Limits,
    model::{Database, Uuid},
    xml::{self, Remarks},
};

use crate::doc::{INNER, TOP, ZERO, read, read_plain, unlocked, with_top, write};

fn created(count: u64) -> Remarks {
    let mut remarks = Remarks::default();
    remarks.created_uuids = count;
    remarks
}

fn title(title: &str) -> String {
    format!("<String><Key>Title</Key><Value>{title}</Value></String>")
}

fn named(name: &str) -> String {
    format!("<Name>{name}</Name>")
}

/// All groups and entries in the order of the document.
fn uuids(database: &Database) -> Vec<Uuid> {
    let groups = database.groups().map(|group| group.uuid);
    let entries = database.entries().map(|entry| entry.uuid());
    groups.chain(entries).collect()
}

fn assert_different(uuids: &[Uuid]) {
    let different: BTreeSet<&Uuid> = uuids.iter().collect();
    assert_eq!(different.len(), uuids.len());
    assert!(uuids.iter().all(|uuid| !uuid.is_zero()));
}

/// The entry with this title, or the group with this name.
fn find(database: &Database, name: &str) -> Uuid {
    let entry = database
        .entries()
        .find(|entry| entry.current.title() == name);
    let group = database.groups().find(|group| group.name() == name);
    entry
        .map(|entry| entry.uuid())
        .or(group.map(|group| group.uuid))
        .unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn every_opening_finds_the_same_objects() {
    let entry = format!("<Entry>{}<History><Entry/></History></Entry>", title("e"));
    let document = with_top(&format!(
        "{entry}<Entry><UUID>{ZERO}</UUID></Entry>\
         <Group>{}{entry}<Group>{entry}{entry}</Group></Group><Group><UUID/></Group>",
        named("g")
    ));
    let (first, found) = read(&document).unwrap();
    assert_eq!(found, created(8));
    assert_different(&uuids(&first));
    let (second, _) = read(&document).unwrap();
    assert!(first == second);
    // From the first save on they are in the file.
    let saved = read_plain(&write(&first));
    assert!(saved.root == first.root);
    for entry in saved.entries() {
        assert!(entry.versions().all(|version| version.uuid == entry.uuid()));
    }
}

/// Another program or another version of this one has to come to the same
/// result, so it can never change.
#[test]
fn the_identifiers_are_fixed() {
    let times = "<Times><CreationTime>JXQl3Q4AAAA=</CreationTime></Times>";
    let document = with_top(&format!(
        "<Group>{}{times}</Group><Entry>{}{times}</Entry><Entry/><Entry/>",
        named("ä"),
        title("t")
    ));
    let (database, _) = read(&document).unwrap();
    let hex = |uuid: &Uuid| {
        let bytes = uuid.as_bytes().iter();
        bytes.map(|byte| format!("{byte:02x}")).collect::<String>()
    };
    let found: Vec<String> = uuids(&database)[1..].iter().map(hex).collect();
    // Calculated by another program from the description of the encoding.
    let expected = [
        "9ad6cf03a13c3172070196d366995be9",
        "8fd0aa185ef52003e38a9dca0da5163f",
        "899a9f52c0e7ed154b95b053fa3cf6ea",
        "5384602d70af88bc9eb53c5c307de1d1",
    ];
    assert_eq!(found, expected);
}

#[test]
fn objects_that_differ_in_nothing_are_different_objects() {
    let group = format!("<Group>{}<Entry/><Entry/></Group>", named("g"));
    let document = with_top(&format!("{group}{group}<Entry/><Entry/><Entry/>"));
    let (database, found) = read(&document).unwrap();
    assert_eq!(found, created(9));
    assert_different(&uuids(&database));
}

/// Where the parts of an object stand and in which order different objects
/// follow each other makes no difference.
#[test]
fn the_order_in_the_document_does_not_matter() {
    let inner = format!("<Entry>{}</Entry>", title("inner"));
    let uuid = format!("<UUID>{TOP}</UUID>");
    let one = format!("<Entry>{}<IconID>1</IconID></Entry>", title("one"));
    let other = format!("<Entry><IconID>1</IconID>{}</Entry>", title("other"));
    let group = format!("<Group>{}{inner}</Group>", named("group"));
    let turned = format!("<Group>{inner}{}</Group>", named("group"));
    let with = |content: String| {
        let document = format!("<KeePassFile><Root><Group>{content}</Group></Root></KeePassFile>");
        read(&document).unwrap().0
    };
    let first = with(format!("{uuid}{one}{other}{group}"));
    for next in [
        with(format!("{turned}{other}{one}{uuid}")),
        with(format!("{other}{uuid}{turned}{one}")),
    ] {
        for name in ["one", "other", "group", "inner"] {
            assert_eq!(find(&first, name), find(&next, name), "{name}");
        }
    }
}

/// What belongs to the identity of an object, and what does not.
#[test]
fn an_identifier_follows_from_the_place_the_time_and_the_name() {
    let id = |object: &str| {
        let (database, _) = read(&with_top(object)).unwrap();
        *uuids(&database).last().unwrap()
    };
    let time = |time: &str| format!("<Times><CreationTime>{time}</CreationTime></Times>");
    let same = id(&format!(
        "<Entry>{}{}</Entry>",
        title("x"),
        time("JXQl3Q4AAAA=")
    ));
    for object in [
        format!("<Entry>{}{}</Entry>", title("y"), time("JXQl3Q4AAAA=")),
        format!("<Entry>{}{}</Entry>", title("x"), time("JnQl3Q4AAAA=")),
        format!("<Entry>{}{}</Entry>", title("x"), time("unreadable")),
        format!("<Entry>{}{}</Entry>", title("x"), time("AAAAAAAAAAA=")),
        format!("<Entry>{}</Entry>", time("JXQl3Q4AAAA=")),
        format!("<Group>{}{}</Group>", named("x"), time("JXQl3Q4AAAA=")),
        format!(
            "<Group><Entry>{}{}</Entry></Group>",
            title("x"),
            time("JXQl3Q4AAAA=")
        ),
    ] {
        assert_ne!(id(&object), same, "{object}");
    }
    let without_time = id(&format!("<Entry>{}</Entry>", title("x")));
    let zero = id(&format!(
        "<Entry>{}{}</Entry>",
        title("x"),
        time("AAAAAAAAAAA=")
    ));
    assert_ne!(without_time, zero);
    // An entry that was changed on one device is still the same one.
    let changed = format!(
        "<Entry>{}{}<Tags>t</Tags><String><Key>Password</Key><Value>new</Value></String></Entry>",
        title("x"),
        time("JXQl3Q4AAAA=")
    );
    assert_eq!(id(&changed), same);
}

#[test]
fn the_topmost_group_without_an_identifier() {
    let document =
        |content: &str| format!("<KeePassFile><Root><Group>{content}</Group></Root></KeePassFile>");
    let text = document(&format!("{}<Entry/><Group/>", named("Top")));
    let (first, found) = read(&text).unwrap();
    assert_eq!(found, created(3));
    assert!(read(&text).unwrap().0 == first);
    assert_different(&uuids(&first));
    let (other, _) = read(&document(&format!("{}<Entry/>", named("Other")))).unwrap();
    assert_ne!(other.root.uuid, first.root.uuid);
    // The objects in it follow it.
    assert_ne!(other.root.entries[0].uuid(), first.root.entries[0].uuid());
}

/// An identifier that another object has already is never given twice,
/// wherever that object stands.
#[test]
fn a_calculated_identifier_is_never_one_of_another_object() {
    let nameless = format!("<Entry>{}</Entry>", title("x"));
    let (first, _) = read(&with_top(&nameless)).unwrap();
    let uuid = first.root.entries[0].uuid();
    let uuid = xml_text(uuid);
    let entry = format!("<Entry><UUID>{uuid}</UUID></Entry>");
    let group = format!("<Group><UUID>{uuid}</UUID></Group>");
    let mut found = BTreeSet::new();
    for document in [
        format!("{nameless}{entry}"),
        format!("{entry}{nameless}"),
        format!("{nameless}{group}"),
        format!("{group}{nameless}"),
        format!("{nameless}<Group><UUID>{INNER}</UUID>{entry}</Group>"),
    ] {
        let (database, remarks) = read(&with_top(&document)).unwrap();
        assert_eq!(remarks, created(1));
        assert_different(&uuids(&database));
        found.insert(find(&database, "x"));
    }
    // The next free one, in all cases the same.
    assert_eq!(found.len(), 1);
}

fn xml_text(uuid: Uuid) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(uuid.as_bytes())
}

/// Many objects that are all equal, and groups inside each other. Neither the
/// time nor the stack may grow with them more than with other objects.
#[test]
fn many_objects_without_an_identifier() {
    let count = 50_000;
    let deep = 200;
    let document = with_top(&format!(
        "{}{}{}",
        "<Entry/>".repeat(count),
        "<Group>".repeat(deep),
        "</Group>".repeat(deep)
    ));
    let file = unlocked(&document, &[]);
    let start = std::time::Instant::now();
    let (database, found) = xml::read(&file.payload, &Limits::DESKTOP).unwrap();
    assert!(start.elapsed().as_secs() < 20);
    assert_eq!(found, created(u64::try_from(count + deep).unwrap()));
    assert_different(&uuids(&database));
}
