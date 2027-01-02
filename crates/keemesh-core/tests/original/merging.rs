//! Both programs merge the same two versions of a database (TEST-12, SYNC-23).
//!
//! `rules.rs` names everything in which they differ on purpose. Everything else
//! has to be equal: `compare` changes what this program makes of the two
//! versions with these rules and expects that from the original.
//!
//! `KEEMESH_SEEDS` and `KEEMESH_FIRST_SEED` choose the random pairs, for a
//! longer run than the usual one.

mod again;
mod cases;
mod family;
mod opened;
mod pairs;
mod rounds;
mod rules;
mod values;

use std::ops::Range;

use keemesh_core::{
    merge::{Merged, merge},
    model::Database,
};

use self::{
    opened::sync_with_original,
    pairs::{Pair, add_other_parts, bundle},
    rules::{Rule, Used, expected},
};
use crate::{
    example::file,
    judge::{As, Judge, document, time},
    maker::Maker,
    support::default_key,
    tool::{Original, each},
    xml::Node,
};

/// How many pairs the original gets in one file.
const TOGETHER: usize = 12;

/// The order of the objects in a group and in the lists of the database means
/// nothing here, and neither does that of versions from the same second.
fn in_order(mut tree: Node) -> Node {
    tree.visit_mut(&mut |node| {
        let is_history = node.name == "History";
        node.children.sort_by_cached_key(|child| {
            let times = child.child("Times").filter(|_| is_history);
            let time = times.map(|times| time(times.child_text("LastModificationTime")));
            let uuid = child.child_text("UUID").to_owned();
            (child.name.clone(), time, uuid)
        });
    });
    tree
}

/// Lets both programs merge the source into the target. Returns the rules that
/// were needed, or what the original has made in another way than expected.
fn compare(
    original: &Original,
    target: &Database,
    source: &Database,
    merged: &Merged,
) -> Result<Used, String> {
    let (expected, used) = expected(target, source, merged);
    compare_with(original, target, source, &expected)?;
    Ok(used)
}

/// The same with a result that is known already.
fn compare_with(
    original: &Original,
    target: &Database,
    source: &Database,
    expected: &Database,
) -> Result<(), String> {
    let key = default_key();
    let (made, other) = original.merge(&file(target), &file(source), &key)?;
    let expected = in_order(document(&file(expected), &key));
    let mut judge = Judge::default();
    // The original writes its result into both files.
    for data in [made.data, other] {
        let theirs = in_order(document(&data, &key));
        if let Some(difference) = judge.difference(&expected, (As::File, &theirs), made.span) {
            return Err(difference);
        }
    }
    Ok(())
}

/// The numbers of the pairs, and whether they are the usual ones.
fn seeds(first: u64, count: u64) -> (Range<u64>, bool) {
    let number = |name: &str| Some(std::env::var(name).ok()?.parse::<u64>().expect("a number"));
    let [other_first, other_count] = ["KEEMESH_FIRST_SEED", "KEEMESH_SEEDS"].map(number);
    let is_usual = other_first.is_none() && other_count.is_none();
    let first = other_first.unwrap_or(first);
    (first..first + other_count.unwrap_or(count), is_usual)
}

/// Does the work with all pairs, many in each file, and counts the rules. If
/// something is wrong with some of them, it finds out with which ones.
fn count(seeds: Range<u64>, work: impl Fn(&[Pair]) -> Result<Used, String> + Sync) -> Used {
    let seeds: Vec<u64> = seeds.collect();
    let mut used = Used::new();
    let mut wrong = Vec::new();
    // Each bundle has a thread of its own.
    for seeds in seeds.chunks(100 * TOGETHER) {
        let bundles: Vec<_> = seeds.chunks(TOGETHER).collect();
        let results = each(&bundles, |seeds| {
            let pairs: Vec<Pair> = seeds.iter().copied().map(Pair::new).collect();
            work(&pairs).map_err(|all| {
                let alone = pairs.iter().zip(*seeds);
                let alone = alone.filter_map(|(pair, seed)| {
                    let difference = work(std::slice::from_ref(pair)).err()?;
                    Some(format!("pair {seed}: {difference}"))
                });
                let alone: Vec<String> = alone.collect();
                format!("pairs {seeds:?}: {all}\n{}", alone.join("\n"))
            })
        });
        for result in results {
            match result {
                Ok(own) => add(&mut used, own),
                Err(difference) => wrong.push(difference),
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    used
}

fn add(used: &mut Used, more: Used) {
    for (rule, count) in more {
        *used.entry(rule).or_default() += count;
    }
}

#[test]
fn the_original_merges_random_versions_in_the_same_way() {
    let Some(original) = Original::find() else {
        return;
    };
    let (seeds, is_usual) = seeds(0, 480);
    let used = count(seeds, |pairs| {
        let (one, other) = bundle(pairs);
        let mut used = Used::new();
        for (target, source) in [(&one, &other), (&other, &one)] {
            let merged = merge(target, source).map_err(|error| error.to_string())?;
            add(&mut used, compare(&original, target, source, &merged)?);
        }
        Ok(used)
    });
    println!("{used:#?}");
    if is_usual {
        let needed: Vec<Rule> = used.into_keys().collect();
        assert_eq!(needed, Rule::ALL);
    }
}

/// The files have limits for the histories and content that the original does
/// not know, and an older program has saved one of them.
#[test]
fn the_original_opens_and_shortens_the_versions_in_the_same_way() {
    let Some(original) = Original::find() else {
        return;
    };
    let (seeds, _) = seeds(20_000, 240);
    count(seeds, |pairs| {
        let seed = pairs[0].seed;
        let (mut one, mut other) = bundle(pairs);
        let mut maker = Maker::new(seed, false);
        for database in [&mut one, &mut other] {
            add_other_parts(&mut maker, database);
        }
        let mut used = Used::new();
        for (target, source) in [(&one, &other), (&other, &one)] {
            let (expected, own) = sync_with_original(target, source);
            compare_with(&original, target, source, &expected)?;
            add(&mut used, own);
        }
        Ok(used)
    });
}
