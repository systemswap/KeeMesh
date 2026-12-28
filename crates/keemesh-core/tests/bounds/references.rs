//! References to fields of other entries.

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    model::Database,
    refs::{self, References},
};

use crate::{
    Work, assert_says, code,
    doc::{read, read_plain, with_entry, with_top},
};

fn notes(text: &str) -> Database {
    let notes = format!("<String><Key>Notes</Key><Value>{text}</Value></String>");
    read_plain(&with_entry(&notes))
}

/// Resolves the notes of the first entry and says why that did not work.
fn resolve(database: &Database) -> String {
    match refs::resolve_field(database, &database.root.entries[0], "Notes") {
        Ok(resolved) => format!("{:?}", resolved.unresolved[0].reason),
        Err(error) => code::<()>(Err(error)).into(),
    }
}

/// Every word needs much more memory than its text.
#[test]
fn a_reference_with_very_many_words() {
    let prepare = || {
        let database = notes(&format!("{{REF:T@T:{}}}", "a ".repeat(1 << 19)));
        Box::new(move || resolve(&database)) as Work
    };
    let test = "references::a_reference_with_very_many_words";
    assert_says(test, prepare, "TooMany");
}

/// A list that shows the title of every entry with its references resolved.
fn titles(entries: &str) -> Work {
    let (database, _) = read(&with_top(entries)).unwrap();
    Box::new(move || {
        let mut references = References::new(&database);
        let titles = database.root.entries.iter().map(|entry| {
            let title = references.resolve_field(entry, "Title").unwrap();
            usize::from(title.unresolved.is_empty())
        });
        format!("{} resolved", titles.sum::<usize>())
    })
}

/// Ordinary references: each entry of the first half has the title of one of
/// the other half.
#[test]
fn a_list_of_thousands_of_references() {
    let prepare = || {
        let count = 20_000_u128;
        let entry = |number: u128| {
            let uuid = STANDARD.encode(number.to_be_bytes());
            let target = count - number;
            let title = if target > number {
                format!("{{REF:T@I:{target:032X}}}")
            } else {
                "Title".into()
            };
            format!(
                "<Entry><UUID>{uuid}</UUID><String><Key>Title</Key><Value>{title}</Value>\
                 </String></Entry>"
            )
        };
        titles(&(1..count).map(entry).collect::<String>())
    };
    let test = "references::a_list_of_thousands_of_references";
    assert_says(test, prepare, "19999 resolved");
}

/// Each of the references reads the whole notes, and none finds anything.
#[test]
fn a_list_of_references_that_search_in_large_notes() {
    let prepare = || {
        let field = |name, value| {
            format!("<Entry><String><Key>{name}</Key><Value>{value}</Value></String></Entry>")
        };
        let mut entries = field("Notes", "a".repeat(10 << 20));
        let titles_of = (0..2000).map(|number| field("Title", format!("{{REF:T@N:b{number}}}")));
        entries.extend(titles_of);
        titles(&entries)
    };
    let test = "references::a_list_of_references_that_search_in_large_notes";
    assert_says(test, prepare, "1 resolved");
}

/// Every title becomes as long as a text can become, and none of the wrong
/// references in it can be resolved.
#[test]
fn a_list_of_references_to_one_long_text() {
    let prepare = || {
        let entry = |number: u128, name, value| {
            let uuid = STANDARD.encode(number.to_be_bytes());
            format!(
                "<Entry><UUID>{uuid}</UUID><String><Key>{name}</Key><Value>{value}</Value>\
                 </String></Entry>"
            )
        };
        let mut entries = entry(1, "Notes", "{REF:}".repeat(refs::MAX_LENGTH / 6 - 10));
        let title = |number| entry(number, "Title", format!("{{REF:N@I:{:032X}}}", 1));
        entries.extend((2..20_000).map(title));
        titles(&entries)
    };
    let test = "references::a_list_of_references_to_one_long_text";
    assert_says(test, prepare, "1 resolved");
}
