use super::*;
use crate::model::{CustomIcon, CustomIcons, Entry, Field, History, Inheritable, Value};

fn uuid(number: u8) -> Uuid {
    Uuid::from_bytes([number; 16])
}

fn entry(title: &str, fields: &[(&str, &str)]) -> Entry {
    let mut entry = Entry::with_uuid(Uuid::ZERO);
    entry.current.set_field("Title", title.into(), false);
    for (name, value) in fields {
        entry.current.set_field(name, (*value).into(), false);
    }
    entry
}

fn group(name: &str, entries: Vec<Entry>, groups: Vec<Group>) -> Group {
    Group {
        name: Some(name.into()),
        entries,
        groups,
        ..Group::with_uuid(Uuid::ZERO)
    }
}

fn names(found: &Found<'_>) -> Vec<String> {
    let names = found.matches().iter().map(|found| match found.object {
        Object::Entry(entry) => entry.current.title().to_owned(),
        Object::Group(group) => format!("[{}]", group.name()),
    });
    names.collect()
}

fn find(database: &Database, query: &str) -> Vec<String> {
    names(&search(database, &Query::parse(query).unwrap(), &[]).unwrap())
}

fn one(entry: Entry) -> Database {
    Database::new(group("", vec![entry], Vec::new()))
}

#[test]
fn an_entry_is_found_by_everything_that_is_visible() {
    let mut item = entry(
        "Shop",
        &[
            ("UserName", "anna"),
            ("URL", "https://example.org"),
            ("Notes", "bought\nshoes"),
            ("Customer number", "No 4711"),
        ],
    );
    item.current.set_tags(&["money", "two words"]).unwrap();
    let database = one(item);
    for query in [
        "shop",
        "ANN",
        "example.org",
        "shoes",
        "4711",
        "money",
        "\"two words\"",
    ] {
        assert_eq!(find(&database, query), ["Shop"], "{query}");
    }
    // Each term may be in another field, but all have to be somewhere.
    assert_eq!(find(&database, "shoes anna 4711 mon"), ["Shop"]);
    assert_eq!(find(&database, "shoes anna boots"), [""; 0]);
    assert_eq!(find(&database, "shop -boots"), ["Shop"]);
    for excluded in ["shop -anna", "shop -4711", "shop -money"] {
        assert_eq!(find(&database, excluded), [""; 0], "{excluded}");
    }
    // Not across the border of two fields or tags.
    for query in [
        "\"shop anna\"",
        "shopanna",
        "moneytwo",
        "\"money two\"",
        "\"money;two\"",
    ] {
        assert_eq!(find(&database, query), [""; 0], "{query}");
    }
}

#[test]
fn nothing_hidden_is_searched() {
    let mut item = entry("Shop", &[("Password", "secret1"), ("otp", "secret2")]);
    item.current.fields.push(Field {
        name: "PIN name".into(),
        value: "secret3".into(),
        protected: true,
        ..Field::default()
    });
    for name in ["TOTP Seed", "TimeOtp-Secret-Base32", "HmacOtp-Secret"] {
        item.current.set_field(name, "secret4".into(), false);
    }
    let mut old = item.current.clone();
    old.set_field("Title", "secret5".into(), false);
    item.history = Some(History {
        versions: vec![old],
        ..History::default()
    });
    let database = one(item);
    assert_eq!(find(&database, "secret"), [""; 0]);
    assert_eq!(find(&database, "PIN"), [""; 0]);
    assert_eq!(find(&database, "Title"), [""; 0]);
    // It is not revealed by excluding either.
    assert_eq!(find(&database, "shop -secret"), ["Shop"]);
    assert_eq!(find(&database, "00000000"), [""; 0]);
}

#[test]
fn case_and_accents_make_no_difference() {
    let database = Database::new(group(
        "",
        vec![
            entry("Grüne Straße", &[]),
            entry("Gruene STRASSE", &[]),
            entry("ΟΔΟΣ Αθήνα", &[]),
            entry("Đà Nẵng", &[]),
            entry("ISPARTA Işık", &[]),
        ],
        Vec::new(),
    ));
    assert_eq!(find(&database, "grune"), ["Grüne Straße"]);
    assert_eq!(
        find(&database, "strasse"),
        ["Grüne Straße", "Gruene STRASSE"]
    );
    assert_eq!(
        find(&database, "STRAẞE"),
        ["Grüne Straße", "Gruene STRASSE"]
    );
    assert_eq!(find(&database, "οδος αθηνα"), ["ΟΔΟΣ Αθήνα"]);
    assert_eq!(find(&database, "da nang"), ["Đà Nẵng"]);
    assert_eq!(find(&database, "ısparta isik"), ["ISPARTA Işık"]);
}

#[test]
fn groups_are_found_by_name_notes_tags_and_icon() {
    let mut inner = group("Banks", Vec::new(), Vec::new());
    inner.notes = Some("all accounts".into());
    inner.set_tags(&["money"]).unwrap();
    inner.icon = 2.into();
    let database = Database::new(group("Root", Vec::new(), vec![inner]));
    for query in ["bank", "accounts", "mon", "bank money"] {
        assert_eq!(find(&database, query), ["[Banks]"], "{query}");
    }
    assert_eq!(find(&database, "bank -money"), [""; 0]);
    let query = Query::parse("wárning").unwrap();
    let found = search(&database, &query, &["Key", "World", "Warning"]).unwrap();
    assert_eq!(names(&found), ["[Banks]"]);
}

#[test]
fn tags_of_groups_count_for_the_entries_in_them() {
    let deep = group("deep", vec![entry("low", &[])], Vec::new());
    let mut middle = group("middle", vec![entry("mid", &[])], vec![deep]);
    middle.set_tags(&["Müll", "work"]).unwrap();
    let beside = group("beside", vec![entry("other", &[])], Vec::new());
    let mut root = group("root", vec![entry("top", &[])], vec![middle, beside]);
    root.set_tags(&["family"]).unwrap();
    let database = Database::new(root);
    assert_eq!(find(&database, "mull"), ["[middle]", "mid", "low"]);
    assert_eq!(find(&database, "work low"), ["low"]);
    assert_eq!(find(&database, "family -work"), ["[root]", "top", "other"]);
    assert_eq!(find(&database, "family work"), ["mid", "low"]);
}

#[test]
fn icons_are_found_by_the_name_of_what_is_shown() {
    let with = |title: &str, icon: u32, custom: Option<u8>| {
        let mut entry = entry(title, &[]);
        entry.current.icon = icon.into();
        entry.current.custom_icon = custom.map_or(Value::Absent, |number| uuid(number).into());
        entry
    };
    let mut database = Database::new(group(
        "",
        vec![
            with("built-in", 1, None),
            with("custom", 1, Some(1)),
            with("custom without name", 1, Some(2)),
            with("missing custom", 1, Some(3)),
            with("unknown number", 4_000_000_000, None),
        ],
        Vec::new(),
    ));
    let icon = |number: u8, name: Option<&str>| CustomIcon {
        uuid: Some(uuid(number)),
        name: name.map(Into::into),
        ..CustomIcon::default()
    };
    database.meta.custom_icons = Some(CustomIcons {
        icons: vec![
            icon(1, Some("old")),
            icon(2, None),
            icon(1, Some("Bücherei")),
        ],
        ..CustomIcons::default()
    });
    let find = |query: &str| {
        let query = Query::parse(query).unwrap();
        names(&search(&database, &query, &["", "Wörld"]).unwrap())
    };
    assert_eq!(find("world"), ["built-in", "missing custom"]);
    assert_eq!(find("bucherei"), ["custom"]);
    assert_eq!(find("old"), [""; 0]);
    assert_eq!(find("custom buch"), ["custom"]);
    // An excluded term does not look at icons.
    assert_eq!(find("built -world"), ["built-in"]);
}

#[test]
fn groups_with_searching_switched_off_are_left_out() {
    let set = |mut group: Group, value| {
        group.searching_enabled = value;
        group
    };
    let on_again = set(
        group("x on", vec![entry("x3", &[])], Vec::new()),
        Inheritable::Yes.into(),
    );
    let inherits = group("x inherits", vec![entry("x2", &[])], vec![on_again]);
    let off = set(
        group("x off", vec![entry("x1", &[])], vec![inherits]),
        Inheritable::No.into(),
    );
    let unreadable = set(
        group("x odd", vec![entry("x4", &[])], Vec::new()),
        Value::Unreadable("x".into()),
    );
    let mut database = Database::new(group("x root", Vec::new(), vec![off, unreadable]));
    assert_eq!(
        find(&database, "x"),
        ["[x root]", "[x on]", "x3", "[x odd]", "x4"]
    );
    database.root.searching_enabled = Inheritable::No.into();
    assert_eq!(find(&database, "x"), ["[x on]", "x3"]);
}

#[test]
fn matches_come_in_the_order_of_the_tree_with_their_path() {
    let deep = group("x3", vec![entry("x4", &[])], Vec::new());
    let first = group("a", vec![entry("x1", &[]), entry("x2", &[])], vec![deep]);
    let second = group("x5", vec![entry("x6", &[])], Vec::new());
    let database = Database::new(group("root", vec![entry("x0", &[])], vec![first, second]));
    let found = search(&database, &Query::parse("x").unwrap(), &[]).unwrap();
    assert_eq!(
        names(&found),
        ["x0", "x1", "x2", "[x3]", "x4", "[x5]", "x6"]
    );
    let paths: Vec<String> = found
        .matches()
        .iter()
        .map(|one| {
            let path = found.path(one);
            let names: Vec<&str> = path.iter().map(|group| group.name()).collect();
            names.join("/")
        })
        .collect();
    assert_eq!(
        paths,
        [
            "root",
            "root/a",
            "root/a",
            "root/a",
            "root/a/x3",
            "root",
            "root/x5"
        ]
    );

    let found = search(&database, &Query::parse("root").unwrap(), &[]).unwrap();
    assert!(found.path(&found.matches()[0]).is_empty());
}

#[test]
fn an_empty_query_finds_nothing() {
    let database = one(entry("x", &[]));
    for query in ["", "  ", "\"\"", "\u{301}"] {
        assert_eq!(find(&database, query), [""; 0], "{query:?}");
    }
    assert_eq!(find(&database, "-y"), ["[]", "x"]);
}

/// A tree that no file can contain, but that must not end the program.
#[test]
fn a_very_deep_tree_costs_no_stack() {
    let mut inner = group("x", vec![entry("x", &[])], Vec::new());
    for _ in 0..5000 {
        inner = group("y", Vec::new(), vec![inner]);
    }
    let mut database = Database::new(inner);
    let found = search(&database, &Query::parse("x").unwrap(), &[]).unwrap();
    assert_eq!(found.matches().len(), 2);
    assert_eq!(found.path(&found.matches()[1]).len(), 5001);
    // The tree itself is released with recursion.
    while let Some(next) = database.root.groups.pop() {
        database.root = next;
    }
}
