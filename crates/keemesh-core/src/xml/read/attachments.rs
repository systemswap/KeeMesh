//! Finds the contents of attachments.
//!
//! In KDBX 4 they are in the inner header, in KDBX 3.1 in a list in the
//! document. Both have numbers, and the attachments of the entries refer to
//! them. The content can also be written at the attachment itself.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use super::{Reader, count, is_marked_as_protected, problem, protection};
use crate::{
    error::{Damage, DocumentProblem, Error, Result},
    kdbx::{Attachment, Compression, PayloadReader},
    memory::{out_of_memory, push},
    model::{Database, Part, Unknown},
    secret::SecretBytes,
    xml::{
        Remarks, base64,
        names::{COMPRESSED, REFERENCE},
        references::{number, number_in},
        tokens::Tag,
        weight::{self, Budget},
    },
};

/// The contents by their numbers.
pub(super) struct Pool {
    contents: HashMap<u64, Attachment>,
    /// The numbers that something refers to.
    used: HashSet<u64>,
    /// Numbers that have no content yet. The list in the document can stand
    /// behind the entries, so a number that is unknown now may be explained
    /// later. Until then all attachments with this number share a content of
    /// their own, by which they are found again.
    open: HashMap<Option<u64>, Attachment>,
    /// Numbers at attachments that have a content of their own.
    contradictions: Vec<u64>,
    /// Bytes unpacked so far, and most that are allowed.
    unpacked: u64,
    maximum: u64,
}

fn empty() -> Attachment {
    Attachment::new(SecretBytes::new(), false)
}

impl Pool {
    pub(super) fn new(attachments: &[Attachment], maximum: u64) -> Result<Self> {
        let mut contents = HashMap::new();
        contents
            .try_reserve(attachments.len())
            .map_err(out_of_memory)?;
        contents.extend((0..).zip(attachments.iter().cloned()));
        Ok(Self {
            contents,
            used: HashSet::new(),
            open: HashMap::new(),
            contradictions: Vec::new(),
            unpacked: 0,
            maximum,
        })
    }

    /// Adds a content from the list in the document.
    fn add(&mut self, number: u64, content: Attachment) -> Result<()> {
        self.contents.try_reserve(1).map_err(out_of_memory)?;
        match self.contents.entry(number) {
            Entry::Vacant(place) => {
                place.insert(content);
                Ok(())
            }
            Entry::Occupied(place) if *place.get() == content => Ok(()),
            // Which of them is meant would be a guess.
            Entry::Occupied(_) => Err(problem(DocumentProblem::Attachment)),
        }
    }

    /// The content for a number. `own` is what the attachment itself
    /// contains, which is normally nothing.
    fn find(
        &mut self,
        number: Option<u64>,
        own: Attachment,
        budget: &mut Budget,
    ) -> Result<Attachment> {
        let has_own = !own.data().is_empty();
        if let Some(number) = number {
            if let Some(content) = self.contents.get(&number) {
                if has_own {
                    return Err(problem(DocumentProblem::Attachment));
                }
                self.used.try_reserve(1).map_err(out_of_memory)?;
                self.used.insert(number);
                return Ok(content.clone());
            }
            if has_own {
                push(&mut self.contradictions, number)?;
            }
        }
        if has_own {
            return Ok(own);
        }
        self.open.try_reserve(1).map_err(out_of_memory)?;
        Ok(match self.open.entry(number) {
            Entry::Occupied(place) => place.get().clone(),
            Entry::Vacant(place) => {
                budget.charge(weight::CONTENT)?;
                place.insert(empty()).clone()
            }
        })
    }

    /// Puts the contents in the place of their numbers in unknown content. A
    /// number that leads nowhere stays a number.
    pub(super) fn resolve(&mut self, unknown: &mut Unknown) -> Result<()> {
        let parts = unknown.content_mut();
        for index in 0..parts.len() {
            let Some(number) = parts.get(index..).and_then(number_in) else {
                continue;
            };
            let Some(content) = self.contents.get(&number) else {
                continue;
            };
            self.used.try_reserve(1).map_err(out_of_memory)?;
            self.used.insert(number);
            match parts.get_mut(index) {
                Some(Part::Protected {
                    attributes,
                    content: kept,
                    ..
                }) => {
                    attributes.remove(REFERENCE);
                    *kept = Some(content.clone());
                }
                Some(part) => {
                    if let Part::Open { attributes, .. } = part {
                        let mut attributes = core::mem::take(attributes);
                        attributes.remove(REFERENCE);
                        *part = Part::Reference {
                            attributes,
                            content: content.clone(),
                        };
                    }
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Looks up the numbers that had no content when they were read. An
    /// attachment whose number leads nowhere is kept without content.
    pub(super) fn settle(&mut self, database: &mut Database, remarks: &mut Remarks) -> Result<()> {
        let mut contradictions = self.contradictions.iter();
        if contradictions.any(|number| self.contents.contains_key(number)) {
            return Err(problem(DocumentProblem::Attachment));
        }
        let mut found: HashMap<usize, Option<Attachment>> = HashMap::new();
        found.try_reserve(self.open.len()).map_err(out_of_memory)?;
        self.used
            .try_reserve(self.open.len())
            .map_err(out_of_memory)?;
        for (number, placeholder) in &self.open {
            let content = number.and_then(|number| self.contents.get(&number));
            if let (Some(number), Some(_)) = (number, content) {
                self.used.insert(*number);
            }
            found.insert(placeholder.address(), content.cloned());
        }
        if !found.is_empty() {
            database.change_versions(|version| {
                for file in &mut version.attachments {
                    match found.get(&file.content.address()) {
                        Some(Some(content)) => file.content = content.clone(),
                        Some(None) => count(&mut remarks.attachments_without_content),
                        None => {}
                    }
                }
            });
        }
        let unused = self.contents.len().saturating_sub(self.used.len());
        remarks.unused_attachments = u64::try_from(unused).unwrap_or(u64::MAX);
        Ok(())
    }
}

impl<'a> Reader<'a> {
    /// Reads the list of contents. It has no place in the files that this
    /// program writes, so what else stands in it is lost with the next save and
    /// must not be counted among the content that is kept.
    pub(super) fn binaries(&mut self, tag: &Tag<'a>) -> Result<()> {
        let kept = self.remarks.unknown_content;
        let mut unknown = Unknown::default();
        self.keep_attributes(tag, &mut unknown)?;
        while let Some(child) = self.child(&mut unknown)? {
            if child.name != "Binary" {
                self.pass_over(child)?;
                continue;
            }
            let id = child
                .attributes
                .iter()
                .find(|attribute| attribute.name == "ID");
            let id = id.ok_or(problem(DocumentProblem::Incomplete))?.value()?;
            let id = number(id.as_str()).ok_or(problem(DocumentProblem::Attachment))?;
            for attribute in &child.attributes {
                let is_known = matches!(attribute.name, "ID" | COMPRESSED);
                if !is_known && protection(attribute)?.is_none() {
                    count(&mut self.remarks.content_without_place);
                }
            }
            let content = self.embedded(&child)?;
            self.charge_content(&content)?;
            self.pool.add(id, content)?;
        }
        let lost = self.remarks.unknown_content.saturating_sub(kept);
        self.remarks.unknown_content = kept;
        let without_place = &mut self.remarks.content_without_place;
        *without_place = without_place.saturating_add(lost);
        Ok(())
    }

    /// The content of an attachment of an entry.
    pub(super) fn attachment_value(
        &mut self,
        tag: &Tag<'a>,
        is_repeated: bool,
        unknown: &mut Unknown,
    ) -> Result<Attachment> {
        self.value_attributes(tag, is_repeated, unknown, |attribute| {
            Ok(
                matches!(attribute.name, REFERENCE | COMPRESSED)
                    || protection(attribute)?.is_some(),
            )
        })?;
        let mut attributes = tag.attributes.iter();
        let reference = attributes.find(|attribute| attribute.name == REFERENCE);
        let own = self.embedded(tag)?;
        match reference {
            Some(reference) => {
                let number = number(reference.value()?.as_str());
                if !own.data().is_empty() {
                    self.charge_content(&own)?;
                }
                self.pool.find(number, own, &mut self.budget)
            }
            None => {
                self.charge_content(&own)?;
                Ok(own)
            }
        }
    }

    /// The contents of KDBX 4 are in the memory before the document is read.
    /// Those in the document come on top of it.
    fn charge_content(&mut self, content: &Attachment) -> Result<()> {
        self.budget.charge(weight::CONTENT)?;
        self.budget.charge(weight::bytes(content.data().expose()))
    }

    /// The content that is written in the element itself.
    fn embedded(&mut self, tag: &Tag<'a>) -> Result<Attachment> {
        let is_protected = is_marked_as_protected(tag)?;
        let mut attributes = tag.attributes.iter();
        let compressed = attributes.find(|attribute| attribute.name == COMPRESSED);
        let is_compressed = match compressed {
            None => false,
            Some(mark) => match mark.value()?.as_str() {
                "True" => true,
                "False" => false,
                _ => return Err(problem(DocumentProblem::Attachment)),
            },
        };
        let data = if super::has_protected_value(tag)? {
            self.protected_bytes()?
        } else {
            let text = self.plain_text()?;
            base64::decode(text.as_str())?.ok_or(problem(DocumentProblem::Attachment))?
        };
        let data = if is_compressed && !data.is_empty() {
            self.unpack(&data)?
        } else {
            data
        };
        Ok(Attachment::new(data, is_protected))
    }

    /// Unpacks a content. The limit for the payload holds for all contents
    /// of the document together, because each of them can be a bomb.
    fn unpack(&mut self, data: &SecretBytes) -> Result<SecretBytes> {
        let reader = PayloadReader::new(Compression::GZip, data.expose(), self.pool.maximum);
        let mut reader = reader.continuing(self.pool.unpacked).asking(self.control);
        let content = reader.rest().map_err(|error| match error {
            Error::Damaged(Damage::Compression) => problem(DocumentProblem::Attachment),
            other => other,
        })?;
        self.pool.unpacked = reader.unpacked();
        Ok(content)
    }
}
