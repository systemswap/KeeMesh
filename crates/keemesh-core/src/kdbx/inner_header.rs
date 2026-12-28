//! The inner header of KDBX 4: the key of the protected values and the
//! attachments, in front of the XML document.

use core::{cmp::Ordering, fmt};
use std::sync::{Arc, OnceLock};

use super::{
    compression::{PayloadReader, PayloadWriter, as_u64},
    limits::{LimitKind, check},
    settings::UnknownFields,
};
use crate::{
    crypto::{InnerKey, InnerStreamAlgorithm, sha256},
    error::{Damage, Error, FieldProblem, Result},
    memory::{collect, out_of_memory, push, try_collect},
    secret::SecretBytes,
};

/// Most fields that are accepted. An empty attachment takes six bytes in the
/// file but far more in memory.
const MAX_FIELDS: u64 = 1 << 20;

/// The flag of an attachment whose content should be protected in memory.
const FLAG_PROTECTED: u8 = 0x01;

/// The numbers of the fields.
mod id {
    pub(super) const END: u8 = 0;
    pub(super) const ALGORITHM: u8 = 1;
    pub(super) const KEY: u8 = 2;
    pub(super) const ATTACHMENT: u8 = 3;
}

/// The content of an attachment. The XML document refers to it by its place
/// in the list.
///
/// A copy shares the content. Two attachments are equal if their contents and
/// all their flags are.
#[derive(Debug, Clone)]
pub struct Attachment {
    /// All bits are kept, also those without a meaning today.
    flags: u8,
    content: Arc<Content>,
}

/// The content with its SHA-256, which is computed when somebody asks for it for
/// the first time.
///
/// All versions of an entry can refer to the same large content. Two files that
/// were read share nothing, so to compare the entries of both would read it
/// again for every version. With the checksum it is read once.
struct Content {
    data: SecretBytes,
    checksum: OnceLock<[u8; 32]>,
}

impl Content {
    fn new(data: SecretBytes) -> Self {
        let checksum = OnceLock::new();
        Self { data, checksum }
    }
}

/// Does not show the checksum: it would tell what the content is to somebody
/// who can guess it.
impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.data.fmt(f)
    }
}

impl Attachment {
    /// A new attachment.
    #[must_use]
    pub fn new(data: SecretBytes, protected: bool) -> Self {
        Self {
            flags: if protected { FLAG_PROTECTED } else { 0 },
            content: Arc::new(Content::new(data)),
        }
    }

    /// The content.
    #[must_use]
    pub fn data(&self) -> &SecretBytes {
        &self.content.data
    }

    /// The SHA-256 of the content.
    pub(crate) fn checksum(&self) -> &[u8; 32] {
        let checksum = &self.content.checksum;
        checksum.get_or_init(|| sha256(&[self.data().expose()]))
    }

    fn has_same_content(&self, other: &Self) -> bool {
        self.shares_content_with(other)
            || self.data().len() == other.data().len() && self.checksum() == other.checksum()
    }

    /// Whether the file asks for the content to be protected in memory. This
    /// program protects every attachment; the flag is only kept.
    #[must_use]
    pub fn is_protected(&self) -> bool {
        self.flags & FLAG_PROTECTED != 0
    }

    /// Whether both have the same content in the same place in memory.
    #[must_use]
    pub fn shares_content_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.content, &other.content)
    }

    /// Where the content is in memory. Attachments with the same address
    /// share their content.
    pub(crate) fn address(&self) -> usize {
        Arc::as_ptr(&self.content).addr()
    }

    /// All flags, also those without a meaning today.
    pub(crate) fn flags(&self) -> u8 {
        self.flags
    }

    /// The same content without flags.
    pub(crate) fn without_flags(&self) -> Self {
        Self {
            flags: 0,
            content: Arc::clone(&self.content),
        }
    }

    /// Sets the flags that another attachment has as well.
    pub(crate) fn join_flags(&mut self, other: &Self) {
        self.flags |= other.flags;
    }
}

impl PartialEq for Attachment {
    fn eq(&self, other: &Self) -> bool {
        self.flags == other.flags && self.has_same_content(other)
    }
}

impl Eq for Attachment {}

/// The order says nothing about what the content means, see [`SecretBytes`].
impl Ord for Attachment {
    fn cmp(&self, other: &Self) -> Ordering {
        self.flags.cmp(&other.flags).then_with(|| {
            if self.has_same_content(other) {
                Ordering::Equal
            } else {
                self.data().cmp(other.data())
            }
        })
    }
}

impl PartialOrd for Attachment {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The order of the fields and the content of those that this program does
/// not know (KDBX-04).
#[derive(Debug, Clone)]
pub(super) struct InnerLayout(Vec<Slot>);

#[derive(Debug, Clone)]
enum Slot {
    Algorithm,
    Key,
    /// A number of attachments in a row.
    Attachments(usize),
    Unknown {
        id: u8,
        data: Arc<SecretBytes>,
    },
}

impl Default for InnerLayout {
    /// The order for new files.
    fn default() -> Self {
        Self(vec![Slot::Algorithm, Slot::Key, Slot::Attachments(0)])
    }
}

impl InnerLayout {
    pub(super) fn has_unknown(&self) -> bool {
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
            Slot::Unknown { id, data } => Some((*id, data.expose())),
            Slot::Algorithm | Slot::Key | Slot::Attachments(_) => None,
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
            let data = Arc::new(SecretBytes::copy_of(data)?);
            Ok(Slot::Unknown { id: *id, data })
        });
        let mut fields = try_collect(fields)?;
        self.0.try_reserve(fields.len()).map_err(out_of_memory)?;
        let is_known = |slot: &Slot| !matches!(slot, Slot::Unknown { .. });
        self.0.retain(is_known);
        self.0.append(&mut fields);
        Ok(())
    }

    fn push_attachment(&mut self) -> Result<()> {
        if let Some(Slot::Attachments(count)) = self.0.last_mut() {
            *count = count.saturating_add(1);
        } else {
            push(&mut self.0, Slot::Attachments(1))?;
        }
        Ok(())
    }
}

/// What the inner header says.
#[derive(Debug)]
pub(super) struct InnerHeader {
    pub(super) key: InnerKey,
    pub(super) attachments: Vec<Attachment>,
    pub(super) layout: InnerLayout,
    /// Whether the closing field has a value. It means nothing, and no file of
    /// this program has it.
    pub(super) has_trailing_data: bool,
}

fn damaged(problem: FieldProblem) -> Error {
    Error::Damaged(Damage::InnerHeader(problem))
}

/// Reads the inner header up to and including its closing field.
///
/// Attachments that are in memory already can be given as `known`, in the
/// order of the file. They are compared with those of the file and shared, so
/// that there is never a second copy of them.
///
/// # Errors
///
/// [`Damage::InnerHeader`], [`Error::UnknownInnerStream`], the errors of
/// the [`PayloadReader`], and [`Error::SaveNotProven`] if an attachment is as
/// long as the known one and has another content.
pub(super) fn read(payload: &mut PayloadReader<'_>, known: &[Attachment]) -> Result<InnerHeader> {
    let mut algorithm = None;
    let mut key = None;
    let mut attachments = Vec::new();
    let mut layout = InnerLayout(Vec::new());
    let mut has_trailing_data = false;
    for count in 1u64.. {
        check(LimitKind::HeaderItems, count, MAX_FIELDS)?;
        let mut start = [0; 5];
        if !payload.fill(&mut start)? {
            return Err(damaged(FieldProblem::Truncated));
        }
        let [id, size @ ..] = start;
        let size = usize::try_from(i32::from_le_bytes(size))
            .map_err(|_| damaged(FieldProblem::SizeOutOfRange(id)))?;
        let mut value = |len| {
            payload
                .bytes(len)?
                .ok_or(damaged(FieldProblem::SizeOutOfRange(id)))
        };
        let duplicate = damaged(FieldProblem::Duplicate(id));
        let wrong_size = damaged(FieldProblem::WrongSize(id));
        match id {
            id::END => {
                has_trailing_data = !value(size)?.is_empty();
                break;
            }
            id::ALGORITHM => {
                let number = value(size)?.expose().try_into().map_err(|_| wrong_size)?;
                let number = InnerStreamAlgorithm::from_id(u32::from_le_bytes(number))?;
                if algorithm.replace(number).is_some() {
                    return Err(duplicate);
                }
                push(&mut layout.0, Slot::Algorithm)?;
            }
            id::KEY => {
                if size == 0 {
                    return Err(wrong_size);
                }
                if key.replace(value(size)?).is_some() {
                    return Err(duplicate);
                }
                push(&mut layout.0, Slot::Key)?;
            }
            id::ATTACHMENT => {
                let Some(len) = size.checked_sub(1) else {
                    return Err(wrong_size);
                };
                let flags = value(1)?.expose().first().copied().ok_or(wrong_size)?;
                let known = known.get(attachments.len()).map(|known| &known.content);
                let content = match known {
                    Some(known) if known.data.len() == len => {
                        if !payload.is_next(known.data.expose())? {
                            return Err(Error::SaveNotProven);
                        }
                        Arc::clone(known)
                    }
                    _ => Arc::new(Content::new(value(len)?)),
                };
                push(&mut attachments, Attachment { flags, content })?;
                layout.push_attachment()?;
            }
            id => {
                let data = Arc::new(value(size)?);
                push(&mut layout.0, Slot::Unknown { id, data })?;
            }
        }
    }
    let algorithm = algorithm.ok_or(damaged(FieldProblem::Missing(id::ALGORITHM)))?;
    let key = key.ok_or(damaged(FieldProblem::Missing(id::KEY)))?;
    Ok(InnerHeader {
        key: InnerKey::from_file(algorithm, key),
        attachments,
        layout,
        has_trailing_data,
    })
}

/// Writes the inner header with its closing field.
///
/// Unknown fields keep their place. If the number of attachments has changed,
/// those that are new come behind the last one that was there.
///
/// # Errors
///
/// [`Error::LimitExceeded`] if there are too many attachments or one is
/// larger than the format allows, and [`Error::OutOfMemory`].
pub(super) fn write(
    out: &mut PayloadWriter,
    layout: &InnerLayout,
    key: &InnerKey,
    attachments: &[Attachment],
) -> Result<()> {
    let fields = as_u64(attachments.len()).saturating_add(as_u64(layout.0.len()));
    // The closing field counts as well.
    check(LimitKind::HeaderItems, fields.saturating_add(1), MAX_FIELDS)?;
    let last = layout
        .0
        .iter()
        .rposition(|slot| matches!(slot, Slot::Attachments(_)));
    let mut open = attachments.iter();
    for (index, slot) in layout.0.iter().enumerate() {
        match slot {
            Slot::Algorithm => field(out, id::ALGORITHM, &[&key.algorithm().id().to_le_bytes()])?,
            Slot::Key => field(out, id::KEY, &[key.stored().expose()])?,
            Slot::Attachments(_) if last == Some(index) => write_attachments(out, &mut open)?,
            Slot::Attachments(count) => write_attachments(out, open.by_ref().take(*count))?,
            Slot::Unknown { id, data } => field(out, *id, &[data.expose()])?,
        }
    }
    write_attachments(out, open)?;
    field(out, id::END, &[])
}

fn write_attachments<'a>(
    out: &mut PayloadWriter,
    attachments: impl Iterator<Item = &'a Attachment>,
) -> Result<()> {
    for attachment in attachments {
        let content = attachment.data().expose();
        field(out, id::ATTACHMENT, &[&[attachment.flags], content])?;
    }
    Ok(())
}

fn field(out: &mut PayloadWriter, id: u8, parts: &[&[u8]]) -> Result<()> {
    let len = parts.iter().map(|part| part.len()).sum::<usize>();
    let size = i32::try_from(len).map_err(|_| Error::LimitExceeded {
        limit: LimitKind::FieldSize,
        value: as_u64(len),
        maximum: (1 << 31) - 1,
    })?;
    out.write(&[id])?;
    out.write(&size.to_le_bytes())?;
    parts.iter().try_for_each(|part| out.write(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment(content: &[u8], protected: bool) -> Attachment {
        Attachment::new(SecretBytes::from(content.to_vec()), protected)
    }

    /// The content counts and not its place in memory.
    #[test]
    fn equal_attachments() {
        let one = attachment(b"one", false);
        assert_eq!(one, one.clone());
        assert_eq!(one, attachment(b"one", false));
        for other in [
            attachment(b"one", true),
            attachment(b"two", false),
            attachment(b"one ", false),
            attachment(b"", false),
        ] {
            assert_ne!(one, other);
            assert_eq!(one.cmp(&other), other.cmp(&one).reverse());
            assert_ne!(one.cmp(&other), Ordering::Equal);
        }
        let empty = attachment(b"", false);
        assert_eq!(empty.cmp(&attachment(b"", false)), Ordering::Equal);
    }

    #[test]
    fn debug_output_shows_neither_content_nor_checksum() {
        let one = attachment(b"one", false);
        let before = format!("{one:?}");
        assert_eq!(one.checksum(), &sha256(&[b"one"]));
        assert_eq!(format!("{one:?}"), before);
        assert_eq!(before, "Attachment { flags: 0, content: SecretBytes(..) }");
    }
}
