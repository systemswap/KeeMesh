//! The search in texts of a file, and the way through all its groups.

use keemesh_core::{
    model::Database,
    search::{Query, search},
};

use crate::{
    Work, assert_says, code,
    doc::{read, read_plain, with_entry, with_top},
    leave_only,
};

/// Looks for the word `needle`.
pub(crate) fn search_in(database: Database) -> Work {
    Box::new(move || {
        let query = Query::parse("needle").unwrap();
        match search(&database, &query, &[]) {
            Ok(found) => format!("{} found", found.matches().len()),
            Err(error) => code::<()>(Err(error)).into(),
        }
    })
}

/// One sign of three bytes becomes eighteen letters.
#[test]
fn a_text_that_grows_when_it_is_folded() {
    let prepare = || {
        let notes = "\u{FDFA}".repeat(1 << 21) + "needle";
        let notes = format!("<String><Key>Notes</Key><Value>{notes}</Value></String>");
        search_in(read_plain(&with_entry(&notes)))
    };
    let test = "searching::a_text_that_grows_when_it_is_folded";
    assert_says(test, prepare, "1 found");
}

/// Whoever goes through the groups remembers where he is, and not all groups
/// that are still to come.
#[test]
fn a_walk_through_very_many_groups() {
    let prepare = || {
        let database = read(&with_top(&"<Group/>".repeat(100_000))).unwrap().0;
        Box::new(move || {
            let _taken = leave_only(64 << 10);
            database.groups().count().to_string()
        }) as Work
    };
    let test = "searching::a_walk_through_very_many_groups";
    assert_says(test, prepare, "100001");
}
