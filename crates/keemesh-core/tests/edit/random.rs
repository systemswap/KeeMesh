//! Random sequences of all changes on random databases. After every change the
//! rules that hold for all of them are checked. The numbers are the same in
//! every run.

use std::collections::BTreeSet;

use keemesh_core::{Error, edit::is_same_content, kdbx::Limits, model::Database, xml};

use crate::{
    cli::Cli,
    example::{as_saved, at, reopened},
    maker::Maker,
    objects::DEEPEST,
    rules::check,
    schema::assert_valid,
    support::default_key,
};

/// The same after saving and opening. No entry looks like it was changed.
fn check_file(database: &Database) -> Database {
    let again = reopened(database);
    assert!(
        again == as_saved(database),
        "another database after opening"
    );
    for (entry, saved) in database.entries().zip(again.entries()) {
        let mut versions = entry.versions().zip(saved.versions());
        assert!(versions.all(|(version, saved)| is_same_content(version, saved).unwrap()));
    }
    again
}

/// How the clock goes: forward, not at all, or as it likes.
fn tick(maker: &mut Maker, clock: u64, now: i64) -> i64 {
    let seconds = |maker: &mut Maker, end| i64::try_from(maker.below(end)).unwrap();
    match clock {
        0 => now + seconds(maker, 100),
        1 => now,
        _ => seconds(maker, 20_000) - 15_000,
    }
}

#[test]
fn random_changes_keep_the_rules() {
    try_databases(0..100);
}

#[test]
#[ignore = "takes minutes"]
fn many_random_changes_keep_the_rules() {
    try_databases(100..1500);
}

fn try_databases(seeds: core::ops::Range<u64>) {
    let mut seen = BTreeSet::new();
    let mut documents = Vec::new();
    let mut last = Vec::new();
    for seed in seeds {
        let is_unusual = seed % 2 == 1;
        let mut maker = Maker::new(seed, is_unusual);
        let chain = if seed % 12 == 0 { DEEPEST - 1 } else { 0 };
        let mut database = maker.database(chain);
        check_file(&database);
        let mut now = 0;
        for number in 0..40 {
            now = tick(&mut maker, seed % 3, now);
            let before = database.clone();
            let step = maker.step(&mut database, at(now));
            let outcome = match &step.result {
                Ok(true) => "changed",
                Ok(false) => "the same",
                Err(Error::LimitExceeded { .. }) => "too deep",
                Err(Error::Edit(_)) => "refused",
                Err(error) => panic!("{error}"),
            };
            seen.insert(format!("{}: {outcome}", step.name));
            // Names the step if one of the rules does not hold.
            let _guard = Note(seed, number, step.name);
            check(&before, &database, &step, at(now));
            let saved = check_file(&database);
            // A second save changes nothing any more.
            assert!(number % 8 != 0 || reopened(&saved) == saved);
        }
        if !is_unusual {
            let document = xml::write(&database, &Limits::DESKTOP).unwrap();
            documents.push((seed.to_string(), document.xml.expose().to_vec()));
            last.push(database);
        }
    }
    assert_seen(&seen);
    assert_valid(&documents);
    assert_others_open(&last);
}

/// Says in which step a test has failed.
struct Note(u64, u32, &'static str);

impl Drop for Note {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("database {}, step {}: {}", self.0, self.1, self.2);
        }
    }
}

/// The random numbers have really tried everything.
fn assert_seen(seen: &BTreeSet<String>) {
    let missing = |outcome: &str, names: &[&str]| {
        let names = names.iter().map(|name| format!("{name}: {outcome}"));
        names
            .filter(|name| !seen.contains(name))
            .collect::<Vec<_>>()
    };
    let refused = [
        "add entry",
        "add group",
        "change entry",
        "change group",
        "delete",
        "delete icons",
        "delete permanently",
        "move",
        "recycle bin",
        "remove versions",
        "rename icon",
        "replace image",
        "restore version",
    ];
    let same = [
        "change entry",
        "change group",
        "colour",
        "delete",
        "empty recycle bin",
        "history limits",
        "move",
        "name",
        "protection",
        "recycle bin",
        "recycle bin enabled",
        "remove unused icons",
        "remove versions",
        "rename icon",
    ];
    let changed = [&refused[..], &same[..], &["add icon", "user name"]];
    let nothing: Vec<String> = Vec::new();
    assert_eq!(missing("changed", &changed.concat()), nothing);
    assert_eq!(missing("the same", &same), nothing);
    assert_eq!(missing("refused", &refused), nothing);
    assert_eq!(missing("too deep", &["add group", "move"]), nothing);
}

/// `keepassxc-cli` opens some of the databases.
fn assert_others_open(databases: &[Database]) {
    let Some(cli) = Cli::find() else { return };
    for database in databases.iter().step_by(6) {
        let data = crate::example::file(database);
        let export = cli.export_data(&data, &default_key());
        let export = export.unwrap_or_else(|error| panic!("{error}"));
        let export = String::from_utf8(export).unwrap();
        let count = |name: &str| export.matches(&format!("<{name}>")).count();
        let versions = database
            .entries()
            .map(|entry| entry.earlier_versions().len());
        let entries = database.entries().count() + versions.sum::<usize>();
        assert_eq!(count("Group"), database.groups().count());
        assert_eq!(count("Entry"), entries);
    }
}
