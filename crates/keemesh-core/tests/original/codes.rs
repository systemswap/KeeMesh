//! One-time codes: both programs show the same code for the same fields
//! (KDBX-15).

use std::collections::BTreeMap;

use keemesh_core::{
    model::{Database, Entry, Time},
    totp::{Algorithm, CodeForm, Setup, Storage, store, stored},
};

use crate::{example::file, support::default_key, tool::Original};

const KEYS: [&str; 2] = ["JBSWY3DPEHPK3PXP", "AEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIB74"];

/// Fields that an entry already has. Setting up a code replaces them or
/// changes them as well.
const BEFORE: [&str; 5] = [
    "",
    "TimeOtp-Secret-Hex",
    "TimeOtp-Secret-Base64",
    "otp",
    "TOTP Seed",
];

/// An entry for each mixture of key, algorithm, digits, period and what was
/// there before. Its notes ask the original for the code.
fn database() -> Database {
    let mut database = crate::example::database();
    let entries = &mut database.root.entries;
    entries.clear();
    for key in KEYS {
        for algorithm in [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512] {
            for digits in 1..=8 {
                for period in [30, 60, 86_400] {
                    for before in BEFORE {
                        let setup = Setup::from_key(key).unwrap();
                        let form = CodeForm::Digits(digits);
                        let setup = setup.with_codes(algorithm, form, period).unwrap();
                        let mut entry = Entry::new().unwrap();
                        let version = &mut entry.current;
                        if !before.is_empty() {
                            version.set_field(before, "AAAA".into(), false);
                        }
                        store(version, &setup).unwrap();
                        let number = entries.len();
                        version.set_field("Title", format!("{number}").into(), false);
                        version.set_field("Notes", format!("{number}:{{TIMEOTP}}").into(), false);
                        entries.push(entry);
                    }
                }
            }
        }
    }
    database
}

/// The code that this program shows for the fields of the original.
fn code(entry: &Entry, time: Time) -> Option<String> {
    let stored = stored(&entry.current).unwrap();
    let mut stored = stored.into_iter();
    let original = stored.find(|stored| stored.storage == Storage::Original)?;
    let codes = original.setup.unwrap().codes(time).unwrap();
    Some(codes.current.expose().to_owned())
}

#[test]
fn both_programs_show_the_same_one_time_codes() {
    let Some(original) = Original::find() else {
        return;
    };
    let database = database();
    let asked = original.ask(
        &file(&database),
        &default_key(),
        "GetEntryString",
        &["-Field:Notes", "-refx-All", "-Spr"],
    );
    let (said, span) = asked.unwrap();
    let theirs: BTreeMap<&str, &str> = said
        .lines()
        .filter_map(|line| line.split_once(':'))
        .collect();
    let mut compared = 0;
    for entry in &database.root.entries {
        let number = entry.current.title();
        let Some(first) = code(entry, span.start) else {
            continue;
        };
        // A period can end while the original works.
        let last = code(entry, span.end).unwrap();
        let theirs = theirs[number];
        assert!(
            [&first, &last].contains(&&theirs.to_owned()),
            "{number}: {theirs} instead of {first}"
        );
        compared += 1;
    }
    // The others are stored in a form that the original does not know.
    assert_eq!(compared, 432);
}
