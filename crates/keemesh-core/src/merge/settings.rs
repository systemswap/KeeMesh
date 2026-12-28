//! The settings of the file: encryption, key derivation, compression and what
//! else the headers hold (SYNC-20a).

use super::{
    lists::{numbered, unite_lists},
    side::{Both, Side},
    unknown::Priority,
};
use crate::{
    error::{Error, Result},
    kdbx::{Settings, UnknownFields, VariantDictionary},
    memory::{collect, copy_of_text, try_collect},
    model::Meta,
};

/// The settings of one of the two files that are merged.
#[derive(Debug, Clone, Copy)]
pub struct FileSettings<'s> {
    /// The settings of the file.
    pub settings: &'s Settings,
    /// The settings of the database in it, as they were before the merge.
    pub meta: &'s Meta,
}

/// The settings for the merged file.
#[derive(Debug, Clone)]
pub struct MergedSettings {
    /// The settings.
    pub settings: Settings,
    /// Whose derived key belongs to them. It is the one of the other side only
    /// if its key derivation was taken over, so usually nothing has to be
    /// derived again.
    ///
    /// This is about the salt and the parameters. If the master key itself is
    /// different on both sides, the caller decides which one counts and hands
    /// it to [`Settings::renew_key`].
    pub key_from: Side,
    /// Whether they are different from those of the local side.
    pub is_local_changed: bool,
    /// Whether the file of the other side has to be written because of them
    /// (SYNC-22).
    pub is_remote_changed: bool,
}

/// Merges the settings of two files.
///
/// Cipher, compression and key derivation come from the side whose settings
/// were changed last. If both have the same time there, the local ones stay,
/// and the other file does not have to be written because of them: two devices
/// would otherwise change it to and fro. A key derivation that only has another
/// salt is the same one.
///
/// The public custom data and the fields of the headers that this program does
/// not know are united. If both sides have a different value, the one from the
/// side with the newer settings counts, or the same one on every device if both
/// are equally new.
///
/// The version of the format is the newer one of both. It is never a reason to
/// write a file.
///
/// # Errors
///
/// * [`Error::HeaderNotProven`] if one of the files is of version 3.1 and has
///   no proof for its header. Its content must not be merged either, because it
///   may have been decrypted wrongly.
/// * [`Error::OutOfMemory`].
pub fn merge_settings(local: FileSettings<'_>, remote: FileSettings<'_>) -> Result<MergedSettings> {
    let sides = Both { local, remote };
    if !sides
        .map(|side| side.settings.is_header_proven())
        .into_iter()
        .all(|proven| proven)
    {
        return Err(Error::HeaderNotProven);
    }
    let times = sides.map(|side| side.meta.settings_changed.get());
    // The local one if both are the same.
    let newer = times.greater();
    let priority = if times.is_same() {
        Priority::Checksum
    } else {
        Priority::Side(newer)
    };
    let settings = sides.map(|side| side.settings);
    let version = settings.local.version.max(settings.remote.version);
    let mut merged = settings.local.for_version(version)?;
    let source = settings.get(newer);
    merged.cipher = source.cipher;
    merged.compression = source.compression;
    let is_other_kdf = !source.kdf.is_same_apart_from_salt(&settings.local.kdf);
    if is_other_kdf {
        merged.take_key_derivation_of(source)?;
    }

    let data = settings.map(|settings| settings.public_custom_data.as_ref());
    merged.public_custom_data = unite_data(&data, priority)?;
    let [outer, inner] = settings.local.unknown_fields()?;
    let [other_outer, other_inner] = settings.remote.unknown_fields()?;
    let outer = Both {
        local: outer,
        remote: other_outer,
    };
    let inner = Both {
        local: inner,
        remote: other_inner,
    };
    let fields = [
        unite_fields(outer, priority)?,
        unite_fields(inner, priority)?,
    ];
    if !has_same_fields(&fields, settings.local)? {
        let [outer, inner] = &fields;
        merged.set_unknown_fields([outer, inner])?;
    }

    let is_changed = settings.try_map(|side| {
        let data = [side, &merged].map(|settings| settings.public_custom_data.as_ref());
        Ok(!is_same_data(data)? || !has_same_fields(&fields, side)?)
    })?;
    let has_other_method = settings.map(|side| {
        side.cipher != merged.cipher
            || side.compression != merged.compression
            || !side.kdf.is_same_apart_from_salt(&merged.kdf)
    });
    Ok(MergedSettings {
        key_from: if is_other_kdf { newer } else { Side::Local },
        is_local_changed: is_changed.local || has_other_method.local,
        is_remote_changed: is_changed.remote || (has_other_method.remote && !times.is_same()),
        settings: merged,
    })
}

/// Unites fields that this program does not know. If one side has several with
/// the same number, they are a list, and all different ones are taken.
fn unite_fields<'f>(
    fields: Both<UnknownFields<'f>>,
    priority: Priority,
) -> Result<UnknownFields<'f>> {
    let mut is_list = [false; 256];
    for fields in [&fields.local, &fields.remote] {
        let mut seen = [false; 256];
        for (id, _) in fields {
            let id = usize::from(*id);
            if let (Some(seen), Some(is_list)) = (seen.get_mut(id), is_list.get_mut(id)) {
                *is_list |= core::mem::replace(seen, true);
            }
        }
    }
    let keyed = fields.try_map(|fields| {
        numbered(fields.into_iter().map(|(id, data)| {
            let is_list = is_list.get(usize::from(id)) == Some(&true);
            ((id, is_list.then_some(data)), (id, data))
        }))
    })?;
    unite_lists(keyed, |_, both| Ok(*both.get(priority.choose(&both))))
}

/// Whether a side has exactly these fields, in any order.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
fn has_same_fields(fields: &[UnknownFields<'_>; 2], settings: &Settings) -> Result<bool> {
    for (fields, mut own) in fields.iter().zip(settings.unknown_fields()?) {
        let mut fields = collect(fields.iter().copied())?;
        fields.sort_unstable();
        own.sort_unstable();
        if fields != own {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Unites the data that can be read without a key, item by item.
fn unite_data(
    data: &Both<Option<&VariantDictionary>>,
    priority: Priority,
) -> Result<Option<VariantDictionary>> {
    let (local, remote) = match (data.local, data.remote) {
        (Some(local), Some(remote)) => (local, remote),
        (Some(only), None) | (None, Some(only)) => return only.copy().map(Some),
        (None, None) => return Ok(None),
    };
    if is_same_data([Some(local), Some(remote)])? {
        return local.copy().map(Some);
    }
    let items = Both { local, remote };
    let items = items.try_map(|data| numbered(data.iter().map(|item| (item.0, item))))?;
    let items = unite_lists(items, |_, both| Ok(*both.get(priority.choose(&both))))?;
    let items = items
        .into_iter()
        .map(|(name, value)| Ok((copy_of_text(name)?, value.copy()?)));
    let items = try_collect(items)?;
    Ok(Some(VariantDictionary::united(local, remote, items)))
}

/// Whether both have the same items, in any order. No items are the same as no
/// dictionary.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
fn is_same_data(data: [Option<&VariantDictionary>; 2]) -> Result<bool> {
    let [one, other] = data.map(|data| {
        let items = data.into_iter().flat_map(VariantDictionary::iter);
        let mut items = collect(items)?;
        items.sort_unstable();
        Ok(items)
    });
    Ok(one? == other?)
}
