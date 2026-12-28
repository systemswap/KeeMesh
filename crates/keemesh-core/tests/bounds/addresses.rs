//! The search for the entries of a site.

use keemesh_core::search::by_address;

use crate::{
    Work, assert_says,
    doc::{read, with_top},
};

/// The name of a computer has at most 63 letters in a part. The work to encode
/// a longer one grows with the square of its length.
#[test]
fn many_addresses_with_a_long_name() {
    let prepare = || {
        let letters = (0..330).filter_map(|number| char::from_u32(0x4E00 + number * 61));
        let name: String = letters.collect();
        let address = format!("<Key>URL</Key><Value>https://{name}.example</Value>");
        let entry = format!("<Entry><String>{address}</String></Entry>");
        let (database, _) = read(&with_top(&entry.repeat(20_000))).unwrap();
        let work = move || {
            let found = by_address(&database, "https://example.org").unwrap();
            format!("{} found", found.matches().len())
        };
        Box::new(work) as Work
    };
    let test = "addresses::many_addresses_with_a_long_name";
    assert_says(test, prepare, "0 found");
}
