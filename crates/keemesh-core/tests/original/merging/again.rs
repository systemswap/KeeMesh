//! The original gets the result of this program and merges it with one of the
//! two versions that it was made of (TEST-12, property 6). That happens in
//! every family in which only some of the devices have this program.

use keemesh_core::merge::merge;

use super::{
    add, compare, count,
    pairs::bundle,
    rules::{Rule, Used},
    seeds,
};
use crate::tool::Original;

/// The rules that this needs. None of those for deletions is among them: our
/// result gives everything that stays a later time than the deletion, so the
/// original keeps it as well, an icon too (SYNC-18, SYNC-19a). What it gives up
/// is only what it gives up in every merge: one of two versions of the same
/// second, and references to an icon that was deleted.
///
/// A longer run also finds [`Rule::GroupInSameSecond`] and [`Rule::RescuedByGroup`]:
/// a deleted group stays with us only because of what was moved into it. If the
/// other move of the same second counts for the original, the group is empty there
/// and goes.
const NEEDED: [Rule; 15] = [
    Rule::EntryInSameSecond,
    Rule::VersionInSameSecond,
    Rule::FormOfVersion,
    Rule::VersionWithSameContent,
    Rule::Uses,
    Rule::View,
    Rule::MoveInSameSecond,
    Rule::Circle,
    Rule::IconReplaced,
    Rule::IconInSameSecond,
    Rule::SettingInSameSecond,
    Rule::DataInSameSecond,
    Rule::DataWithoutTime,
    Rule::ChosenGroupMissing,
    Rule::SettingsNotMerged,
];

#[test]
fn the_original_keeps_our_result_when_it_meets_an_older_version() {
    let Some(original) = Original::find() else {
        return;
    };
    let (seeds, is_usual) = seeds(5000, 192);
    let used = count(seeds, |pairs| {
        let (one, other) = bundle(pairs);
        let ours = merge(&one, &other).map_err(|error| error.to_string())?;
        let ours = ours.database;
        let mut used = Used::new();
        for (target, source) in [
            (&ours, &one),
            (&one, &ours),
            (&ours, &other),
            (&other, &ours),
        ] {
            let merged = merge(target, source).map_err(|error| error.to_string())?;
            add(&mut used, compare(&original, target, source, &merged)?);
        }
        Ok(used)
    });
    println!("{used:#?}");
    if is_usual {
        let needed: Vec<Rule> = used.into_keys().collect();
        assert_eq!(needed, NEEDED);
    }
}
