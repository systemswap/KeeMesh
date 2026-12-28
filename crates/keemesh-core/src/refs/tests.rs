use std::time::Instant;

use super::*;
use crate::model::{Field, Group, Inheritable, Uuid};

fn uuid(number: u8) -> Uuid {
    Uuid::from_bytes([number; 16])
}

fn entry(number: u8, fields: &[(&str, &str)]) -> Entry {
    let mut entry = Entry::with_uuid(uuid(number));
    for (name, value) in fields {
        entry.current.set_field(name, (*value).into(), false);
    }
    entry
}

fn database(entries: Vec<Entry>) -> Database {
    Database::new(Group {
        entries,
        ..Group::with_uuid(uuid(0xFF))
    })
}

/// Two entries with a value in every field.
fn two() -> Database {
    let fields = |n: &'static str, title: &'static str| {
        [
            ("Title", title),
            ("UserName", "anna"),
            ("Password", "secret"),
            ("URL", "https://example.org"),
            ("Notes", "two\nlines"),
            ("Customer", n),
        ]
    };
    database(vec![
        entry(0xA1, &fields("4711", "First Shop")),
        entry(0xB2, &fields("4712", "Second Shöp")),
    ])
}

fn text_of(database: &Database, text: &str) -> String {
    let resolved = resolve_text(database, text).unwrap();
    resolved.text.expose().to_owned()
}

fn reasons(resolved: &Resolved) -> Vec<(&str, Reason)> {
    let unresolved = resolved.unresolved.iter();
    let unresolved = unresolved.map(|one| (&resolved.text.expose()[one.range.clone()], one.reason));
    unresolved.collect()
}

#[test]
fn every_field_can_be_wanted() {
    let database = two();
    let id = "B2".repeat(16);
    for (letter, value) in [
        ('T', "Second Shöp"),
        ('U', "anna"),
        ('A', "https://example.org"),
        ('P', "secret"),
        ('N', "two\nlines"),
        ('I', &*id),
    ] {
        let expected = format!("<{value}>");
        assert_eq!(
            text_of(&database, &format!("<{{REF:{letter}@I:{id}}}>")),
            expected
        );
        let small = format!(
            "<{{ref:{}@i:{}}}>",
            letter.to_ascii_lowercase(),
            id.to_lowercase()
        );
        assert_eq!(text_of(&database, &small), expected);
    }
}

#[test]
fn every_field_can_be_searched() {
    let database = two();
    for (reference, title) in [
        ("{REF:T@T:second}", "Second Shöp"),
        ("{REF:T@T:shop}", "First Shop"),
        ("{REF:T@T:shop -first}", "Second Shöp"),
        ("{REF:T@T:shop second}", "Second Shöp"),
        ("{REF:T@T:\"first shop\"}", "First Shop"),
        ("{REF:T@U:ann}", "First Shop"),
        ("{REF:T@A:example}", "First Shop"),
        ("{REF:T@P:secret}", "First Shop"),
        ("{REF:T@N:lines}", "First Shop"),
        ("{REF:T@I:b2b2}", "Second Shöp"),
        ("{REF:T@O:4712}", "Second Shöp"),
    ] {
        assert_eq!(text_of(&database, reference), title, "{reference}");
    }
    // Only in the field that is named, and not in names of fields.
    for reference in [
        "{REF:T@T:anna}",
        "{REF:T@O:anna}",
        "{REF:T@O:customer}",
        "{REF:T@I:b2-b2}",
        "{REF:T@T:\"shop first\"}",
    ] {
        let resolved = resolve_text(&database, reference).unwrap();
        assert_eq!(reasons(&resolved), [(reference, Reason::NoTarget)]);
    }
}

#[test]
fn the_first_match_in_the_order_of_the_tree_counts() {
    let group = |entries, groups, searching: Inheritable| Group {
        entries,
        groups,
        searching_enabled: searching.into(),
        ..Group::with_uuid(uuid(0xFE))
    };
    let named = |name| vec![entry(1, &[("Title", "x"), ("UserName", name)])];
    let deep = group(named("deep"), Vec::new(), Inheritable::Inherit);
    let first = group(Vec::new(), vec![deep], Inheritable::No);
    let second = group(named("second"), Vec::new(), Inheritable::Inherit);
    let mut database = Database::new(group(Vec::new(), vec![first, second], Inheritable::Yes));
    // Also in a group for which searching is switched off.
    assert_eq!(text_of(&database, "{REF:U@T:x}"), "deep");
    database.root.entries = named("top");
    assert_eq!(text_of(&database, "{REF:U@T:x}"), "top");
}

#[test]
fn what_is_no_reference_stays() {
    let database = two();
    for text in [
        "",
        "plain",
        "{USERNAME} {TITLE} {CMD:/x/} {",
        "{REF:",
        "{REF:T@T:first",
        "{REF}",
        "{ REF:T@T:first}",
        "{REFT@T:first}",
        "{ä{R",
    ] {
        let resolved = resolve_text(&database, text).unwrap();
        assert_eq!(resolved.text.expose(), text);
        assert!(resolved.unresolved.is_empty(), "{text}");
        assert!(!has_references(text), "{text}");
    }
    for text in [
        "{REF:}",
        "{REF:T}",
        "{REF:T@}",
        "{REF:T@T}",
        "{REF:T@T:}",
        "{REF:T@T: }",
        "{REF:T@T:\"\"}",
        "{REF:X@T:first}",
        "{REF:O@T:first}",
        "{REF:T@X:first}",
        "{REF: T@T:first}",
        "{REF:T @T:first}",
        "{REF:T-T:first}",
        "{REF:TT@T:first}",
        "{REF:ä@T:first}",
    ] {
        let resolved = resolve_text(&database, text).unwrap();
        assert_eq!(resolved.text.expose(), text);
        assert_eq!(reasons(&resolved), [(text, Reason::Malformed)]);
        assert!(has_references(text), "{text}");
    }
    // The others in the same text are resolved all the same.
    let text = "ä {REF:T@T:none} {REF:T@T:first} {REF:X} {TITLE} {REF:U@T:second}";
    let resolved = resolve_text(&database, text).unwrap();
    let expected = "ä {REF:T@T:none} First Shop {REF:X} {TITLE} anna";
    assert_eq!(resolved.text.expose(), expected);
    assert_eq!(
        reasons(&resolved),
        [
            ("{REF:T@T:none}", Reason::NoTarget),
            ("{REF:X}", Reason::Malformed)
        ]
    );
}

#[test]
fn something_protected_makes_the_whole_text_protected() {
    let mut item = entry(
        1,
        &[("Title", "x"), ("Password", "p"), ("Notes", "{REF:P@T:x}")],
    );
    item.current.set_field("URL", "a".into(), false);
    item.current.fields.push(Field {
        name: "UserName".into(),
        value: "u".into(),
        protected: true,
        ..Field::default()
    });
    let mut database = database(vec![item]);
    for (text, is_protected) in [
        ("no reference", false),
        ("{REF:T@T:x}", false),
        ("{REF:A@T:x}", false),
        ("{REF:I@T:x}", false),
        // Marked in the entry.
        ("{REF:U@T:x}", true),
        ("{REF:P@T:x}", true),
        // Two steps away.
        ("{REF:T@T:x} {REF:N@T:x}", true),
        ("{REF:P@T:nothing}", false),
        // Searching in something protected inserts nothing of it.
        ("{REF:T@P:p}", false),
    ] {
        let resolved = resolve_text(&database, text).unwrap();
        assert_eq!(resolved.is_protected, is_protected, "{text}");
    }
    // Marked by the settings of the database, and the start itself.
    let field = |database: &Database, name| {
        resolve_field(database, &database.root.entries[0], name)
            .unwrap()
            .is_protected
    };
    assert!(!field(&database, "Title") && !field(&database, "URL"));
    assert!(field(&database, "Password") && field(&database, "UserName"));
    assert!(field(&database, "Notes"));
    let protection = crate::model::MemoryProtection {
        title: true.into(),
        ..Default::default()
    };
    database.meta.memory_protection = Some(protection);
    assert!(field(&database, "Title"));
    assert!(resolve_text(&database, "{REF:T@T:x}").unwrap().is_protected);
}

#[test]
fn a_field_that_does_not_exist() {
    let database = database(vec![entry(1, &[("Title", "x")])]);
    let resolved = resolve_field(&database, &database.root.entries[0], "URL").unwrap();
    assert!(resolved.text.is_empty() && resolved.unresolved.is_empty());
    // An empty value is inserted like any other.
    assert_eq!(text_of(&database, "<{REF:A@T:x}>"), "<>");
}

/// A chain of entries, each with a reference to the next one.
fn chain(length: u8) -> Database {
    let entries = (0..=length).map(|number| {
        let next = format!(
            "{}{{REF:N@I:{}}}",
            number % 10,
            format!("{:02X}", number + 1).repeat(16)
        );
        let text = if number == length { "end" } else { &next };
        entry(number, &[("Notes", text)])
    });
    database(entries.collect())
}

#[test]
fn ten_levels_are_resolved_and_no_more() {
    let start = |database: &Database| {
        let resolved = resolve_field(database, &database.root.entries[0], "Notes").unwrap();
        let reasons: Vec<Reason> = resolved.unresolved.iter().map(|one| one.reason).collect();
        (resolved.text.expose().to_owned(), reasons)
    };
    assert_eq!(start(&chain(10)), ("0123456789end".to_owned(), Vec::new()));
    let (text, reasons) = start(&chain(11));
    assert_eq!(text, format!("01234567890{{REF:N@I:{}}}", "0B".repeat(16)));
    assert_eq!(reasons, [Reason::TooDeep]);
}

#[test]
fn loops_end() {
    let database = database(vec![
        entry(1, &[("Title", "self"), ("Notes", "a {REF:N@T:self} b")]),
        entry(
            2,
            &[
                ("Title", "ping"),
                ("Notes", "1 {REF:N@T:pong}"),
                ("URL", "{REF:N@T:ping}"),
            ],
        ),
        entry(3, &[("Title", "pong"), ("Notes", "2 {REF:N@T:ping}")]),
    ]);
    let field = |index: usize, name| {
        let resolved = resolve_field(&database, &database.root.entries[index], name).unwrap();
        let reasons: Vec<_> = resolved.unresolved.iter().map(|one| one.reason).collect();
        assert_eq!(reasons, [Reason::Loop]);
        resolved.text.expose().to_owned()
    };
    assert_eq!(field(0, "Notes"), "a {REF:N@T:self} b");
    assert_eq!(field(1, "Notes"), "1 2 {REF:N@T:ping}");
    assert_eq!(field(2, "Notes"), "2 1 {REF:N@T:pong}");
    // Another field of the same entry is no loop yet.
    assert_eq!(field(1, "URL"), "1 2 {REF:N@T:ping}");
    // The start is not known here, so it takes one round more.
    assert_eq!(text_of(&database, "{REF:N@T:self}"), "a {REF:N@T:self} b");
}

#[test]
fn the_same_reference_twice_is_no_loop() {
    let database = two();
    let twice = "{REF:U@T:first}{REF:U@T:first}";
    let resolved = resolve_text(&database, twice).unwrap();
    assert_eq!(resolved.text.expose(), "annaanna");
    assert!(resolved.unresolved.is_empty());
}

#[test]
fn a_text_that_doubles_with_each_step_stays_small() {
    // Each entry refers to the next one ten times: ten thousand million texts.
    let entries = (0..=10_u8).map(|number| {
        let next = format!("{{REF:N@I:{}}}", format!("{:02X}", number + 1).repeat(16));
        entry(number, &[("Notes", &next.repeat(10))])
    });
    let database = database(entries.collect());
    let start = Instant::now();
    let resolved = resolve_field(&database, &database.root.entries[0], "Notes").unwrap();
    assert!(start.elapsed().as_secs() < 5);
    assert!(resolved.text.expose().len() < 1 << 20);
    assert!(
        resolved
            .unresolved
            .iter()
            .any(|one| one.reason == Reason::TooMany)
    );
}

#[test]
fn at_most_a_hundred_references_are_looked_up() {
    let database = two();
    for (reference, value) in [
        ("{REF:U@T:first}", "anna"),
        ("{REF:U@T:none}", "{REF:U@T:none}"),
    ] {
        let resolved = resolve_text(&database, &reference.repeat(101)).unwrap();
        let expected = format!("{}{reference}", value.repeat(100));
        assert_eq!(resolved.text.expose(), expected);
        assert_eq!(resolved.unresolved.last().unwrap().reason, Reason::TooMany);
    }
}

/// A single reference can also be made so that it takes minutes: with a
/// hundred thousand different terms, or with fewer ones and a long title that
/// contains none of them.
#[test]
fn a_reference_with_many_terms_is_given_up() {
    for (title, count, reason) in [
        (1000, 10_000, None),
        (10_000, 10_000, Some(Reason::TooMany)),
        (1, 100_000, Some(Reason::TooMany)),
    ] {
        let database = database(vec![entry(1, &[("Title", &"a".repeat(title))])]);
        let terms: String = (0..count).map(|number| format!("-{number} ")).collect();
        let resolved = resolve_text(&database, &format!("{{REF:U@T:{terms}}}")).unwrap();
        let found = resolved.unresolved.first().map(|one| one.reason);
        assert_eq!(found, reason, "{title}, {count}");
    }
}

/// Taking a long text apart is work as well: after the first reference that
/// is too long for it, the others are not even looked at.
#[test]
fn many_references_with_many_terms_are_given_up_together() {
    let database = database(vec![entry(1, &[("Title", "x"), ("UserName", "anna")])]);
    let terms = "a ".repeat(200_000);
    let text = format!("{{REF:U@T:x}}{{REF:U@T:{terms}}}{{REF:U@T:x}}");
    let resolved = resolve_text(&database, &text).unwrap();
    assert!(resolved.text.expose().starts_with("anna{REF:"));
    let reasons: Vec<_> = resolved.unresolved.iter().map(|one| one.reason).collect();
    assert_eq!(reasons, [Reason::TooMany; 2]);
}

#[test]
fn the_length_of_the_result_is_limited() {
    let big = "x".repeat(MAX_LENGTH / 4);
    let database = database(vec![entry(1, &[("Title", "big"), ("Notes", &big)])]);
    let resolved = resolve_text(&database, &"{REF:N@T:big}".repeat(5)).unwrap();
    // Three times the value and twice the reference: a fourth value would
    // take the place that the last reference needs.
    let expected = format!("{}{}", big.repeat(3), "{REF:N@T:big}".repeat(2));
    assert!(resolved.text.expose() == expected);
    assert_eq!(reasons(&resolved), [("{REF:N@T:big}", Reason::TooLong); 2]);
    let resolved = resolve_text(&database, &"{REF:N@T:big}".repeat(4)).unwrap();
    assert_eq!(resolved.text.expose().len(), MAX_LENGTH);

    // A text that is longer itself is shown, and may become shorter.
    let long = format!("{}{{REF:N@T:big}}{{REF:T@T:big}}", "y".repeat(MAX_LENGTH));
    let resolved = resolve_text(&database, &long).unwrap();
    assert!(resolved.text.expose().ends_with("y{REF:N@T:big}big"));
}

#[test]
fn hostile_texts_end_quickly() {
    let notes = "ab".repeat(8 << 20);
    let mut entries = vec![entry(1, &[("Title", "x"), ("Notes", &notes)])];
    entries.extend((2..200).map(|number| entry(number, &[("Title", "y")])));
    let database = database(entries);
    let many_terms: String = (0..100_000).map(|number| format!("a{number:x} ")).collect();
    for text in [
        "{REF:".repeat(200_000),
        format!("{}}}", "{REF:".repeat(200_000)),
        "{REF:}".repeat(200_000),
        "{".repeat(1_000_000),
        "}".repeat(1_000_000),
        "{REF:T@N:zz}".repeat(80_000),
        (0..200)
            .map(|number| format!("{{REF:T@N:zz{number}}}"))
            .collect(),
        format!("{{REF:T@N:{}}}", "a ".repeat(500_000)),
        format!("{{REF:T@N:{many_terms}}}"),
        (0..200)
            .map(|number| format!("{{REF:T@N:{number} {many_terms}}}"))
            .collect(),
    ] {
        let start = Instant::now();
        let resolved = resolve_text(&database, &text).unwrap();
        let head = &text[..30.min(text.len())];
        assert!(
            start.elapsed().as_secs() < 5,
            "{head}: {:?}",
            start.elapsed()
        );
        assert!(resolved.text.expose().len() <= text.len().max(MAX_LENGTH));
    }
}

#[test]
fn nothing_secret_is_in_the_debug_output() {
    let database = two();
    let resolved = resolve_text(&database, "{REF:P@T:first} {REF:P@T:nothing}").unwrap();
    let output = format!("{resolved:?}");
    assert!(
        !output.contains("secret") && !output.contains("nothing"),
        "{output}"
    );
}

/// The first time the entries are looked at, after that a list is prepared.
#[test]
fn identifiers_are_found_in_both_ways() {
    let mut entries = two().root.entries;
    entries.push(entry(0xA1, &[("Title", "The same identifier")]));
    let database = database(entries);
    let texts = [
        ("A1".repeat(16), Some("First Shop")),
        ("b2".repeat(16), Some("Second Shöp")),
        ("bB".repeat(16), None),
        // A part of one, one with something behind it, and none.
        ("B2".repeat(15), Some("Second Shöp")),
        ("B2".repeat(17), None),
        ("G2".repeat(16), None),
    ];
    let texts = texts.map(|(digits, title)| (format!("{{REF:T@I:{digits}}}"), title));
    let mut references = References::new(&database);
    for _ in 0..3 {
        for (text, title) in &texts {
            let expected = title.unwrap_or(text);
            assert_eq!(text_of(&database, text), expected);
            let resolved = references.resolve_text(text).unwrap();
            assert_eq!(resolved.text.expose(), expected);
        }
    }
}

/// Every text has its own limit, and all of them together have one as well.
#[test]
fn many_texts_have_a_common_limit() {
    let notes = "x".repeat(MAX_WORK - (1 << 16));
    let mut entries = two().root.entries;
    entries.insert(0, entry(1, &[("Notes", &notes), ("Title", "Large")]));
    let database = database(entries);
    let searched = |spaces| format!("{{REF:T@N:lines{}}}", " ".repeat(spaces));
    let texts: Vec<String> = (0..12).map(searched).collect();
    let by_identifier = format!("{{REF:U@I:{}}}", "B2".repeat(16));

    let mut references = References::new(&database);
    for (index, text) in texts.iter().enumerate() {
        let resolved = references.resolve_text(text).unwrap();
        if index < 9 {
            assert_eq!(resolved.text.expose(), "First Shop", "{index}");
        } else {
            assert_eq!(reasons(&resolved), [(&**text, Reason::TooMany)]);
        }
    }
    // What was found before and what needs no search still works.
    for (text, expected) in [(&texts[0], "First Shop"), (&by_identifier, "anna")] {
        let resolved = references.resolve_text(text).unwrap();
        assert_eq!(resolved.text.expose(), expected);
    }
}
