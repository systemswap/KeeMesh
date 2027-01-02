//! The custom icons (SYNC-19, SYNC-19a).

use std::collections::HashMap;

use super::{
    Checksum, Conflict, Subject,
    deletions::{Verdict, change_after, judge},
    encoding::Digester,
    fuller::fill_icon,
    icon_references::Disputed,
    lists::{numbered, unite_lists},
    side::{Both, Index, Side},
    unknown::unite,
    versions::Key,
};
use crate::{
    edit::newest_icon_uses,
    error::Result,
    memory::{insert, push},
    model::{CustomIcon, CustomIcons, NOTHING, Uuid},
};

/// The icons of both sides and what the deletions mean for them.
pub(super) struct Icons {
    /// What the records say about each icon of both sides.
    pub(super) verdicts: HashMap<Uuid, Verdict>,
    /// Which of them one side has and the other one has deleted.
    pub(super) disputed: Disputed,
}

impl Icons {
    /// Decides which icons stay.
    ///
    /// An icon goes if it was deleted after its last change, unless a version
    /// of a group or an entry uses it that was changed after the deletion.
    /// Then somebody has chosen it on a device that did not know the deletion
    /// yet.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn judge(sides: &Both<Index<'_>>) -> Result<Self> {
        let mut verdicts = HashMap::new();
        let mut disputed = Disputed::default();
        let all = sides.local.icons.keys().chain(sides.remote.icons.keys());
        for uuid in all {
            let icons = sides.as_ref().map(|side| side.icons.get(uuid));
            let records = sides.as_ref().map(|side| side.records.get(uuid).copied());
            let changes = icons.map(|icon| icon.map(|icon| icon.last_modified.get()));
            insert(&mut verdicts, *uuid, judge(&changes, &records))?;
            if let Some((side, _)) = icons.only()
                && records.get(side.other()).is_some()
            {
                disputed.insert(*uuid, side)?;
            }
        }
        let is_deleted = |verdict: &Verdict| matches!(verdict, Verdict::Deleted(_));
        if verdicts.values().any(is_deleted) {
            let uses = sides.as_ref();
            let uses = uses.try_map(|side| newest_icon_uses(side.database))?;
            for (uuid, verdict) in &mut verdicts {
                if let Verdict::Deleted(deleted) = *verdict {
                    let used = uses.as_ref().map(|uses| uses.get(uuid).copied());
                    if used.local.max(used.remote) > Some(deleted) {
                        *verdict = Verdict::Kept(Some(deleted));
                    } else {
                        disputed.remove(*uuid);
                    }
                }
            }
        }
        Ok(Self { verdicts, disputed })
    }

    /// The icons that stay although there are records of a deletion.
    pub(super) fn kept(&self) -> impl Iterator<Item = Uuid> {
        let verdicts = self.verdicts.iter();
        let kept = verdicts.filter(|(_, verdict)| matches!(verdict, Verdict::Kept(_)));
        kept.map(|(uuid, _)| *uuid)
    }

    /// The icons of the merged database.
    pub(super) fn unite(
        &self,
        sides: &Both<Index<'_>>,
        priority: Side,
        digester: &mut Digester,
        conflicts: &mut Vec<Conflict>,
    ) -> Result<Option<CustomIcons>> {
        let all = sides.as_ref();
        let all = all.map(|side| side.database.meta.custom_icons.as_ref());
        let keyed = all.try_map(|icons| self.keyed(icons, digester))?;
        let mut icons = unite_lists(keyed, |_, both| {
            let both = with_fuller_forms(both, digester)?;
            let keys = both.as_ref().try_map(|icon| key(icon, digester))?;
            if keys.is_same() {
                return Ok(both.local.max(both.remote));
            }
            let side = keys.as_ref().map(|key| key.time).later();
            if keys.local.time != keys.remote.time {
                return Ok(both.into_side(side));
            }
            if let Some(uuid) = both.local.uuid {
                let conflict = Conflict {
                    subject: Subject::Icon(uuid),
                    discarded: side.other(),
                };
                push(conflicts, conflict)?;
            }
            // The program that has written the target may not know the names.
            let other = both.get(side.other()).copy()?;
            let mut icon = both.into_side(side);
            fill_icon(&mut icon, &other, digester)?;
            Ok(icon)
        })?;
        for icon in &mut icons {
            let verdict = icon.uuid.and_then(|uuid| self.verdicts.get(&uuid));
            if let Some(Verdict::Kept(Some(deleted))) = verdict {
                change_after(&mut icon.last_modified, *deleted);
            }
        }
        let is_there = all.local.is_some() || all.remote.is_some();
        let unknown = all.map(|icons| icons.map_or(&NOTHING, |icons| &icons.unknown));
        let unknown = unite(&unknown, priority, digester)?;
        Ok(is_there.then_some(CustomIcons { icons, unknown }))
    }

    /// The icons of one side that stay, with what they are matched by. An icon
    /// without an identifier is only the same as one with the same content.
    fn keyed(
        &self,
        icons: Option<&CustomIcons>,
        digester: &mut Digester,
    ) -> Result<Vec<(IconKey, CustomIcon)>> {
        let mut keyed = Vec::new();
        for icon in icons.iter().flat_map(|all| &all.icons) {
            let verdict = icon.uuid.and_then(|uuid| self.verdicts.get(&uuid));
            if matches!(verdict, Some(Verdict::Deleted(_))) {
                continue;
            }
            let checksum = match icon.uuid {
                Some(_) => None,
                None => Some(digester.icon(icon)?),
            };
            push(&mut keyed, ((icon.uuid, checksum), icon.copy()?))?;
        }
        numbered(keyed)
    }
}

/// The icon of both sides, each one with what its file lacks, if they are the
/// same apart from that.
fn with_fuller_forms(both: Both<CustomIcon>, digester: &mut Digester) -> Result<Both<CustomIcon>> {
    if both.is_same() {
        return Ok(both);
    }
    let mut filled = both.as_ref().try_map(CustomIcon::copy)?;
    fill_icon(&mut filled.local, &both.remote, digester)?;
    fill_icon(&mut filled.remote, &both.local, digester)?;
    let is_same = filled.as_ref().try_map(|icon| key(icon, digester))?;
    Ok(if is_same.is_same() { filled } else { both })
}

type IconKey = ((Option<Uuid>, Option<Checksum>), usize);

fn key(icon: &CustomIcon, digester: &mut Digester) -> Result<Key> {
    Ok(Key {
        time: icon.last_modified.get(),
        checksum: digester.icon(icon)?,
    })
}
