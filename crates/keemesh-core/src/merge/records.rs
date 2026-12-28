//! The united list of deleted objects (SYNC-18).

use std::collections::HashSet;

use super::{
    encoding::Digester,
    fuller::fill_unknown,
    lists::unite_lists,
    side::{Both, Index, Side},
    unknown::unite,
};
use crate::{
    error::Result,
    memory::{add, push},
    model::{DeletedObjects, NOTHING, Uuid},
};

/// Unites the lists without the records of objects that stay. Each object is
/// in the list once, with the newest record.
pub(super) fn unite_records(
    sides: &Both<Index<'_>>,
    kept: &HashSet<Uuid>,
    priority: Side,
    digester: &mut Digester,
) -> Result<Option<DeletedObjects>> {
    let lists = sides.as_ref();
    let lists = lists.map(|side| side.database.deleted_objects.as_ref());
    if lists.local.is_none() && lists.remote.is_none() {
        return Ok(None);
    }
    let records = sides.as_ref().try_map(|side| {
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        let list = side.database.deleted_objects.iter();
        for record in list.flat_map(|list| &list.objects) {
            let uuid = record.uuid;
            if kept.contains(&uuid) || !add(&mut seen, uuid)? {
                continue;
            }
            if let Some(newest) = side.records.get(&uuid) {
                push(&mut records, (uuid, newest.copy()?))?;
            }
        }
        Ok(records)
    })?;
    let records = unite_lists(records, |_, both| {
        let times = both.as_ref().map(|record| record.deleted.get());
        let side = times.later();
        let mut newest = both.get(side).copy()?;
        if times.is_same() {
            fill_unknown(&mut newest.unknown, &both.local.unknown, digester)?;
        }
        Ok(newest)
    })?;
    let unknown = lists.map(|list| list.map_or(&NOTHING, |list| &list.unknown));
    Ok(Some(DeletedObjects {
        objects: records,
        unknown: unite(&unknown, priority, digester)?,
    }))
}
