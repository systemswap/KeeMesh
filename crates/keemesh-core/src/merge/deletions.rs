//! What the records of deleted objects mean for the objects that are still
//! there (SYNC-18).

use std::collections::HashMap;

use super::side::{Both, Index, Side};
use crate::{
    edit::second_after,
    error::Result,
    memory::{insert, push},
    model::{DeletedObject, Group, Time, Times, Uuid, Value},
};

/// What happens to an object that at least one side has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Nothing speaks against the object. A record that all sides with the
    /// object have as well stays in the list.
    Untouched,
    /// The object was deleted after its last change. The time is the one of
    /// the deletion.
    Deleted(Time),
    /// The object was changed or moved after a deletion, or there is doubt.
    /// The record goes. The object has to count as changed after this time,
    /// if there is one: otherwise the next device with the record, or another
    /// program, would delete it (SYNC-18).
    Kept(Option<Time>),
}

/// Decides about an object.
///
/// `changes` says for each side that has the object when it was changed or
/// moved the last time, or `None` if the side does not know. `records` are the
/// records of its deletion.
///
/// * Only the record of a side that does not have the object can delete it. A
///   side with both has got the object back after the deletion, or its record
///   has never deleted anything.
/// * An object that was changed in the second of its deletion is kept, and so
///   is one without any time: nobody knows whether the change came later.
pub(super) fn judge(
    changes: &Both<Option<Option<Time>>>,
    records: &Both<Option<&DeletedObject>>,
) -> Verdict {
    let time = |side: Side| records.get(side).and_then(|record| record.deleted.get());
    let has_record = records.as_ref().map(Option::is_some);
    if !has_record.local && !has_record.remote {
        return Verdict::Untouched;
    }
    let newest = time(Side::Local).max(time(Side::Remote));
    let Some((side, changed)) = changes.only() else {
        // Both sides have it.
        return if has_record.local && has_record.remote {
            Verdict::Untouched
        } else {
            Verdict::Kept(newest)
        };
    };
    if !has_record.get(side.other()) {
        return Verdict::Untouched;
    }
    // An own record says that the object came back after it. An object without
    // any time stays in doubt all the same.
    let changed = changed.map(|changed| {
        let back = time(side).map(second_after);
        back.map_or(changed, |back| changed.max(back))
    });
    match (time(side.other()), changed) {
        (Some(deleted), Some(changed)) if deleted > changed => Verdict::Deleted(deleted),
        _ => Verdict::Kept(newest),
    }
}

/// The groups that stay although the other side has deleted them, and since when
/// they count as changed.
///
/// Somebody takes a group out of the recycle bin while another device empties
/// the bin. Only the group has a new time then, but what is in it was moved as
/// well and must not be deleted. The same is true for a group that somebody has
/// renamed: it stays, and an empty shell is not what they expect. An object that
/// was deleted alone, from a group that is still there, stays deleted, whatever
/// happens to the groups around it.
pub(super) struct Rescues(Both<HashMap<Uuid, Time>>);

impl Rescues {
    /// The time of a rescue is the one that the group has after the merge, not
    /// the one that it has now. Otherwise the next merge would find a later time
    /// and rescue more than this one, and two merges would never agree.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn find(sides: &Both<Index<'_>>) -> Result<Self> {
        let of = |side: Side| {
            let (own, other) = (sides.get(side), sides.get(side.other()));
            let mut rescues = HashMap::new();
            if other.records.is_empty() {
                return Ok(rescues);
            }
            let mut open: Vec<(&Group, Option<Time>)> = Vec::new();
            push(&mut open, (&own.database.root, None))?;
            while let Some((group, around)) = open.pop() {
                let since = if other.groups.contains_key(&group.uuid) {
                    None
                } else {
                    let changed = last_change(group.times.as_ref(), around);
                    let mut changes = Both::default();
                    *changes.get_mut(side) = Some(changed);
                    let records = sides.as_ref();
                    let records = records.map(|side| side.records.get(&group.uuid).copied());
                    match judge(&changes, &records) {
                        Verdict::Kept(Some(deleted)) => {
                            around.max(changed).max(Some(second_after(deleted)))
                        }
                        Verdict::Kept(None) | Verdict::Deleted(_) | Verdict::Untouched => around,
                    }
                };
                if let Some(since) = since {
                    insert(&mut rescues, group.uuid, since)?;
                }
                for inner in &group.groups {
                    push(&mut open, (inner, since))?;
                }
            }
            Ok(rescues)
        };
        Ok(Self(Both {
            local: of(Side::Local)?,
            remote: of(Side::Remote)?,
        }))
    }

    /// When an object of a side was changed or moved the last time, by itself or
    /// with a rescued group around it. `None` if its own times do not say: then
    /// it is in doubt, and so it stays.
    pub(super) fn last_change(
        &self,
        side: Side,
        times: Option<&Times>,
        parent: Option<Uuid>,
    ) -> Option<Time> {
        let around = parent.and_then(|parent| self.0.get(side).get(&parent));
        last_change(times, around.copied())
    }
}

/// `around` is the time of a rescued group around the object.
fn last_change(times: Option<&Times>, around: Option<Time>) -> Option<Time> {
    let times = times?;
    let own = times
        .last_modified
        .get()
        .max(times.location_changed.get())?;
    Some(around.map_or(own, |around| own.max(around)))
}

/// Makes an object count as changed after the time of a deletion that did not
/// remove it.
pub(super) fn change_after(modified: &mut Value<Time>, deleted: Time) {
    if modified.get().is_none_or(|modified| modified <= deleted) {
        *modified = second_after(deleted).into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Unknown, Uuid};

    fn at(seconds: i64) -> Time {
        Time::from_seconds(seconds)
    }

    fn verdict(
        local: (Option<Option<i64>>, Option<i64>),
        remote: (Option<Option<i64>>, Option<i64>),
    ) -> Verdict {
        let record = |time: Option<i64>| {
            time.map(|time| DeletedObject {
                uuid: Uuid::ZERO,
                deleted: at(time).into(),
                unknown: Unknown::default(),
            })
        };
        let records = Both {
            local: record(local.1),
            remote: record(remote.1),
        };
        let changes = Both {
            local: local.0.map(|time| time.map(at)),
            remote: remote.0.map(|time| time.map(at)),
        };
        let swapped = Both {
            local: changes.remote,
            remote: changes.local,
        };
        let verdict = judge(&changes, &records.as_ref().map(Option::as_ref));
        let records = Both {
            local: records.remote.as_ref(),
            remote: records.local.as_ref(),
        };
        assert_eq!(verdict, judge(&swapped, &records), "in both directions");
        verdict
    }

    #[test]
    fn a_deletion_counts_only_if_it_is_newer_than_the_last_change() {
        let has = |time| (Some(Some(time)), None);
        let record = |time| (None, Some(time));
        assert_eq!(verdict(has(5), record(6)), Verdict::Deleted(at(6)));
        assert_eq!(verdict(has(5), record(5)), Verdict::Kept(Some(at(5))));
        assert_eq!(verdict(has(6), record(5)), Verdict::Kept(Some(at(5))));
        let without_time = (Some(None), None);
        assert_eq!(verdict(without_time, record(5)), Verdict::Kept(Some(at(5))));
        assert_eq!(verdict(has(5), (None, None)), Verdict::Untouched);
        assert_eq!(verdict(has(5), has(7)), Verdict::Untouched);
    }

    #[test]
    fn a_side_with_the_object_never_deletes_it() {
        let has = |time| (Some(Some(time)), None);
        let both = |time, record| (Some(Some(time)), Some(record));
        assert_eq!(verdict(both(5, 9), has(7)), Verdict::Kept(Some(at(9))));
        // The state of both sides, so nothing has to change.
        assert_eq!(verdict(both(5, 9), both(5, 9)), Verdict::Untouched);
        assert_eq!(verdict(both(5, 9), (None, None)), Verdict::Untouched);
        // It came back after the ninth second at least.
        assert_eq!(
            verdict(both(5, 9), (None, Some(9))),
            Verdict::Kept(Some(at(9)))
        );
        assert_eq!(
            verdict(both(5, 9), (None, Some(10))),
            Verdict::Kept(Some(at(10)))
        );
        assert_eq!(
            verdict(both(5, 9), (None, Some(11))),
            Verdict::Deleted(at(11))
        );
        // Its record does not tell when it was changed.
        let undated = (Some(None), Some(5));
        assert_eq!(
            verdict(undated, (None, Some(9))),
            Verdict::Kept(Some(at(9)))
        );
    }

    #[test]
    fn a_kept_object_counts_as_changed_after_the_deletion() {
        let changed = |modified: Value<Time>| {
            let mut modified = modified;
            change_after(&mut modified, at(10));
            modified.get()
        };
        assert_eq!(changed(at(12).into()), Some(at(12)));
        assert_eq!(changed(at(10).into()), Some(at(11)));
        assert_eq!(changed(at(3).into()), Some(at(11)));
        assert_eq!(changed(Value::Absent), Some(at(11)));
        assert_eq!(changed(Value::Unreadable("x".into())), Some(at(11)));
    }
}
