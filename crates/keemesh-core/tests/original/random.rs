//! Random databases, and random databases after random changes: the original
//! reads the same in them, and gives them back complete (TEST-03).

use std::collections::BTreeSet;

use keemesh_core::{
    edit::note_master_key_change,
    model::{Database, Value},
};

use crate::{
    example::{at, file},
    judge::{As, Judge, Rule, compare_versions, document, exported, time},
    support::default_key,
    tool::{Original, each},
};

/// The deepest tree has so many levels below the topmost group. The program
/// allows no more.
const DEEPEST: usize = 127;

/// How many changes are made in a database.
const STEPS: usize = 40;

/// A database that was made directly as a model.
pub(crate) fn from_model(seed: u64) -> (String, Database) {
    let database = crate::models::Maker::new(seed, false).database();
    (format!("model {seed}"), database)
}

/// A database that was read from a document, and then changed at random.
/// Every second one has unknown content and values that are missing.
pub(crate) fn after_changes(seed: u64) -> (String, Database) {
    let mut maker = crate::maker::Maker::new(seed, seed % 2 == 1).readable();
    let mut database = maker.database(if seed % 8 == 0 { DEEPEST - 1 } else { 0 });
    for step in 0..STEPS {
        let now = at(i64::try_from(step).unwrap() * 1000);
        // Changes that are refused are part of it.
        let _ = maker.step(&mut database, now).result;
    }
    (format!("changed {seed}"), database)
}

/// The original shortens every history when it opens a file. That is a test
/// of its own.
pub(crate) fn without_limits(mut database: Database) -> Database {
    database.meta.history_max_items = Value::Known(-1);
    database.meta.history_max_size = Value::Known(-1);
    database
}

/// The rules that random content needs. Everything else is as we have it.
const RULES: [Rule; 12] = [
    Rule::Generator,
    Rule::Default,
    Rule::LeftOut,
    Rule::Protection,
    Rule::Icon,
    Rule::TopExpanded,
    Rule::Order,
    Rule::Tags,
    Rule::Unknown,
    Rule::CarriageReturn,
    Rule::Characters,
    Rule::AttachmentMark,
];

/// Compares all of them and returns the rules that were needed.
fn compare(original: &Original, databases: &[(String, Database)]) -> BTreeSet<Rule> {
    let key = default_key();
    let password = format!("-newpw:{}", key.password.as_deref().unwrap());
    let judged = each(databases, |(name, database)| {
        let mut database = without_limits(database.clone());
        let ours = file(&database);
        let tree = document(&ours, &key);
        let mut judge = Judge::default();

        // What it reads.
        let export = original.export(&ours, &key);
        let export = export.unwrap_or_else(|error| panic!("{name}: {error}"));
        let theirs = exported(&export.data);
        judge.compare(name, &tree, (As::Export, &theirs), export.span);

        // What it gives back: it saves the whole database for the "new" key,
        // and notes that in the same way as this program.
        let back = original.change(&ours, &key, "ChangeMasterKey", &[&password]);
        let back = back.unwrap_or_else(|error| panic!("{name}: {error}"));
        let theirs = document(&back.data, &key);
        let changed = theirs.child("Meta").unwrap().child_text("MasterKeyChanged");
        let changed = time(changed).filter(|time| back.span.contains(*time));
        let changed = changed.expect("the time of the call");
        note_master_key_change(&mut database, changed);
        // This program never sets a time back, the original does.
        database.meta.master_key_changed = changed.into();
        let ours = file(&database);
        let tree = document(&ours, &key);
        judge.compare(name, &tree, (As::File, &theirs), back.span);
        compare_versions(name, &tree, &ours, &back.data);
        judge.used
    });
    judged.into_iter().flatten().collect()
}

#[test]
fn random_databases_are_read_and_given_back_by_the_original() {
    let Some(original) = Original::find() else {
        return;
    };
    let models = (1000..1016).map(from_model);
    let changed = (2000..2032).map(after_changes);
    let used = compare(&original, &models.chain(changed).collect::<Vec<_>>());
    assert_eq!(used, BTreeSet::from(RULES));
}

#[test]
#[ignore = "takes minutes"]
fn many_random_databases_are_read_and_given_back_by_the_original() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut used = BTreeSet::new();
    for start in (0..1000).step_by(50) {
        let models = (3000 + start..3025 + start).map(from_model);
        let changed = (5000 + start..5025 + start).map(after_changes);
        used.extend(compare(
            &original,
            &models.chain(changed).collect::<Vec<_>>(),
        ));
    }
    // Few of the databases have nothing that needs KDBX 4.1.
    let mut all = BTreeSet::from(RULES);
    all.insert(Rule::OnlyIn41);
    assert_eq!(used, all);
}
