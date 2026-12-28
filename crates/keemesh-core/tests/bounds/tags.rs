//! Tags. A list of them needs a dozen times the memory of the text.

use keemesh_core::edit::{estimated_size, is_same_content};

use crate::{
    Work, assert_says,
    doc::{read_plain, with_entry},
    searching::search_in,
};

/// An entry with four million tags. All but one are the same.
fn database() -> keemesh_core::model::Database {
    let tags = "a;".repeat(4 << 20) + "needle";
    read_plain(&with_entry(&format!("<Tags>{tags}</Tags>")))
}

#[test]
fn millions_of_tags_in_a_search() {
    let test = "tags::millions_of_tags_in_a_search";
    assert_says(test, || search_in(database()), "1 found");
}

/// The estimate has no memory for the list. It must not end the program then,
/// and it must not be too large: a history would lose versions that fit.
#[test]
fn millions_of_tags_in_a_history() {
    let prepare = || {
        let database = database();
        let work = move || {
            let version = &database.root.entries[0].current;
            let is_same = is_same_content(version, version).unwrap();
            format!("{is_same} {}", estimated_size(version) < 1000)
        };
        Box::new(work) as Work
    };
    let test = "tags::millions_of_tags_in_a_history";
    assert_says(test, prepare, "true true");
}
