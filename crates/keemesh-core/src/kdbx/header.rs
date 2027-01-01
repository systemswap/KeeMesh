//! The outer header: everything that can be read without a key.

use super::{
    compression::{Compression, as_u64},
    dictionary::{self, VariantDictionary},
    kdf_fields,
    limits::{LimitKind, check},
    reader::{ByteReader, stored_size},
    settings::{Settings, UnknownFields},
};
use crate::{
    crypto::{AesKdf, Cipher, InnerKey, InnerStreamAlgorithm, KdfParams},
    error::{Damage, Error, FieldProblem, Result},
    memory::{collect, copy_of, extend, out_of_memory, push, try_collect},
    secret::{SecretBytes, SecretKey},
    signature,
};

/// Most fields that are accepted. A field takes few bytes in the file but far
/// more in memory.
const MAX_FIELDS: usize = 1 << 16;

/// The value of the closing field.
const END_VALUE: [u8; 4] = *b"\r\n\r\n";

/// The numbers of the fields.
mod id {
    pub(super) const END: u8 = 0;
    pub(super) const CIPHER: u8 = 2;
    pub(super) const COMPRESSION: u8 = 3;
    pub(super) const MASTER_SEED: u8 = 4;
    pub(super) const IV: u8 = 7;

    // Only in KDBX 4.
    pub(super) const KDF: u8 = 11;
    pub(super) const PUBLIC_CUSTOM_DATA: u8 = 12;

    // Only in KDBX 3.1.
    pub(super) const KDF_SALT: u8 = 5;
    pub(super) const KDF_ROUNDS: u8 = 6;
    pub(super) const INNER_KEY: u8 = 8;
    pub(super) const START_BYTES: u8 = 9;
    pub(super) const INNER_ALGORITHM: u8 = 10;
}

/// The fields of KDBX 4 that this program knows.
const KNOWN_4: &[u8] = &[
    id::CIPHER,
    id::COMPRESSION,
    id::MASTER_SEED,
    id::IV,
    id::KDF,
    id::PUBLIC_CUSTOM_DATA,
];

/// The fields of KDBX 3.1 that this program knows.
const KNOWN_3: &[u8] = &[
    id::CIPHER,
    id::COMPRESSION,
    id::MASTER_SEED,
    id::KDF_SALT,
    id::KDF_ROUNDS,
    id::IV,
    id::INNER_KEY,
    id::START_BYTES,
    id::INNER_ALGORITHM,
];

/// A version of the file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FormatVersion {
    /// The major version. Files with another one are another format.
    pub major: u16,
    /// The minor version. A higher one adds things that may be ignored.
    pub minor: u16,
}

impl FormatVersion {
    /// KDBX 3.1. It is read but never written.
    pub const V3_1: FormatVersion = FormatVersion { major: 3, minor: 1 };
    /// KDBX 4.0.
    pub const V4_0: FormatVersion = FormatVersion { major: 4, minor: 0 };
    /// KDBX 4.1, the newest version this program knows.
    pub const V4_1: FormatVersion = FormatVersion { major: 4, minor: 1 };

    /// Whether the version is newer than those this program knows. The file
    /// may then contain things that this program does not understand
    /// (KDBX-01).
    #[must_use]
    pub fn is_newer(self) -> bool {
        match self.major {
            3 => self > Self::V3_1,
            _ => self > Self::V4_1,
        }
    }

    fn check_readable(self) -> Result<()> {
        match self {
            // 3.0 is 3.1 before the hash of the header was invented.
            Self { major: 3 | 4, .. } => Ok(()),
            Self { major, minor } => Err(Error::UnsupportedVersion { major, minor }),
        }
    }
}

/// The outer header of a file.
#[derive(Debug)]
pub struct FileHeader {
    version: FormatVersion,
    cipher: Cipher,
    compression: Compression,
    kdf: KdfParams,
    public_custom_data: Option<VariantDictionary>,
    layout: Layout,
    pub(super) master_seed: [u8; 32],
    pub(super) iv: Vec<u8>,
    /// What KDBX 3.1 stores in the outer header and KDBX 4 elsewhere or not
    /// at all.
    pub(super) legacy: Option<Legacy>,
}

/// The fields that only KDBX 3.1 has.
#[derive(Debug)]
pub(super) struct Legacy {
    pub(super) inner_key: InnerKey,
    /// The decrypted payload begins with these bytes if the key is right.
    pub(super) start_bytes: SecretKey<32>,
}

impl FileHeader {
    /// The version of the format.
    #[must_use]
    pub fn version(&self) -> FormatVersion {
        self.version
    }

    /// The cipher of the payload.
    #[must_use]
    pub fn cipher(&self) -> Cipher {
        self.cipher
    }

    /// The compression of the payload.
    #[must_use]
    pub fn compression(&self) -> Compression {
        self.compression
    }

    /// The key derivation with its salt and its cost. The values are not
    /// proven before the file has been unlocked.
    #[must_use]
    pub fn kdf(&self) -> &KdfParams {
        &self.kdf
    }

    /// Data that other programs store readable without a key. It is not
    /// proven before the file has been unlocked.
    #[must_use]
    pub fn public_custom_data(&self) -> Option<&VariantDictionary> {
        self.public_custom_data.as_ref()
    }

    /// Whether the header contains fields or values that this program does
    /// not know. They are written back unchanged (KDBX-04).
    #[must_use]
    pub fn has_unknown_parts(&self) -> bool {
        self.layout.has_unknown()
            || self
                .public_custom_data
                .as_ref()
                .is_some_and(VariantDictionary::has_unknown_types)
    }

    /// The settings for writing the file again.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`]: a header can have hundreds of MiB.
    pub(super) fn settings(&self) -> Result<Settings> {
        let public_custom_data = self.public_custom_data.as_ref();
        Ok(Settings {
            version: self.version,
            cipher: self.cipher,
            compression: self.compression,
            kdf: self.kdf.copy()?,
            public_custom_data: public_custom_data
                .map(VariantDictionary::copy)
                .transpose()?,
            layout: if self.version.major == 3 {
                self.layout.converted_from_3()?
            } else {
                self.layout.copy()?
            },
            inner_layout: super::inner_header::InnerLayout::default(),
            is_header_proven: true,
            own_key: None,
        })
    }
}

/// The order of the fields and the content of those that this program does
/// not know, so that a file is written like it was read (KDBX-04).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Layout(Vec<Slot>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Slot {
    Known(u8),
    Unknown { id: u8, data: Vec<u8> },
}

impl Slot {
    fn copy(&self) -> Result<Self> {
        Ok(match self {
            Slot::Known(id) => Slot::Known(*id),
            Slot::Unknown { id, data } => Slot::Unknown {
                id: *id,
                data: copy_of(data)?,
            },
        })
    }
}

impl Default for Layout {
    /// The order for new files.
    fn default() -> Self {
        Self(KNOWN_4.iter().map(|id| Slot::Known(*id)).collect())
    }
}

impl Layout {
    fn has_unknown(&self) -> bool {
        self.0
            .iter()
            .any(|slot| matches!(slot, Slot::Unknown { .. }))
    }

    /// The fields that this program does not know, with their numbers.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(super) fn unknown_fields(&self) -> Result<UnknownFields<'_>> {
        let fields = self.0.iter().filter_map(|slot| match slot {
            Slot::Unknown { id, data } => Some((*id, data.as_slice())),
            Slot::Known(_) => None,
        });
        collect(fields)
    }

    /// Replaces the fields that this program does not know. The new ones come
    /// at the end; the place of a field has no meaning.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`]. The fields stay as they are then.
    pub(super) fn set_unknown_fields(&mut self, fields: &[(u8, &[u8])]) -> Result<()> {
        let fields = fields.iter().map(|(id, data)| {
            let data = copy_of(data)?;
            Ok(Slot::Unknown { id: *id, data })
        });
        let mut fields = try_collect(fields)?;
        self.0.try_reserve(fields.len()).map_err(out_of_memory)?;
        self.0.retain(|slot| matches!(slot, Slot::Known(_)));
        self.0.append(&mut fields);
        Ok(())
    }

    /// The layout for KDBX 4. The parameters of the key derivation take the
    /// place of the salt, and what KDBX 4 stores elsewhere has none.
    ///
    /// Unknown fields stay, except those whose number has a meaning in
    /// KDBX 4: they would be read as something they are not.
    fn converted_from_3(&self) -> Result<Self> {
        let mut slots = Vec::new();
        for slot in &self.0 {
            let slot = match slot {
                Slot::Known(id::KDF_SALT) => Slot::Known(id::KDF),
                Slot::Known(id) if KNOWN_4.contains(id) => Slot::Known(*id),
                Slot::Unknown { id, .. } if !KNOWN_4.contains(id) => slot.copy()?,
                _ => continue,
            };
            push(&mut slots, slot)?;
        }
        Ok(Self(slots))
    }

    pub(super) fn copy(&self) -> Result<Self> {
        let mut slots = Vec::new();
        for slot in &self.0 {
            push(&mut slots, slot.copy()?)?;
        }
        Ok(Self(slots))
    }
}

/// The fields as they stand in the file, not yet interpreted.
///
/// Splitting and interpreting are separate steps so that the hash of the
/// header can be checked in between. A changed byte is then reported as
/// damage and not, for example, as an unknown cipher.
#[derive(Debug)]
pub(super) struct RawHeader<'a> {
    version: FormatVersion,
    fields: Vec<(u8, &'a [u8])>,
    len: usize,
}

fn damaged(problem: FieldProblem) -> Error {
    Error::Damaged(Damage::Header(problem))
}

impl<'a> RawHeader<'a> {
    /// Finds the fields from the signature to the closing field.
    ///
    /// # Errors
    ///
    /// [`Error::NotKdbx`], [`Error::KeePass1File`],
    /// [`Error::UnsupportedVersion`], [`Error::LimitExceeded`] for too many
    /// fields, and [`Damage::Header`].
    pub(super) fn split(data: &'a [u8]) -> Result<Self> {
        let mut reader = ByteReader::new(data);
        check_signature(data)?;
        reader.bytes(signature::COMMON.len() + signature::KDBX.len());
        let version = reader.u16().zip(reader.u16());
        let (minor, major) = version.ok_or(damaged(FieldProblem::Truncated))?;
        let version = FormatVersion { major, minor };
        version.check_readable()?;

        let mut fields = Vec::new();
        loop {
            let truncated = damaged(FieldProblem::Truncated);
            let id = reader.u8().ok_or(truncated.clone())?;
            let value = if major == 3 {
                let size = reader.u16().ok_or(truncated)?;
                reader.bytes(size.into())
            } else {
                if reader.rest().len() < size_of::<i32>() {
                    return Err(truncated);
                }
                reader.sized_bytes()
            };
            let value = value.ok_or(damaged(FieldProblem::SizeOutOfRange(id)))?;
            // The format says what the closing field should contain, but not
            // that it has to.
            if id == id::END {
                break;
            }
            push(&mut fields, (id, value))?;
            check(
                LimitKind::HeaderItems,
                as_u64(fields.len()),
                as_u64(MAX_FIELDS),
            )?;
        }
        Ok(Self {
            version,
            fields,
            len: reader.position(),
        })
    }

    pub(super) fn version(&self) -> FormatVersion {
        self.version
    }

    /// Number of bytes from the signature to the end of the closing field.
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Gives every field its meaning.
    ///
    /// # Errors
    ///
    /// [`Damage::Header`] for missing, repeated and malformed fields,
    /// [`Error::UnknownCipher`], [`Error::UnknownCompression`],
    /// [`Error::UnknownKdf`], [`Error::KdfParameter`] and
    /// [`Error::UnknownInnerStream`].
    pub(super) fn interpret(&self) -> Result<FileHeader> {
        let is_3 = self.version.major == 3;
        let known = if is_3 { KNOWN_3 } else { KNOWN_4 };
        let layout = self.layout(known)?;

        let cipher = Cipher::from_id(self.array(id::CIPHER)?)?;
        let compression = u32::from_le_bytes(self.array(id::COMPRESSION)?);
        let compression = Compression::from_id(compression)?;
        let iv = self.value(id::IV)?;
        if iv.len() != cipher.iv_len() {
            return Err(damaged(FieldProblem::WrongSize(id::IV)));
        }
        let kdf = if is_3 {
            KdfParams::Aes(AesKdf {
                salt: self.array(id::KDF_SALT)?,
                rounds: u64::from_le_bytes(self.array(id::KDF_ROUNDS)?),
            })
        } else {
            kdf_fields::parse(&dictionary(id::KDF, self.value(id::KDF)?)?)?
        };
        let public_custom_data = if is_3 {
            None
        } else {
            self.find(id::PUBLIC_CUSTOM_DATA)
                .map(|data| dictionary(id::PUBLIC_CUSTOM_DATA, data))
                .transpose()?
        };
        Ok(FileHeader {
            version: self.version,
            cipher,
            compression,
            kdf,
            public_custom_data,
            layout,
            master_seed: self.array(id::MASTER_SEED)?,
            iv: copy_of(iv)?,
            legacy: is_3.then(|| self.legacy()).transpose()?,
        })
    }

    fn legacy(&self) -> Result<Legacy> {
        let algorithm = u32::from_le_bytes(self.array(id::INNER_ALGORITHM)?);
        let algorithm = InnerStreamAlgorithm::from_id(algorithm)?;
        let key = self.value(id::INNER_KEY)?;
        if key.is_empty() {
            return Err(damaged(FieldProblem::WrongSize(id::INNER_KEY)));
        }
        let start_bytes = SecretKey::copy_of(self.value(id::START_BYTES)?)
            .ok_or(damaged(FieldProblem::WrongSize(id::START_BYTES)))?;
        Ok(Legacy {
            inner_key: InnerKey::from_file(algorithm, SecretBytes::copy_of(key)?),
            start_bytes,
        })
    }

    fn find(&self, id: u8) -> Option<&'a [u8]> {
        self.fields
            .iter()
            .find(|(other, _)| *other == id)
            .map(|(_, value)| *value)
    }

    fn value(&self, id: u8) -> Result<&'a [u8]> {
        self.find(id).ok_or(damaged(FieldProblem::Missing(id)))
    }

    fn array<const N: usize>(&self, id: u8) -> Result<[u8; N]> {
        self.value(id)?
            .try_into()
            .map_err(|_| damaged(FieldProblem::WrongSize(id)))
    }

    fn layout(&self, known: &[u8]) -> Result<Layout> {
        let mut slots = Vec::new();
        for (id, value) in &self.fields {
            let slot = if !known.contains(id) {
                Slot::Unknown {
                    id: *id,
                    data: copy_of(value)?,
                }
            } else if slots.contains(&Slot::Known(*id)) {
                // Two programs could take different ones of them.
                return Err(damaged(FieldProblem::Duplicate(*id)));
            } else {
                Slot::Known(*id)
            };
            push(&mut slots, slot)?;
        }
        Ok(Layout(slots))
    }
}

/// What tells this save of a database from every other one, or `None` if the
/// header is not there as a whole.
///
/// It is the master seed: 32 random bytes that every program draws anew for
/// every save. They are at the beginning of the file and not secret. Therefore
/// they still tell which file it was to be if only a part of it has arrived
/// somewhere. Nothing proves that they are right: without the key, they only say
/// what somebody has written there.
#[must_use]
pub fn mark_of_save(file: &[u8]) -> Option<[u8; 32]> {
    RawHeader::split(file).ok()?.array(id::MASTER_SEED).ok()
}

fn dictionary(id: u8, data: &[u8]) -> Result<VariantDictionary> {
    VariantDictionary::parse(data).map_err(|problem| match problem {
        dictionary::Problem::Malformed => damaged(FieldProblem::Dictionary(id)),
        dictionary::Problem::Other(error) => error,
    })
}

fn check_signature(data: &[u8]) -> Result<()> {
    let (first, rest) = data.split_at_checked(4).unwrap_or((data, &[]));
    let (second, _) = rest.split_at_checked(4).unwrap_or((rest, &[]));
    if first == signature::COMMON && second == signature::KDB {
        return Err(Error::KeePass1File);
    }
    // A file that ends within the signature is a damaged one, for example
    // because a transfer broke off. This includes the empty file.
    if !signature::COMMON.starts_with(first) || !signature::KDBX.starts_with(second) {
        return Err(Error::NotKdbx);
    }
    if first.len() + second.len() < signature::COMMON.len() + signature::KDBX.len() {
        return Err(damaged(FieldProblem::Truncated));
    }
    Ok(())
}

/// Writes the outer header of KDBX 4 with the closing field.
///
/// # Errors
///
/// [`Error::VersionNotWritable`] for every major version other than 4,
/// [`Error::LimitExceeded`] if there are too many fields or one is larger than
/// the format allows, [`Damage::Header`] if the public custom data could not be
/// read again, and [`Error::OutOfMemory`].
pub(super) fn write(settings: &Settings, master_seed: &[u8; 32], iv: &[u8]) -> Result<Vec<u8>> {
    let FormatVersion { major, minor } = settings.version;
    if major != 4 {
        return Err(Error::VersionNotWritable { major, minor });
    }
    let kdf = kdf_fields::write(&settings.kdf)?;
    let values = [
        (id::CIPHER, Some(settings.cipher.id().to_vec())),
        (
            id::COMPRESSION,
            Some(settings.compression.id().to_le_bytes().to_vec()),
        ),
        (id::MASTER_SEED, Some(master_seed.to_vec())),
        (id::IV, Some(iv.to_vec())),
        (id::KDF, Some(kdf.write()?.ok_or(FIELD_TOO_LARGE)?)),
        (
            id::PUBLIC_CUSTOM_DATA,
            match &settings.public_custom_data {
                Some(data) => Some(data.write()?.ok_or(FIELD_TOO_LARGE)?),
                None => None,
            },
        ),
    ];

    let mut out = Vec::new();
    out.extend(signature::COMMON);
    out.extend(signature::KDBX);
    out.extend(minor.to_le_bytes());
    out.extend(major.to_le_bytes());
    let mut field = |id: u8, value: &[u8]| {
        push(&mut out, id)?;
        extend(&mut out, &stored_size(value).ok_or(FIELD_TOO_LARGE)?)?;
        extend(&mut out, value)
    };
    let slots = &settings.layout.0;
    // Public custom data that was added later has no place yet.
    let added = KNOWN_4.iter().map(|id| Slot::Known(*id));
    let added: Vec<Slot> = added.filter(|slot| !slots.contains(slot)).collect();
    for slot in slots.iter().chain(&added) {
        match slot {
            Slot::Known(known) => {
                let value = values.iter().find(|(id, _)| id == known);
                if let Some((id, Some(value))) = value {
                    field(*id, value)?;
                }
            }
            Slot::Unknown { id, data } => field(*id, data)?,
        }
    }
    field(id::END, &END_VALUE)?;
    // Public custom data comes from the caller and can have a form that no
    // program reads, for example too many items. That has to be noticed here
    // and not when the file is needed again.
    RawHeader::split(&out)?.interpret()?;
    Ok(out)
}

/// The format stores sizes as signed numbers of 32 bits.
const FIELD_TOO_LARGE: Error = Error::LimitExceeded {
    limit: LimitKind::FieldSize,
    value: 1 << 31,
    maximum: (1 << 31) - 1,
};
