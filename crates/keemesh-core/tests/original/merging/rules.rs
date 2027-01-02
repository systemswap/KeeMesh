//! What the original makes of two versions of a database.
//!
//! [`expected`] starts with what this program makes of them and changes it
//! rule by rule. Each rule is an intended difference, says when it applies,
//! and counts how often it did. The result has to be what the original really
//! writes. A difference without a rule is an error of this program or something
//! new about the original.

mod flat;
mod places;
mod settings;
mod versions;

use std::collections::BTreeMap;

use keemesh_core::{
    merge::Merged,
    model::{Database, EntryVersion, Time, Times, Uuid},
};

use self::flat::Flat;

/// Everything in which the original merges in another way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rule {
    /// Both sides have changed an entry in the same second. This program takes
    /// the version with the greater checksum on every device and puts the other
    /// one into the history. The original takes the one of the source, and the
    /// other one is gone (SYNC-16a).
    EntryInSameSecond,
    /// The same with a group, which has no history. In this program the one at the
    /// target counts on every device, and here that is the source. The log names
    /// the other one (SYNC-17, SYNC-22).
    GroupInSameSecond,
    /// Both histories have a version of the same second. This program keeps
    /// both, the original only the one of the target (SYNC-16).
    VersionInSameSecond,
    /// Both sides have the same earlier version, one of them with a newer place
    /// or with more uses. This program takes the newer form, the original the
    /// one of the target (SYNC-16). Of two equally new versions, one of which has
    /// a standard field without text that the other lacks, the original takes the
    /// one of the source.
    FormOfVersion,
    /// The older one of two versions has the same content as the newer one, or is
    /// even the same version, in the history of a device whose clock is behind.
    /// This program does not put it into the history, the original does (SYNC-16).
    VersionWithSameContent,
    /// This program takes the last use and the greater number of uses. The
    /// original takes both from the version that is the current one (SYNC-16).
    Uses,
    /// This program shows a group that is new to a device as the other one does.
    /// The original shows it expanded (SYNC-20).
    View,
    /// Both sides have moved an object in the same second. This program takes the
    /// place from the source, in the original each side keeps its own (SYNC-17a).
    MoveInSameSecond,
    /// Two moves would put groups into each other. This program discards the
    /// older one on every device. In the original each side keeps its tree. It
    /// makes the moves one after the other, so it also leaves out one into a
    /// group that comes out of the moved one only later (SYNC-17b).
    Circle,
    /// An object was moved after its deletion. This program keeps it, for the
    /// original only a change counts (SYNC-18).
    MovedAfterDeletion,
    /// An object is in a group that was changed or moved after both were
    /// deleted. This program keeps it, the original deletes it (SYNC-18).
    RescuedByGroup,
    /// What this program keeps although it was deleted counts as changed one
    /// second after the deletion. The original leaves the time as it was
    /// (SYNC-18).
    TimeAfterDeletion,
    /// An icon was deleted, but a version that was changed after that uses it.
    /// This program keeps the icon, the original deletes it and removes the
    /// references (SYNC-19a).
    IconInUse,
    /// An icon was deleted that was changed in the same second or has no time.
    /// This program keeps it, because it can be newer. The original deletes it
    /// (SYNC-19).
    IconInDoubt,
    /// The device that has deleted an icon has replaced the references to it.
    /// This program takes the new ones on every device, the original only if
    /// that device is the source (SYNC-19a).
    IconReplaced,
    /// Both sides have changed an icon in the same second. This program takes the
    /// one of the source, in the original the target keeps its icon (SYNC-19).
    IconInSameSecond,
    /// An older program has dropped the name or the time of an icon. This program
    /// puts the two forms together, the original takes one as it is (SYNC-19).
    FormOfIcon,
    /// The same with a setting (SYNC-20).
    SettingInSameSecond,
    /// The same with an item of the custom data (SYNC-20).
    DataInSameSecond,
    /// An item of the custom data has no time on either side. Both programs go by
    /// the time of the settings. If that is the same too, this program takes the
    /// item of the source and the original that of the target (SYNC-20).
    DataWithoutTime,
    /// The recycle bin that one side has chosen was deleted on the other one. Both
    /// programs take the group of the other side instead, or none. This program
    /// then takes all that belongs to it from there, in the original the time and
    /// the switch stay those of the newer side (SYNC-20).
    ChosenGroupMissing,
    /// The original does not merge most of the settings that have no time of
    /// their own: each side keeps its own ones (SYNC-20).
    SettingsNotMerged,
}

impl Rule {
    pub(super) const ALL: [Self; 22] = [
        Self::EntryInSameSecond,
        Self::GroupInSameSecond,
        Self::VersionInSameSecond,
        Self::FormOfVersion,
        Self::VersionWithSameContent,
        Self::Uses,
        Self::View,
        Self::MoveInSameSecond,
        Self::Circle,
        Self::MovedAfterDeletion,
        Self::RescuedByGroup,
        Self::TimeAfterDeletion,
        Self::IconInUse,
        Self::IconInDoubt,
        Self::IconReplaced,
        Self::IconInSameSecond,
        Self::FormOfIcon,
        Self::SettingInSameSecond,
        Self::DataInSameSecond,
        Self::DataWithoutTime,
        Self::ChosenGroupMissing,
        Self::SettingsNotMerged,
    ];
}

/// How often each rule was needed.
pub(super) type Used = BTreeMap<Rule, usize>;

fn modified(times: Option<&Times>) -> Time {
    times.unwrap().last_modified.get().unwrap()
}

fn moved(times: Option<&Times>) -> Time {
    times.unwrap().location_changed.get().unwrap()
}

fn changed(version: &EntryVersion) -> Time {
    modified(version.times.as_ref())
}

/// Expects another value and notes the rule, if it is another one.
fn set<T: PartialEq>(used: &mut Used, place: &mut T, value: T, rule: Rule) {
    if *place != value {
        *place = value;
        *used.entry(rule).or_default() += 1;
    }
}

/// The original takes the uses from the version that is the current one.
fn set_uses(used: &mut Used, own: &mut Option<Times>, newer: &Option<Times>) {
    let (own, newer) = (own.as_mut().unwrap(), newer.clone().unwrap());
    set(
        used,
        &mut own.last_accessed,
        newer.last_accessed,
        Rule::Uses,
    );
    set(used, &mut own.usage_count, newer.usage_count, Rule::Uses);
}

struct Rules {
    target: Flat,
    source: Flat,
    expected: Flat,
    used: Used,
}

/// What the original makes of `target` when it merges `source` into it.
/// `merged` is what this program makes of them.
pub(super) fn expected(target: &Database, source: &Database, merged: &Merged) -> (Database, Used) {
    let mut rules = Rules {
        target: Flat::new(target),
        source: Flat::new(source),
        expected: Flat::new(&merged.database),
        used: Used::new(),
    };
    rules.group_moves();
    rules.entry_moves();
    rules.groups();
    rules.entries();
    rules.deletions();
    rules.icons();
    rules.settings();
    (rules.expected.into_database(), rules.used)
}

impl Rules {
    fn note(&mut self, rule: Rule) {
        *self.used.entry(rule).or_default() += 1;
    }

    /// The icons that one side has and the other one has deleted.
    fn is_disputed(&self, icon: Option<Uuid>) -> bool {
        let is_in = |own: &Flat, other: &Flat, icon| {
            !own.icons.contains_key(&icon)
                && own.records.contains_key(&icon)
                && other.icons.contains_key(&icon)
        };
        icon.is_some_and(|icon| {
            is_in(&self.target, &self.source, icon) || is_in(&self.source, &self.target, icon)
        })
    }
}
