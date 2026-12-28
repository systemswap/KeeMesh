//! Writes the document of a database.
//!
//! The order of the elements is that of the schema. The original writes them
//! in this order as well, so programs that read less carefully than they
//! should are used to it. What this program does not know comes at the end of
//! the object to which it belongs.

mod attachments;
mod meta;
mod tree;

use self::attachments::Contents;
use super::{
    base64, can_hold,
    chars::{append_attribute, append_text, append_value},
    names::{PROTECTED, REFERENCE, VALUE},
    references::number_in,
    values::TextForm,
    weight::{self, Budget},
};
use crate::{
    crypto::{InnerKey, InnerStream},
    error::Result,
    kdbx::{Attachment, LimitKind, Limits, MAX_ELEMENT_DEPTH, Payload, check},
    model::{Attribute, Database, Part, Unknown, Value},
    secret::{SecretBytes, SharedText},
};

/// Writes the document. Returns it with the contents of the attachments and
/// the weight of the database.
pub(super) fn write(
    database: &Database,
    inner_key: &InnerKey,
    limits: &Limits,
) -> Result<(SecretBytes, Vec<Attachment>, u64)> {
    let mut taken = 0;
    loop {
        let mut writer = Writer::new(inner_key, limits)?;
        writer.taken = taken;
        writer.document(database)?;
        let weight = writer.budget.used();
        let are_free = writer.are_numbers_free();
        let (out, contents) = (writer.out, writer.contents.into_list());
        if are_free {
            return Ok((out, contents, weight));
        }
        // A number that led nowhere would lead to a content now. How many
        // there are is known only here, and the second attempt knows it from
        // the start.
        taken = u64::try_from(contents.len()).unwrap_or(u64::MAX);
    }
}

/// Whether [`write`] would give exactly this document and these attachments.
///
/// The document is compared piece by piece while it is written, so there is
/// never a second one in the memory.
pub(super) fn gives(database: &Database, expected: &Payload, limits: &Limits) -> Result<bool> {
    let mut writer = Writer::new(&expected.inner_key, limits)?;
    writer.expected = Some(expected.xml.expose());
    writer.document(database)?;
    // The first attempt has to be the right one: in a document that was
    // written here, every number that leads nowhere is a free one.
    let is_document = !writer.is_different && writer.expected.is_some_and(<[u8]>::is_empty);
    let is_same = is_document && writer.are_numbers_free();
    Ok(is_same && writer.contents.into_list() == expected.attachments)
}

/// The document is compared as soon as so many bytes of it are there.
const COMPARED_AT_ONCE: usize = 1 << 16;

struct Writer<'d> {
    /// The document. If it is only compared, the part that was not yet.
    out: SecretBytes,
    /// What still has to come if the document is only compared.
    expected: Option<&'d [u8]>,
    /// Whether something else came than was expected.
    is_different: bool,
    /// Used again for every protected value.
    scratch: SecretBytes,
    /// The key stream of the protected values, which have to be encrypted in
    /// the order of the document.
    stream: InnerStream,
    budget: Budget,
    /// Number of open elements.
    depth: u64,
    contents: Contents<'d>,
    /// The numbers below this one belong to contents of the file. Zero as long
    /// as nobody knows how many there will be.
    taken: u64,
    /// The lowest number that was written and must not belong to a content.
    lowest_free: u64,
}

impl<'d> Writer<'d> {
    fn new(inner_key: &InnerKey, limits: &Limits) -> Result<Self> {
        Ok(Writer {
            out: SecretBytes::new(),
            expected: None,
            is_different: false,
            scratch: SecretBytes::new(),
            stream: inner_key.stream()?,
            budget: Budget::new(limits.content),
            depth: 0,
            contents: Contents::default(),
            taken: 0,
            lowest_free: u64::MAX,
        })
    }

    /// Whether no number that leads nowhere belongs to a content.
    fn are_numbers_free(&self) -> bool {
        let count = u64::try_from(self.contents.len()).unwrap_or(u64::MAX);
        self.lowest_free >= count
    }

    fn document(&mut self, database: &'d Database) -> Result<()> {
        self.raw("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>")?;
        self.open("KeePassFile", &database.unknown)?;
        self.meta(&database.meta)?;
        self.root(database)?;
        self.close("KeePassFile", &database.unknown)?;
        self.compare();
        Ok(())
    }

    /// Compares what is there with what was expected, and forgets it.
    fn compare(&mut self) {
        let Some(expected) = &mut self.expected else {
            return;
        };
        match expected.strip_prefix(self.out.expose()) {
            Some(rest) => *expected = rest,
            None => self.is_different = true,
        }
        self.out.truncate(0);
    }

    fn raw(&mut self, text: &str) -> Result<()> {
        self.out.extend(text.as_bytes())
    }

    /// Writes the start tag of an object.
    fn open(&mut self, name: &str, unknown: &Unknown) -> Result<()> {
        self.start(name, unknown.attributes(), false)
    }

    /// Writes the unknown content of an object and its end tag.
    fn close(&mut self, name: &str, unknown: &'d Unknown) -> Result<()> {
        self.parts(unknown.content())?;
        self.end(name)
    }

    /// Writes a start tag. Whether a value is protected is not told by the
    /// attributes, because there can be other reasons for it than the file.
    fn start(&mut self, name: &str, attributes: &[Attribute], is_protected: bool) -> Result<()> {
        let mark = [(PROTECTED, "True")];
        self.start_with(name, attributes, if is_protected { &mark } else { &[] })
    }

    /// Writes a start tag with unknown and known attributes. An unknown one
    /// with the name of a known one is left out: no element can have both. A
    /// file that this program could not open again must not be written, so the
    /// limits of the reader hold here as well.
    fn start_with(
        &mut self,
        name: &str,
        unknown: &[Attribute],
        known: &[(&str, &str)],
    ) -> Result<()> {
        self.depth = self.depth.saturating_add(1);
        check(LimitKind::ElementDepth, self.depth, MAX_ELEMENT_DEPTH)?;
        self.raw("<")?;
        self.raw(name)?;
        for attribute in unknown {
            self.budget.charge(weight::ATTRIBUTE)?;
            self.budget.charge(weight::text(attribute.name.expose()))?;
            self.budget.charge(weight::text(attribute.value.expose()))?;
            let own = attribute.name.expose();
            if known.iter().all(|(name, _)| *name != own) {
                self.attribute(own, attribute.value.expose())?;
            }
        }
        for (name, value) in known {
            self.attribute(name, value)?;
        }
        self.raw(">")
    }

    fn attribute(&mut self, name: &str, value: &str) -> Result<()> {
        self.raw(" ")?;
        self.raw(name)?;
        self.raw("=\"")?;
        append_attribute(value, &mut self.out)?;
        self.raw("\"")
    }

    fn end(&mut self, name: &str) -> Result<()> {
        self.depth = self.depth.saturating_sub(1);
        self.raw("</")?;
        self.raw(name)?;
        self.raw(">")?;
        if self.out.len() >= COMPARED_AT_ONCE {
            self.compare();
        }
        Ok(())
    }

    /// Writes an element with a text, if there is one.
    fn text(&mut self, name: &str, text: Option<&SharedText>, unknown: &Unknown) -> Result<()> {
        match text {
            Some(text) => self.leaf(name, text.expose(), unknown),
            None => Ok(()),
        }
    }

    /// Writes an element with a value. An absent value gives no element, and
    /// a text that nobody could read is written as it was. It is encrypted if
    /// it has characters that XML cannot hold: it was so in its file, but the
    /// value of an entry can stand beside the marks of an earlier version of it
    /// that was restored.
    fn value<T: TextForm>(
        &mut self,
        name: &str,
        value: &Value<T>,
        unknown: &Unknown,
    ) -> Result<()> {
        let value = match value {
            Value::Absent => return Ok(()),
            Value::Unreadable(text) => {
                let attributes = self.value_attributes(name, unknown)?;
                let is_protected = is_marked(attributes) || !can_hold(text.expose());
                return self.leaf_with(name, text.expose(), attributes, is_protected);
            }
            Value::Known(value) => value,
        };
        self.budget.charge(value.weight())?;
        let attributes = self.value_attributes(name, unknown)?;
        let is_protected = is_marked(attributes);
        self.start(name, attributes, is_protected)?;
        if is_protected {
            self.scratch.truncate(0);
            value.append_to(&mut self.scratch)?;
            self.encrypted()?;
        } else {
            value.append_to(&mut self.out)?;
        }
        self.end(name)
    }

    /// Writes an element with a text. It is encrypted if it was so in the
    /// file. Characters that XML cannot hold are left out otherwise.
    fn leaf(&mut self, name: &str, text: &str, unknown: &Unknown) -> Result<()> {
        let attributes = self.value_attributes(name, unknown)?;
        self.leaf_with(name, text, attributes, is_marked(attributes))
    }

    fn leaf_with(
        &mut self,
        name: &str,
        text: &str,
        attributes: &[Attribute],
        is_protected: bool,
    ) -> Result<()> {
        self.budget.charge(weight::text(text))?;
        self.start(name, attributes, is_protected)?;
        if is_protected {
            self.protected(text.as_bytes())?;
        } else {
            append_value(text, &mut self.out)?;
        }
        self.end(name)
    }

    fn value_attributes<'u>(
        &mut self,
        name: &str,
        unknown: &'u Unknown,
    ) -> Result<&'u [Attribute]> {
        let attributes = unknown.value_attributes(name);
        if !attributes.is_empty() {
            self.budget.charge(weight::text(name))?;
        }
        Ok(attributes)
    }

    fn protected(&mut self, value: &[u8]) -> Result<()> {
        self.scratch.truncate(0);
        self.scratch.extend(value)?;
        self.encrypted()
    }

    /// Encrypts what is in the buffer and writes it.
    fn encrypted(&mut self) -> Result<()> {
        self.stream.apply(self.scratch.expose_mut())?;
        base64::append(self.scratch.expose(), &mut self.out)
    }

    /// Writes unknown content.
    fn parts(&mut self, parts: &'d [Part]) -> Result<()> {
        let mut open: Vec<&str> = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            self.budget.charge(weight::PART)?;
            match part {
                Part::Open { name, attributes } => {
                    self.budget.charge(weight::text(name.expose()))?;
                    let attributes = attributes.as_slice();
                    match parts.get(index..).and_then(number_in) {
                        Some(number) => {
                            self.start_with_free_number(name, attributes, number, false)?;
                        }
                        None => self.start(name.expose(), attributes, false)?,
                    }
                    open.push(name.expose());
                }
                Part::Reference {
                    attributes,
                    content,
                } => {
                    self.budget.charge(weight::text(VALUE))?;
                    self.start_with_content(attributes.as_slice(), content, false)?;
                    open.push(VALUE);
                }
                Part::Text(text) => {
                    self.budget.charge(weight::text(text.expose()))?;
                    append_text(text.expose(), &mut self.out)?;
                }
                Part::Protected {
                    name,
                    attributes,
                    value,
                    content,
                } => {
                    self.budget.charge(weight::text(name.expose()))?;
                    self.budget.charge(weight::bytes(value.expose()))?;
                    let attributes = attributes.as_slice();
                    let number = parts.get(index..).and_then(number_in);
                    if let Some(content) = content {
                        self.start_with_content(attributes, content, true)?;
                    } else if let Some(number) = number {
                        self.start_with_free_number(name, attributes, number, true)?;
                    } else {
                        self.start(name.expose(), attributes, true)?;
                    }
                    self.protected(value.expose())?;
                    self.end(name.expose())?;
                }
                // The reader keeps only complete elements.
                Part::Close => {
                    if let Some(name) = open.pop() {
                        self.end(name)?;
                    }
                }
            }
        }
        while let Some(name) = open.pop() {
            self.end(name)?;
        }
        Ok(())
    }

    /// Writes a start tag with a number that leads nowhere. The number stands
    /// behind the other attributes, whether it stays or not: the next save finds
    /// a free number here, and with another order it would give another
    /// document. The proof of every save compares the bytes, so such a file
    /// could be opened and never be saved.
    fn start_with_free_number(
        &mut self,
        name: &SharedText,
        attributes: &[Attribute],
        number: u64,
        is_protected: bool,
    ) -> Result<()> {
        let number = self.free_number(number).map(|number| number.to_string());
        let mut own = attributes.iter();
        let own = own.find(|attribute| attribute.name.expose() == REFERENCE);
        let own = own.map_or("", |attribute| attribute.value.expose());
        let number = number.as_deref().unwrap_or(own);
        self.start_with_number(name.expose(), attributes, number, is_protected)
    }

    /// Writes the start tag of an element that refers to the content of an
    /// attachment.
    fn start_with_content(
        &mut self,
        attributes: &[Attribute],
        content: &'d Attachment,
        is_protected: bool,
    ) -> Result<()> {
        let number = self.contents.number(content)?.to_string();
        // For the reader this is an attribute like any other.
        self.budget.charge(weight::ATTRIBUTE)?;
        self.budget.charge(weight::text(REFERENCE))?;
        self.budget.charge(weight::text(&number))?;
        self.start_with_number(VALUE, attributes, &number, is_protected)
    }

    fn start_with_number(
        &mut self,
        name: &str,
        attributes: &[Attribute],
        number: &str,
        is_protected: bool,
    ) -> Result<()> {
        let known = [(REFERENCE, number), (PROTECTED, "True")];
        let known = if is_protected {
            &known[..]
        } else {
            &known[..1]
        };
        self.start_with(name, attributes, known)
    }

    /// A number in unknown content that belonged to no content in the file
    /// from which it comes. Another program must not find one by it in this
    /// file either. Returns another number if this one is taken.
    fn free_number(&mut self, number: u64) -> Option<u64> {
        let other = (number < self.taken).then(|| number.saturating_add(self.taken));
        self.lowest_free = self.lowest_free.min(other.unwrap_or(number));
        other
    }
}

/// Whether a value was encrypted in the file from which it comes.
pub(super) fn is_marked(attributes: &[Attribute]) -> bool {
    let mut attributes = attributes.iter();
    attributes.any(|attribute| attribute.name.expose() == PROTECTED)
}
