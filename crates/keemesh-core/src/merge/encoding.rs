//! The bytes from which checksums are computed.
//!
//! Every value has a fixed length, or its length stands in front of it. The
//! number of members stands in front of every list. Two different contents
//! are therefore never the same bytes. All numbers are little-endian.

use super::Checksum;
use crate::{
    crypto::sha256,
    error::Result,
    kdbx::Attachment,
    model::{Attribute, Part, Time, Unknown, Uuid, Value},
    secret::{SecretBytes, SharedText},
    xml::PROTECTED,
};

/// Computes checksums one after the other.
///
/// Here is how it puts single values into bytes. The module `checksum` says
/// what belongs to a content.
///
/// The bytes are secrets, so their memory is overwritten.
#[derive(Default)]
pub(super) struct Digester {
    out: SecretBytes,
}

impl Digester {
    /// Begins the bytes of a content of this kind. No kind is the beginning
    /// of another one.
    pub(super) fn begin(&mut self, kind: &[u8]) -> Result<()> {
        self.out.truncate(0);
        self.bytes(kind)
    }

    /// The SHA-256 checksum of everything since [`Digester::begin`].
    pub(super) fn finish(&mut self) -> Checksum {
        let checksum = sha256(&[self.out.expose()]);
        self.out.truncate(0);
        Checksum(checksum)
    }

    fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.out.extend(bytes)
    }

    pub(super) fn byte(&mut self, byte: u8) -> Result<()> {
        self.raw(&[byte])
    }

    pub(super) fn flag(&mut self, flag: bool) -> Result<()> {
        self.byte(flag.into())
    }

    pub(super) fn number(&mut self, number: u64) -> Result<()> {
        self.raw(&number.to_le_bytes())
    }

    pub(super) fn signed(&mut self, number: i64) -> Result<()> {
        self.raw(&number.to_le_bytes())
    }

    /// The number of members of a list, or the length of a text.
    pub(super) fn count(&mut self, count: usize) -> Result<()> {
        self.number(u64::try_from(count).unwrap_or(u64::MAX))
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.count(bytes.len())?;
        self.raw(bytes)
    }

    pub(super) fn str(&mut self, text: &str) -> Result<()> {
        self.bytes(text.as_bytes())
    }

    /// A text for which it makes no difference whether it is absent or empty.
    pub(super) fn text(&mut self, text: Option<&SharedText>) -> Result<()> {
        self.str(text.map_or("", SharedText::expose))
    }

    /// An identifier. The one that consists of zeros stands for none.
    pub(super) fn uuid(&mut self, uuid: Option<Uuid>) -> Result<()> {
        self.raw(uuid.unwrap_or(Uuid::ZERO).as_bytes())
    }

    /// A value that can be absent.
    pub(super) fn optional<T>(
        &mut self,
        value: Option<T>,
        write: impl FnOnce(&mut Self, T) -> Result<()>,
    ) -> Result<()> {
        self.flag(value.is_some())?;
        value.map_or(Ok(()), |value| write(self, value))
    }

    /// A value for which it makes a difference whether it is absent or cannot
    /// be read.
    pub(super) fn value<T>(
        &mut self,
        value: &Value<T>,
        write: impl FnOnce(&mut Self, &T) -> Result<()>,
    ) -> Result<()> {
        match value {
            Value::Absent => self.byte(0),
            Value::Known(value) => {
                self.byte(1)?;
                write(self, value)
            }
            Value::Unreadable(text) => {
                self.byte(2)?;
                self.str(text.expose())
            }
        }
    }

    pub(super) fn time(&mut self, time: Time) -> Result<()> {
        self.signed(time.seconds())
    }

    /// The content of an attachment, by its length and its checksum. The
    /// mark for protection does not count.
    pub(super) fn attachment(&mut self, attachment: &Attachment) -> Result<()> {
        self.count(attachment.data().len())?;
        self.raw(attachment.checksum())
    }

    /// What this program does not know. The marks for protection at values
    /// that it does know do not count.
    pub(super) fn unknown(&mut self, unknown: &Unknown) -> Result<()> {
        self.unknown_with(unknown, |_| true)
    }

    /// As [`Digester::unknown`], with the attributes of only some of the values
    /// that this program knows. `counts` gets their names.
    pub(super) fn unknown_with(
        &mut self,
        unknown: &Unknown,
        counts: impl Fn(&str) -> bool + Clone,
    ) -> Result<()> {
        self.attributes(unknown.attributes())?;
        let counting = |attributes: &[Attribute]| attributes.iter().any(|own| !is_mark(own));
        let values = unknown.all_value_attributes();
        let values =
            values.filter(|(value, attributes)| counts(value.expose()) && counting(attributes));
        self.count(values.clone().count())?;
        for (value, attributes) in values {
            self.str(value.expose())?;
            let attributes = attributes.iter().filter(|own| !is_mark(own));
            self.count(attributes.clone().count())?;
            for own in attributes {
                self.pair(own)?;
            }
        }
        self.elements(unknown.content())
    }

    /// Unknown elements, or a part of them.
    pub(super) fn elements(&mut self, parts: &[Part]) -> Result<()> {
        self.count(parts.len())?;
        parts.iter().try_for_each(|part| match part {
            Part::Open { name, attributes } => {
                self.byte(1)?;
                self.str(name.expose())?;
                self.attributes(attributes.as_slice())
            }
            Part::Reference {
                attributes,
                content,
            } => {
                self.byte(2)?;
                self.attributes(attributes.as_slice())?;
                self.attachment(content)
            }
            Part::Text(text) => {
                self.byte(3)?;
                self.str(text.expose())
            }
            Part::Protected {
                name,
                attributes,
                value,
                content,
            } => {
                self.byte(if content.is_none() { 4 } else { 6 })?;
                self.str(name.expose())?;
                self.attributes(attributes.as_slice())?;
                self.bytes(value.expose())?;
                content
                    .iter()
                    .try_for_each(|content| self.attachment(content))
            }
            Part::Close => self.byte(5),
        })
    }

    fn attributes(&mut self, attributes: &[Attribute]) -> Result<()> {
        self.count(attributes.len())?;
        attributes.iter().try_for_each(|own| self.pair(own))
    }

    fn pair(&mut self, attribute: &Attribute) -> Result<()> {
        self.str(attribute.name.expose())?;
        self.str(attribute.value.expose())
    }
}

/// Whether an attribute only says that its value is encrypted in the file.
fn is_mark(attribute: &Attribute) -> bool {
    attribute.name.expose() == PROTECTED
}
