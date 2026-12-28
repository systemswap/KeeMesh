//! One-time codes as another program shows them (KDBX-15). It also knows the
//! form of Steam, which the original does not have.

use std::collections::BTreeSet;

use keemesh_core::{
    edit::{add_entry, new_database, new_entry},
    file,
    kdbx::Limits,
    model::Time,
    secret::SecretBytes,
    totp::{Algorithm, CodeForm, Setup, store},
};

use crate::{
    cli::Cli,
    doc::CHEAP,
    example::at,
    support::{default_key, scratch_file},
};

/// Enough codes of Steam to see all of their 26 characters.
const OF_STEAM: u8 = 40;

#[test]
fn another_program_shows_the_same_one_time_codes() {
    let Some(cli) = Cli::find() else { return };
    let steam = (0..OF_STEAM).map(|_| (Algorithm::Sha1, CodeForm::Steam, 30));
    let others = [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512];
    let others = others.into_iter().flat_map(|algorithm| {
        [
            (algorithm, CodeForm::Digits(6), 30),
            (algorithm, CodeForm::Digits(8), 60),
        ]
    });
    let mut database = new_database("Codes", "", at(0)).unwrap();
    let root = database.root.uuid;
    let mut setups = Vec::new();
    for (number, (algorithm, form, period)) in (0u8..).zip(steam.chain(others)) {
        let secret = SecretBytes::from(vec![number + 1; 20]);
        let setup = Setup::new(secret, algorithm, form, period).unwrap();
        let mut version = new_entry(&database).unwrap();
        let title = format!("Entry {number}");
        version.set_field("Title", title.as_str().into(), false);
        store(&mut version, &setup).unwrap();
        add_entry(&mut database, root, version, at(1)).unwrap();
        setups.push((title, setup));
    }
    let (settings, key) = &*CHEAP;
    let data = file::save(&database, settings, key, &Limits::DESKTOP).unwrap();
    let path = scratch_file("codes.kdbx");
    std::fs::write(&path, &data).unwrap();

    let mut seen = BTreeSet::new();
    for (title, setup) in &setups {
        let code_at = |time| setup.codes(time).unwrap().current.expose().to_owned();
        // The next code can begin while the other program looks at its clock.
        let before = code_at(Time::now());
        let theirs = cli.call(&["show", "-q", "-t"], &path, &[title], &default_key());
        let theirs = String::from_utf8(theirs.unwrap())
            .unwrap()
            .trim()
            .to_owned();
        let after = code_at(Time::now());
        assert!(
            [&before, &after].contains(&&theirs),
            "{title}: {theirs} and not {before} or {after}"
        );
        if setup.form() == CodeForm::Steam {
            seen.extend(theirs.chars());
        }
    }
    // By chance one or two can be missing, but not a part of them.
    assert!(seen.len() >= 20, "{seen:?}");
}
