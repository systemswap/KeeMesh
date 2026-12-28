//! References to fields of other entries.

use keemesh_core::{model::Database, refs};

use crate::{
    Work, assert_says, code,
    doc::{read_plain, with_entry},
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
