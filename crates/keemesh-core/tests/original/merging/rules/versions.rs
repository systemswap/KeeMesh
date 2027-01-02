//! The properties of the groups and the versions of the entries.

use keemesh_core::{
    merge::checksum,
    model::{Entry, EntryVersion, Field, Group, Time, Uuid, Value},
};

use super::{Rule, Rules, changed, modified, set, set_uses};

/// The newer one of two versions as the original sees it: the one of the source
/// also if the times are the same.
fn newer<T>(target: T, source: T, time: impl Fn(&T) -> Time) -> T {
    if time(&source) >= time(&target) {
        source
    } else {
        target
    }
}

/// The groups.
impl Rules {
    pub(super) fn groups(&mut self) {
        for uuid in self.expected.groups.keys().copied().collect::<Vec<_>>() {
            let (target, source) = (self.target.groups.get(&uuid), self.source.groups.get(&uuid));
            let (Some(target), Some(source)) = (target, source) else {
                if target.is_none() {
                    let own = &mut self.expected.groups.get_mut(&uuid).unwrap().object;
                    set(&mut self.used, &mut own.expanded, Value::Absent, Rule::View);
                }
                continue;
            };
            let (target, source) = (target.object.clone(), source.object.clone());
            let time = |group: &Group| modified(group.times.as_ref());
            let is_disputed = [&target, &source].map(|own| self.is_disputed(own.custom_icon()));
            let content = |group: &Group| Group {
                custom_icon: match is_disputed.contains(&true) {
                    true => Value::Absent,
                    false => group.custom_icon.clone(),
                },
                times: None,
                expanded: Value::Absent,
                last_top_visible_entry: Value::Absent,
                previous_parent: Value::Absent,
                ..group.clone()
            };
            let used = &mut self.used;
            let own = &mut self.expected.groups.get_mut(&uuid).unwrap().object;
            if time(&target) == time(&source) && content(&target) != content(&source) {
                // What is not content has rules of its own.
                let mut times = source.times.clone().unwrap();
                let known = own.times.clone().unwrap();
                times.location_changed = known.location_changed;
                times.last_accessed = known.last_accessed;
                times.usage_count = known.usage_count;
                let group = Group {
                    times: Some(times),
                    expanded: own.expanded.clone(),
                    last_top_visible_entry: own.last_top_visible_entry.clone(),
                    previous_parent: own.previous_parent.clone(),
                    ..source.clone()
                };
                set(used, own, group, Rule::GroupInSameSecond);
            }
            let newer = newer(target, source, time);
            set(
                used,
                &mut own.custom_icon,
                newer.custom_icon,
                Rule::IconReplaced,
            );
            set_uses(used, &mut own.times, &newer.times);
        }
    }
}

/// The entries.
impl Rules {
    pub(super) fn entries(&mut self) {
        for uuid in self.expected.entries.keys().copied().collect::<Vec<_>>() {
            let target = self.target.entries.get(&uuid);
            let source = self.source.entries.get(&uuid);
            let (Some(target), Some(source)) = (target, source) else {
                continue;
            };
            let (target, source) = (target.object.clone(), source.object.clone());
            self.history(uuid, &target, &source);
            self.current(uuid, target.current, source.current);
        }
    }

    /// Whether two versions differ in nothing or only in the reference to an icon
    /// that one side has deleted.
    fn has_same_content(&self, one: &EntryVersion, other: &EntryVersion) -> bool {
        let is_disputed = [one, other].map(|own| self.is_disputed(own.custom_icon()));
        let content = |version: &EntryVersion| {
            let without_icon = EntryVersion {
                custom_icon: Value::Absent,
                ..version.clone()
            };
            match is_disputed.contains(&true) {
                true => checksum(&without_icon).unwrap(),
                false => checksum(version).unwrap(),
            }
        };
        content(one) == content(other)
    }

    /// The same, also if one of them is a form without the mark that the quality is
    /// not checked. An older program has dropped it then, and this program puts it back.
    fn is_same_version(&self, one: &EntryVersion, other: &EntryVersion) -> bool {
        let [mut one, mut other] = [one, other].map(EntryVersion::clone);
        if one.is_quality_checked() != other.is_quality_checked() {
            one.quality_check = Value::Absent;
            other.quality_check = Value::Absent;
        }
        self.has_same_content(&one, &other)
    }

    fn current(&mut self, uuid: Uuid, target: EntryVersion, source: EntryVersion) {
        let is_same = self.has_same_content(&target, &source);
        let used = &mut self.used;
        let own = &mut self.expected.entries.get_mut(&uuid).unwrap().object.current;
        if changed(&target) == changed(&source) && !is_same {
            // What is not content has rules of its own.
            let mut times = source.times.clone().unwrap();
            let known = own.times.clone().unwrap();
            times.location_changed = known.location_changed;
            times.last_accessed = known.last_accessed;
            times.usage_count = known.usage_count;
            *own = EntryVersion {
                times: Some(times),
                previous_parent: own.previous_parent.clone(),
                ..source.clone()
            };
            // The other one is not in the history of the original.
            *used.entry(Rule::EntryInSameSecond).or_default() += 1;
        } else if changed(&target) == changed(&source) {
            // A standard field without text is as good as none, but the original
            // takes the form of the source.
            let has_field = |field: &Field| own.field(field.name.expose()).is_some();
            let is_other_form =
                own.fields.len() != source.fields.len() || !source.fields.iter().all(has_field);
            if is_other_form {
                set(
                    used,
                    &mut own.fields,
                    source.fields.clone(),
                    Rule::FormOfVersion,
                );
            }
        }
        let newer = newer(target, source, changed);
        set(
            used,
            &mut own.custom_icon,
            newer.custom_icon,
            Rule::IconReplaced,
        );
        set_uses(used, &mut own.times, &newer.times);
    }

    /// The original has only one version of a second in a history that it has
    /// changed.
    fn history(&mut self, uuid: Uuid, target: &Entry, source: &Entry) {
        let is_target_older = changed(&target.current) < changed(&source.current);
        let is_source_older = changed(&source.current) < changed(&target.current);
        // It adds the older current version, unless the other side has it.
        let is_known = source.earlier_versions().iter().any(|version| {
            let is_same_time = changed(version) == changed(&target.current);
            is_same_time && checksum(version) == checksum(&target.current)
        });
        // Of two versions from the same second it takes the last one of the
        // target or, if that has none, the first one of the source.
        let known = (is_target_older && !is_known).then_some(&target.current);
        let known = known
            .into_iter()
            .chain(target.earlier_versions().iter().rev());
        let known = known.chain(source.earlier_versions());
        let known = known.chain(is_source_older.then_some(&source.current));
        let mut known: Vec<EntryVersion> = known.cloned().collect();
        known.sort_by_key(changed);
        known.dedup_by_key(|version| changed(version));
        // If no side has another time than the other one, it adds nothing.
        let times = |entry: &Entry| {
            let versions = entry.earlier_versions().iter().chain([&entry.current]);
            versions.map(changed).collect::<Vec<_>>()
        };
        if times(target) == times(source) {
            known = target.earlier_versions().to_vec();
        }
        let own = &self.expected.entries[&uuid].object;
        let versions = own.earlier_versions().to_vec();
        let is_same_second = changed(&target.current) == changed(&source.current);
        let mut kept = Vec::new();
        for version in versions {
            let mut same = known.iter().filter(|own| changed(own) == changed(&version));
            let same = same
                .clone()
                .find(|own| self.is_same_version(own, &version))
                .or_else(|| same.next());
            let Some(same) = same else {
                // Both versions of the same second are in the history of this
                // program, or the other one is.
                assert!(is_same_second && changed(&version) == changed(&target.current));
                continue;
            };
            if kept.contains(same) || !self.is_same_version(same, &version) {
                self.note(Rule::VersionInSameSecond);
            } else if same.custom_icon != version.custom_icon {
                self.note(Rule::IconReplaced);
            } else if *same != version {
                self.note(Rule::FormOfVersion);
            }
            if !kept.contains(same) {
                kept.push(same.clone());
            }
        }
        let missing = known.iter().filter(|version| !kept.contains(version));
        for version in missing.cloned().collect::<Vec<_>>() {
            let [older, newer] = match is_target_older {
                true => [&target.current, &source.current],
                false => [&source.current, &target.current],
            };
            let is_older = version == *older && self.is_same_version(older, newer);
            // Its clock is behind, so its newest version is in its history.
            let is_current =
                changed(&version) == changed(newer) && self.is_same_version(&version, newer);
            // It can have the same version more than once. This program keeps one.
            let is_copy = kept.iter().any(|own: &EntryVersion| {
                changed(own) == changed(&version) && self.is_same_version(own, &version)
            });
            let is_known = is_older || is_current || is_copy;
            assert!(is_known, "{uuid:?}: a version is missing");
            self.note(Rule::VersionWithSameContent);
            kept.push(version);
        }
        if !kept.is_empty() {
            let own = self.expected.entries.get_mut(&uuid).unwrap();
            own.object.history.get_or_insert_default();
        }
        let own = self.expected.entries.get_mut(&uuid).unwrap();
        if let Some(history) = &mut own.object.history {
            history.versions = kept;
        }
    }
}
