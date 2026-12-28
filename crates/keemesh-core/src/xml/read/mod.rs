//! Reads the document of a database.
//!
//! The document is read once from its start to its end. That is necessary
//! because all protected values are encrypted with one key stream, in the
//! order of the document: whoever passes over one of them reads all that
//! follow wrongly. For the same reason protected values are decrypted
//! wherever they stand, also in content that this program does not know.

mod attachments;
mod check;
mod identify;
mod meta;
mod tree;

use self::attachments::Pool;
use super::{
    Remarks, base64,
    names::{PROTECT_IN_MEMORY, PROTECTED, REFERENCE, VALUE},
    tokens::{RawAttribute, Tag, Text, TextBuilder, Token, Tokens},
    values::TextForm,
    weight::{self, Budget},
};
use crate::{
    crypto::{Control, InnerStream},
    error::{Damage, DocumentProblem, Error, Result},
    kdbx::{Limits, Payload},
    memory::push,
    model::{Attribute, Attributes, Colour, Database, Meta, Part, Unknown, Value},
    secret::{SecretBytes, SecretText, SharedText},
};

/// Reads a document, see [`super::read`]. Returns the weight of the content
/// as well.
pub(super) fn read(
    payload: &Payload,
    limits: &Limits,
    control: &dyn Control,
) -> Result<(Database, Remarks, u64)> {
    let reader = Reader {
        tokens: Tokens::new(payload.xml.expose(), limits.content)?,
        stream: payload.inner_key.stream()?,
        budget: Budget::new(limits.content),
        remarks: Remarks::default(),
        pool: Pool::new(&payload.attachments, limits.payload)?,
        names: Names::default(),
        control,
    };
    reader.document()
}

struct Reader<'a> {
    tokens: Tokens<'a>,
    /// The key stream of the protected values.
    stream: InnerStream,
    budget: Budget,
    remarks: Remarks,
    /// The contents of attachments.
    pool: Pool,
    names: Names,
    /// Asked while attachments are unpacked.
    control: &'a dyn Control,
}

fn problem(problem: DocumentProblem) -> Error {
    Error::Document(problem)
}

/// Adds one to a number of the remarks.
fn count(number: &mut u64) {
    *number = number.saturating_add(1);
}

impl<'a> Reader<'a> {
    /// Reads the whole document.
    fn document(mut self) -> Result<(Database, Remarks, u64)> {
        let tag = match self.tokens.next()? {
            Token::Open(tag) if tag.name == "KeePassFile" => tag,
            Token::Open(_) => return Err(problem(DocumentProblem::NoDatabase)),
            _ => return Err(Error::Damaged(Damage::Xml)),
        };
        let mut unknown = Unknown::default();
        self.keep_attributes(&tag, &mut unknown)?;
        let mut meta: Option<Meta> = None;
        let mut database: Option<Database> = None;
        while let Some(child) = self.child(&mut unknown)? {
            match child.name {
                "Meta" if meta.is_some() => return Err(problem(DocumentProblem::Repeated)),
                "Meta" => meta = Some(self.meta(&child)?),
                "Root" if database.is_some() => return Err(problem(DocumentProblem::Repeated)),
                "Root" => database = Some(self.root(&child)?),
                _ => self.keep(child, &mut unknown)?,
            }
        }
        // What stands behind the root element has to be XML as well.
        let Token::End = self.tokens.next()? else {
            return Err(Error::Damaged(Damage::Xml));
        };
        let mut database = database.ok_or(problem(DocumentProblem::NoGroups))?;
        database.meta = meta.unwrap_or_default();
        database.unknown = unknown;
        self.complete(&mut database)?;
        Ok((database, self.remarks, self.budget.used()))
    }

    /// Does what is only possible when the whole document has been read.
    fn complete(&mut self, database: &mut Database) -> Result<()> {
        let (pool, remarks) = (&mut self.pool, &mut self.remarks);
        database.change_unknown(&mut |unknown| {
            let repeated = &mut remarks.repeated_elements;
            *repeated = repeated.saturating_add(unknown.settle()?);
            pool.resolve(unknown)
        })?;
        pool.settle(database, remarks)?;
        identify::name_objects(database, remarks)?;
        check::look_over(database, remarks)
    }

    /// The start tag of the next element inside the one that is open, or
    /// `None` at its end. Text between the elements has no meaning; if there
    /// is any, it is kept.
    fn child(&mut self, unknown: &mut Unknown) -> Result<Option<Tag<'a>>> {
        let mut stray = TextBuilder::default();
        let tag = loop {
            match self.tokens.next()? {
                Token::Text(piece) => stray.push(piece)?,
                Token::Open(tag) => break Some(tag),
                Token::Close | Token::End => break None,
            }
        };
        if let Some(text) = stray.take_unless_blank()? {
            count(&mut self.remarks.unknown_content);
            let text = self.shared(text)?;
            self.budget.charge(weight::PART)?;
            unknown.add_content(Part::Text(text))?;
        }
        Ok(tag)
    }

    /// Reads a value that is written as the text of an element.
    ///
    /// If the element occurs for the second time, the last value counts, as
    /// in the original (KDBX-12).
    fn value(&mut self, tag: &Tag<'a>, slot: &mut impl Slot, unknown: &mut Unknown) -> Result<()> {
        // An encrypted value was a secret to the program that wrote it. The
        // mark is kept, so that the value is encrypted again when it is
        // written. The other mark says nothing.
        self.value_attributes(tag, slot.is_filled(), unknown, |attribute| {
            Ok(attribute.name == PROTECTED && !is_protected(attribute)?)
        })?;
        self.fill(tag, slot)
    }

    /// Reads the text of an element into its place.
    fn fill(&mut self, tag: &Tag<'a>, slot: &mut impl Slot) -> Result<()> {
        let text = self.text(tag)?;
        if !slot.fill(text, self)? {
            count(&mut self.remarks.unreadable_values);
        }
        Ok(())
    }

    /// Keeps the attributes of a value except those that `is_known` accepts,
    /// with the declarations of their prefixes.
    fn value_attributes(
        &mut self,
        tag: &Tag<'a>,
        is_repeated: bool,
        unknown: &mut Unknown,
        is_known: impl Fn(&RawAttribute<'a>) -> Result<bool>,
    ) -> Result<()> {
        let mut attributes = Vec::new();
        for attribute in &tag.attributes {
            if is_known(attribute)? {
                continue;
            }
            if attribute.name != PROTECTED {
                count(&mut self.remarks.unknown_content);
            }
            push(&mut attributes, self.attribute(attribute)?)?;
        }
        for declaration in tag.declarations_outside(tag.depth) {
            push(&mut attributes, self.attribute(declaration)?)?;
        }
        if is_repeated {
            count(&mut self.remarks.repeated_elements);
        }
        if is_repeated || !attributes.is_empty() {
            let name = self.shared(Text::Borrowed(tag.name))?;
            unknown.set_value_attributes(name, Attributes::new(attributes)?)?;
        }
        Ok(())
    }

    /// The text of an element, decrypted if it is protected. Reads up to the
    /// end of the element.
    fn text(&mut self, tag: &Tag<'a>) -> Result<Text<'a>> {
        if !has_protected_value(tag)? {
            return self.plain_text();
        }
        let value = self.protected_bytes()?;
        let text = SecretText::from_utf8(value).ok_or(problem(DocumentProblem::ProtectedValue))?;
        Ok(Text::Built(SharedText::from(text)))
    }

    /// The text up to the end of the element that is open.
    fn plain_text(&mut self) -> Result<Text<'a>> {
        let mut text = TextBuilder::default();
        loop {
            match self.tokens.next()? {
                Token::Text(piece) => text.push(piece)?,
                Token::Close => return text.finish(),
                Token::Open(_) => return Err(problem(DocumentProblem::ElementInValue)),
                Token::End => return Err(Error::Damaged(Damage::Xml)),
            }
        }
    }

    /// The decrypted value of the element that is open.
    fn protected_bytes(&mut self) -> Result<SecretBytes> {
        let text = self.plain_text()?;
        let value = base64::decode(text.as_str())?;
        let mut value = value.ok_or(problem(DocumentProblem::ProtectedValue))?;
        self.stream.apply(value.expose_mut())?;
        Ok(value)
    }

    /// Takes a text for the model.
    fn shared(&mut self, text: Text<'a>) -> Result<SharedText> {
        self.budget.charge(weight::text(text.as_str()))?;
        text.into_shared()
    }

    /// Keeps the attributes of an object. The format knows none at any of
    /// the objects. The object can be moved, so the declarations of their
    /// prefixes come with them.
    fn keep_attributes(&mut self, tag: &Tag<'a>, unknown: &mut Unknown) -> Result<()> {
        for attribute in &tag.attributes {
            count(&mut self.remarks.unknown_content);
            let attribute = self.attribute(attribute)?;
            unknown.add_attribute(attribute)?;
        }
        for declaration in tag.declarations_outside(tag.depth) {
            let declaration = self.attribute(declaration)?;
            unknown.add_attribute(declaration)?;
        }
        Ok(())
    }

    fn attribute(&mut self, attribute: &RawAttribute<'a>) -> Result<Attribute> {
        self.budget.charge(weight::ATTRIBUTE)?;
        Ok(Attribute {
            name: self.shared(Text::Borrowed(attribute.name))?,
            value: attribute.value().and_then(|value| self.shared(value))?,
        })
    }

    /// Keeps an element that this program does not know, with everything in
    /// it.
    fn keep(&mut self, tag: Tag<'a>, unknown: &mut Unknown) -> Result<()> {
        count(&mut self.remarks.unknown_content);
        self.parts(tag, &mut |part| unknown.add_content(part))
    }

    /// Reads an element that has no place in the model and in the files that
    /// this program writes.
    fn pass_over(&mut self, tag: Tag<'a>) -> Result<()> {
        count(&mut self.remarks.content_without_place);
        self.parts(tag, &mut |_| Ok(()))
    }

    /// Takes an element apart. White space in it is kept exactly, because
    /// nobody here knows whether it means something. Declarations of prefixes
    /// that stand outside of the element are added where they are needed,
    /// because the object can be moved away from them.
    fn parts(&mut self, tag: Tag<'a>, sink: &mut dyn FnMut(Part) -> Result<()>) -> Result<()> {
        let top = tag.depth;
        let mut depth = 0usize;
        let mut opened = Some(tag);
        loop {
            if let Some(tag) = opened.take() {
                self.budget.charge(weight::PART)?;
                let name = self.shared(Text::Borrowed(tag.name))?;
                let mut secret = None;
                if has_protected_value(&tag)? {
                    secret = Some(self.protected_bytes()?);
                }
                // An element without a value that names the content of an
                // attachment. The mark says nothing there, but it stays.
                let is_empty = secret.as_ref().is_some_and(SecretBytes::is_empty);
                let is_reference = is_empty && is_reference(&tag);
                let mut attributes = Vec::new();
                for attribute in &tag.attributes {
                    if is_reference || attribute.name != PROTECTED {
                        push(&mut attributes, self.attribute(attribute)?)?;
                    }
                }
                for declaration in tag.declarations_outside(top) {
                    push(&mut attributes, self.attribute(declaration)?)?;
                }
                let attributes = Attributes::new(attributes)?;
                match secret {
                    None => {
                        sink(Part::Open { name, attributes })?;
                        depth = depth.saturating_add(1);
                    }
                    Some(_) if is_reference => {
                        self.budget.charge(weight::PART)?;
                        sink(Part::Open { name, attributes })?;
                        sink(Part::Close)?;
                    }
                    Some(value) => {
                        self.budget.charge(weight::bytes(value.expose()))?;
                        sink(Part::Protected {
                            name,
                            attributes,
                            value: value.into(),
                            content: None,
                        })?;
                    }
                }
            }
            if depth == 0 {
                return Ok(());
            }
            let mut text = TextBuilder::default();
            let is_end = loop {
                match self.tokens.next()? {
                    Token::Text(piece) => text.push(piece)?,
                    Token::Open(tag) => {
                        opened = Some(tag);
                        break false;
                    }
                    Token::Close => break true,
                    Token::End => return Err(Error::Damaged(Damage::Xml)),
                }
            };
            let text = text.finish()?;
            if !text.as_str().is_empty() {
                self.budget.charge(weight::PART)?;
                sink(Part::Text(self.shared(text)?))?;
            }
            if is_end {
                self.budget.charge(weight::PART)?;
                sink(Part::Close)?;
                depth = depth.saturating_sub(1);
            }
        }
    }
}

/// Whether an element of unknown content can name the content of an
/// attachment.
fn is_reference(tag: &Tag<'_>) -> bool {
    let mut attributes = tag.attributes.iter();
    tag.name == VALUE && attributes.any(|attribute| attribute.name == REFERENCE)
}

/// Whether the value of an element is encrypted.
fn has_protected_value(tag: &Tag<'_>) -> Result<bool> {
    let mut attributes = tag.attributes.iter();
    let mark = attributes.find(|attribute| attribute.name == PROTECTED);
    mark.map_or(Ok(false), is_protected)
}

/// What the mark for encrypted values says.
///
/// The original takes every value but `True` for a no. Some program may have
/// meant a yes with `true`: then its user would see encrypted text in place of
/// the password, and all protected values behind it would be wrong.
fn is_protected(mark: &RawAttribute<'_>) -> Result<bool> {
    match mark.value()?.as_str() {
        "True" => Ok(true),
        "False" => Ok(false),
        _ => Err(problem(DocumentProblem::ProtectedMark)),
    }
}

/// What an attribute of a field or an attachment says about protection, or
/// `None` if it is about something else.
///
/// Documents outside a KDBX file, for example exports, have a mark with
/// another name for values that are protected but written in readable form.
fn protection(attribute: &RawAttribute<'_>) -> Result<Option<bool>> {
    if attribute.name == PROTECTED {
        return is_protected(attribute).map(Some);
    }
    if attribute.name != PROTECT_IN_MEMORY {
        return Ok(None);
    }
    Ok(match attribute.value()?.as_str() {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    })
}

/// Whether one of the attributes marks the value as protected.
fn is_marked_as_protected(tag: &Tag<'_>) -> Result<bool> {
    for attribute in &tag.attributes {
        if protection(attribute)? == Some(true) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Something in the model that can take the text of an element.
trait Slot {
    /// Whether the element has occurred before.
    fn is_filled(&self) -> bool;

    /// Takes the text. Returns `false` if it is not a value of the kind that
    /// belongs here; it is kept in that case (KDBX-05).
    fn fill<'a>(&mut self, text: Text<'a>, reader: &mut Reader<'a>) -> Result<bool>;
}

impl Slot for Option<SharedText> {
    fn is_filled(&self) -> bool {
        self.is_some()
    }

    fn fill<'a>(&mut self, text: Text<'a>, reader: &mut Reader<'a>) -> Result<bool> {
        *self = Some(reader.shared(text)?);
        Ok(true)
    }
}

impl Slot for Option<Colour> {
    fn is_filled(&self) -> bool {
        self.is_some()
    }

    fn fill<'a>(&mut self, text: Text<'a>, reader: &mut Reader<'a>) -> Result<bool> {
        *self = Some(Colour::from(reader.shared(text)?));
        Ok(true)
    }
}

impl<T: TextForm> Slot for Value<T> {
    fn is_filled(&self) -> bool {
        !self.is_absent()
    }

    fn fill<'a>(&mut self, text: Text<'a>, reader: &mut Reader<'a>) -> Result<bool> {
        if let Some(value) = T::read(text.as_str())? {
            reader.budget.charge(value.weight())?;
            *self = Value::Known(value);
            return Ok(true);
        }
        *self = Value::Unreadable(reader.shared(text)?);
        Ok(false)
    }
}

/// The names of the fields that every entry has. All entries share them, so
/// that a large database does not hold them ten thousand times.
struct Names([SharedText; 5]);

impl Default for Names {
    fn default() -> Self {
        Self(crate::model::field_name::STANDARD.map(SharedText::from))
    }
}

impl Names {
    /// The shared text for this name, if it is one of them.
    fn get(&self, name: &str) -> Option<SharedText> {
        self.0.iter().find(|own| own.expose() == name).cloned()
    }
}
