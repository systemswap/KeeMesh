//! In which groups the objects are, and which ones are deleted.

use std::collections::BTreeMap;

use keemesh_core::model::{DeletedObject, Time, Uuid};

use super::{Rule, Rules, modified, moved, set};

/// Where the objects are.
impl Rules {
    pub(super) fn entry_moves(&mut self) {
        for uuid in self.expected.entries.keys().copied().collect::<Vec<_>>() {
            let target = self.target.entries.get(&uuid);
            let source = self.source.entries.get(&uuid);
            let (Some(target), Some(source)) = (target, source) else {
                continue;
            };
            let times = [target, source].map(|own| moved(own.object.current.times.as_ref()));
            if times[0] == times[1] {
                let parent = target.parent;
                let previous = target.object.current.previous_parent.clone();
                self.keep(parent);
                let own = self.expected.entries.get_mut(&uuid).unwrap();
                let own_previous = &mut own.object.current.previous_parent;
                if own.parent != parent || *own_previous != previous {
                    own.parent = parent;
                    *own_previous = previous;
                    self.note(Rule::MoveInSameSecond);
                }
            }
        }
    }

    /// A group that was deleted stays if something is in it.
    fn keep(&mut self, group: Option<Uuid>) {
        let mut group = group;
        while let Some(uuid) = group {
            if self.expected.groups.contains_key(&uuid) {
                return;
            }
            let own = self.target.groups.get(&uuid);
            let own = own.or(self.source.groups.get(&uuid)).unwrap().clone();
            group = own.parent;
            self.expected.groups.insert(uuid, own);
            self.expected.records.remove(&uuid);
        }
    }

    /// The original makes the newer moves of the source one after the other and
    /// leaves out one into a group that is in the moved one by then.
    pub(super) fn group_moves(&mut self) {
        let mut parents: BTreeMap<Uuid, Option<Uuid>> = BTreeMap::new();
        for side in [&self.source, &self.target] {
            parents.extend(side.groups.iter().map(|(uuid, own)| (*uuid, own.parent)));
        }
        for uuid in self.in_order() {
            let (target, source) = (self.target.groups.get(&uuid), self.source.groups.get(&uuid));
            let (Some(target), Some(source)) = (target, source) else {
                continue;
            };
            let times = [target, source].map(|own| moved(own.object.times.as_ref()));
            if times[1] <= times[0] || target.parent == source.parent {
                continue;
            }
            let mut above = source.parent;
            while above.is_some_and(|above| above != uuid) {
                above = parents[&above.unwrap()];
            }
            if above.is_none() {
                parents.insert(uuid, source.parent);
            }
        }
        for (uuid, parent) in parents {
            let Some(own) = self.expected.groups.get(&uuid) else {
                continue;
            };
            let (target, source) = (self.target.groups.get(&uuid), self.source.groups.get(&uuid));
            let (Some(target), Some(source)) = (target, source) else {
                continue;
            };
            let times = [target, source].map(|own| moved(own.object.times.as_ref()));
            let rule = match times[0] == times[1] {
                true => Rule::MoveInSameSecond,
                false => Rule::Circle,
            };
            let time = times[0].max(times[1]);
            let previous = if times[1] > times[0] { source } else { target };
            let previous = previous.object.previous_parent.clone();
            let is_same_time = moved(own.object.times.as_ref()) == time;
            if own.parent != parent || own.object.previous_parent != previous || !is_same_time {
                self.keep(parent);
                let own = self.expected.groups.get_mut(&uuid).unwrap();
                own.parent = parent;
                own.object.previous_parent = previous;
                own.object.times.as_mut().unwrap().location_changed = time.into();
                self.note(rule);
            }
        }
    }

    /// The groups of the target in the order in which the original looks at them:
    /// all that are in a group, then what is in the first one of these, and so
    /// on.
    fn in_order(&self) -> Vec<Uuid> {
        let mut order = Vec::new();
        let mut open = vec![self.target.rest.root.clone()];
        while let Some(group) = open.pop() {
            order.extend(group.groups.iter().map(|group| group.uuid));
            open.extend(group.groups.into_iter().rev());
        }
        order
    }
}

/// The deletions.
impl Rules {
    /// The record of the other side for an object that only one side has.
    pub(super) fn record(&self, uuid: Uuid) -> Option<(DeletedObject, Time)> {
        let records = [&self.target, &self.source].map(|side| side.records.get(&uuid));
        let newest = records.into_iter().flatten();
        let newest = newest.max_by_key(|record| record.deleted.get())?;
        Some((newest.clone(), newest.deleted.get()?))
    }

    pub(super) fn deletions(&mut self) {
        for uuid in self.expected.entries.keys().copied().collect::<Vec<_>>() {
            let sides = [&self.target, &self.source].map(|side| side.entries.get(&uuid));
            let ([Some(own), None] | [None, Some(own)], Some((record, deleted))) =
                (sides, self.record(uuid))
            else {
                continue;
            };
            let times = own.object.current.times.clone();
            let time = modified(times.as_ref());
            if time < deleted {
                let is_moved = moved(times.as_ref()) >= deleted;
                self.expected.entries.remove(&uuid);
                self.expected.records.insert(uuid, record);
                self.note(if is_moved {
                    Rule::MovedAfterDeletion
                } else {
                    Rule::RescuedByGroup
                });
            } else {
                let own = &mut self.expected.entries.get_mut(&uuid).unwrap().object;
                let own = &mut own.current.times.as_mut().unwrap().last_modified;
                set(&mut self.used, own, time.into(), Rule::TimeAfterDeletion);
            }
        }
        for uuid in self.bottom_up() {
            let sides = [&self.target, &self.source].map(|side| side.groups.get(&uuid));
            let ([Some(own), None] | [None, Some(own)], Some((record, deleted))) =
                (sides, self.record(uuid))
            else {
                continue;
            };
            let times = own.object.times.clone();
            let time = modified(times.as_ref());
            let groups = self.expected.groups.values().map(|own| own.parent);
            let mut parents = groups.chain(self.expected.entries.values().map(|own| own.parent));
            let is_empty = !parents.any(|parent| parent == Some(uuid));
            if time < deleted && is_empty {
                let is_moved = moved(times.as_ref()) >= deleted;
                self.expected.groups.remove(&uuid);
                self.expected.records.insert(uuid, record);
                self.note(if is_moved {
                    Rule::MovedAfterDeletion
                } else {
                    Rule::RescuedByGroup
                });
            } else {
                let own = &mut self.expected.groups.get_mut(&uuid).unwrap().object;
                let own = &mut own.times.as_mut().unwrap().last_modified;
                set(&mut self.used, own, time.into(), Rule::TimeAfterDeletion);
            }
        }
    }

    /// The groups that are expected, each one behind those in it.
    fn bottom_up(&self) -> Vec<Uuid> {
        let depth = |uuid: Uuid| {
            let mut depth = 0;
            let mut above = self.expected.groups[&uuid].parent;
            while let Some(parent) = above {
                depth += 1;
                above = self.expected.groups[&parent].parent;
            }
            depth
        };
        let mut groups: Vec<Uuid> = self.expected.groups.keys().copied().collect();
        groups.sort_by_cached_key(|uuid| std::cmp::Reverse(depth(*uuid)));
        groups
    }
}
