//! Both programs keep the same earlier versions of an entry (KDBX-11). The
//! original shortens every history when it opens a file.
//!
//! There are two differences:
//!
//! * The original removes the last version as well if it alone is larger than
//!   the limit; this program keeps it, unless one of the limits is zero.
//! * To the original an earlier version with a later time than the entry is a
//!   new one. To this program it comes from a clock that ran ahead.

use keemesh_core::{
    edit::{estimated_size, new_database, set_history_limits},
    model::{Database, Value},
};

use crate::{
    example::{at, file},
    judge::{As, Judge, document, exported},
    models::Maker,
    support::default_key,
    tool::{Original, each},
};

const DATABASES: u64 = 80;

/// A database whose histories have up to 14 versions, and limits for it. The
/// limit for the size is often exactly what some of the versions need, or one
/// byte less.
fn database(seed: u64) -> (Database, Option<u64>, Option<u64>) {
    let mut maker = Maker::new(seed, false);
    let mut database = new_database("Histories", "Top", at(0)).unwrap();
    for _ in 0..4 {
        let count = maker.below(15);
        database.root.entries.push(maker.entry_with_history(count));
    }
    let items = match maker.below(4) {
        0 => Some(maker.below(10)),
        1 => Some(0),
        _ => None,
    };
    let chosen = maker.below(4);
    let versions = database.root.entries[chosen].earlier_versions();
    let first = maker.below(versions.len() + 1);
    let size: u64 = versions[first..].iter().map(estimated_size).sum();
    let size = match maker.below(5) {
        0 => None,
        1 => Some(0),
        2 | 3 => Some(size),
        _ => size.checked_sub(1),
    };
    (database, items.map(|items| items.try_into().unwrap()), size)
}

#[test]
fn both_programs_shorten_a_history_in_the_same_way() {
    let Some(original) = Original::find() else {
        return;
    };
    let seeds: Vec<u64> = (4000..4000 + DATABASES).collect();
    let key = default_key();
    let removed = each(&seeds, |seed| {
        let (mut database, items, size) = database(*seed);
        let meta = &mut database.meta;
        meta.history_max_items = Value::Known(-1);
        meta.history_max_size = Value::Known(-1);

        // The limits stand in the file, but nobody has applied them.
        let mut long = database.clone();
        let number = |limit: Option<u64>| limit.map_or(-1, |limit| limit.try_into().unwrap());
        long.meta.history_max_items = Value::Known(number(items).try_into().unwrap());
        long.meta.history_max_size = Value::Known(number(size));
        long.meta.settings_changed = at(1).into();

        let removed = set_history_limits(&mut database, items, size, at(1));
        database.meta.settings_changed = at(1).into();
        let kept = remove_last_versions(&mut database, items, size);

        let export = original.export(&file(&long), &key).unwrap();
        Judge::default().compare(
            &format!("database {seed}, limits {items:?} {size:?}"),
            &document(&file(&database), &key),
            (As::Export, &exported(&export.data)),
            export.span,
        );
        (removed, kept)
    });
    // Most limits have an effect, and some leave everything as it is.
    let changed = removed.iter().filter(|(removed, _)| *removed > 0).count();
    assert_eq!(changed, 66);
    let kept: usize = removed.iter().map(|(_, kept)| kept).sum();
    assert_eq!(kept, 12);
}

/// A device whose clock ran ahead has written two versions, and another one has
/// added a third. The original keeps one from the future and loses what the
/// entry was before its last change; this program keeps that.
#[test]
fn only_the_original_trusts_a_clock_that_ran_ahead() {
    let Some(original) = Original::find() else {
        return;
    };
    let key = default_key();
    let mut database = new_database("Histories", "Top", at(0)).unwrap();
    let mut maker = Maker::new(1, false);
    let mut entry = maker.entry_with_history(3);
    let versions = &mut entry.history.as_mut().unwrap().versions;
    for (version, (title, seconds)) in
        versions
            .iter_mut()
            .zip([("a", 9000), ("b", 9001), ("c", -60)])
    {
        version.set_field("Title", title.into(), false);
        version.times.as_mut().unwrap().last_modified = at(seconds).into();
    }
    entry.current.times.as_mut().unwrap().last_modified = at(0).into();
    database.root.entries.push(entry);
    let titles = |database: &Database| -> Vec<String> {
        let versions = database.root.entries[0].earlier_versions().iter();
        versions.map(|version| version.title().to_owned()).collect()
    };

    database.meta.history_max_items = 1.into();
    database.meta.history_max_size = (-1).into();
    let export = original.export(&file(&database), &key).unwrap();
    let theirs = exported(&export.data);
    let mut histories = Vec::new();
    theirs.all("History", &mut histories);
    let versions = histories.iter().flat_map(|history| &history.children);
    let kept: Vec<_> = versions.map(|version| version.field("Title")).collect();
    assert_eq!(kept, ["b"]);

    // Limits that are the same already change nothing.
    database.meta.history_max_items = (-1).into();
    assert_eq!(set_history_limits(&mut database, Some(1), None, at(1)), 2);
    assert_eq!(titles(&database), ["c"]);
}

/// Removes the versions that only this program keeps. Returns how many.
fn remove_last_versions(database: &mut Database, items: Option<u64>, size: Option<u64>) -> usize {
    let Some(limit) = size.filter(|_| items != Some(0)) else {
        return 0;
    };
    let mut removed = 0;
    for entry in &mut database.root.entries {
        let Some(history) = &mut entry.history else {
            continue;
        };
        if let [only] = &history.versions[..]
            && estimated_size(only) > limit
        {
            assert_ne!(limit, 0, "no history is wanted");
            history.versions.clear();
            removed += 1;
        }
    }
    removed
}
