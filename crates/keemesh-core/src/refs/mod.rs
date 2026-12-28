//! References from one field to another (KDBX-16).
//!
//! A text can contain references of the form `{REF:W@S:text}`. `W` names the
//! wanted field, `S` the field in which the text is searched: `T` is the
//! title, `U` the user name, `A` the address, `P` the password, `N` the notes
//! and `I` the identifier in hexadecimal digits. `S` can also be `O` for all
//! further fields. Upper and lower case make no difference.
//!
//! The target is the first entry in the order of the tree that the text
//! finds, by the rules of [`crate::search::Query`]: a part of the value is
//! enough, and white space separates terms. Groups for which searching is
//! switched off are searched as well. Programs that create references use the
//! complete identifier, so that there is only one target.
//!
//! What is inserted can contain references again. A file from somebody else
//! can be made so that this never ends, or so that the text doubles with each
//! step. Therefore the depth, the number, the length of the result and the
//! work for finding the targets have limits. A reference that cannot be
//! resolved stays in the text as it is.
//!
//! Other placeholders, for example `{USERNAME}`, are ordinary text and are
//! never executed.

use core::ops::Range;

use crate::{
    error::Result,
    memory::push,
    model::{Database, Entry, field_name},
    search::{Query, Scan},
    secret::{SecretBytes, SecretText},
};

/// How deep references can be nested: a value with a reference that was
/// inserted by a reference, and so on.
pub const MAX_LEVELS: usize = 10;

/// Most references that are looked up for one text, whether or not they are
/// found.
pub const MAX_LOOKUPS: usize = 100;

/// Longest text in bytes that inserting can lead to.
pub const MAX_LENGTH: usize = 1 << 20;

/// Bytes that are compared for one text at most. An ordinary lookup compares
/// 32 bytes for every entry, so this is far beyond any real use; it stops a
/// file with huge notes in which something is searched again and again.
const MAX_WORK: usize = 64 << 20;

/// How much of this work it is to take a byte of the searched text apart. Every
/// word needs memory of its own, a hundred times as much as its text, so this
/// also limits the memory for the words of all references together.
const WORK_OF_A_BYTE: usize = 256;

const START: &str = "{REF:";

/// A text with its references resolved.
#[derive(Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The text.
    pub text: SecretText,
    /// Whether something protected was inserted, or the text was protected
    /// from the beginning. The whole text has to be treated as protected
    /// then.
    pub is_protected: bool,
    /// The references that are still in the text, in their order.
    pub unresolved: Vec<Unresolved>,
}

/// A reference that could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// Where it stands in [`Resolved::text`], in bytes.
    pub range: Range<usize>,
    /// Why it could not be resolved.
    pub reason: Reason,
}

/// Why a reference could not be resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// It names no field that exists, or no text to search for.
    Malformed,
    /// No entry is found by it.
    NoTarget,
    /// It leads back to a field that is being resolved already.
    Loop,
    /// It is nested more than [`MAX_LEVELS`] deep.
    TooDeep,
    /// The text has more references than are looked up, or finding their
    /// targets takes too long.
    TooMany,
    /// The text would become longer than [`MAX_LENGTH`].
    TooLong,
}

/// Resolves the references in a field of an entry, for showing or copying
/// it. The text is empty if there is no such field.
///
/// The entry must be one of the database. For an earlier version of an entry
/// use [`resolve_text`]: references lead to the current versions.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn resolve_field(database: &Database, entry: &Entry, name: &str) -> Result<Resolved> {
    let Some(field) = entry.current.field(name) else {
        return resolve_text(database, "");
    };
    let mut resolver = Resolver::new(database);
    resolver.is_protected = is_protected(database, entry, name);
    let start = Wanted::ALL.into_iter().find(|wanted| wanted.name() == name);
    if let Some(wanted) = start {
        push(&mut resolver.open, (entry, wanted))?;
    }
    resolver.resolve(field.value.expose())
}

/// Resolves the references in a text that belongs to no field, or not to the
/// current version of an entry. Whether the text itself is protected is up to
/// the caller.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn resolve_text(database: &Database, text: &str) -> Result<Resolved> {
    Resolver::new(database).resolve(text)
}

/// Whether a text contains a complete reference, right or wrong.
#[must_use]
pub fn has_references(text: &str) -> bool {
    Parts::new(text).any(|part| matches!(part, Part::Reference(_)))
}

/// Whether the value of a field is protected. A password always is, also in a
/// file that does not mark it.
fn is_protected(database: &Database, entry: &Entry, name: &str) -> bool {
    let field = entry.current.field(name);
    name == field_name::PASSWORD || field.is_some_and(|field| database.is_protected(field))
}

/// The identifier of an entry in the form in which programs write it into
/// references.
fn hexadecimal(entry: &Entry) -> String {
    let mut digits = String::with_capacity(32);
    for byte in entry.uuid().as_bytes() {
        for digit in [byte >> 4, byte & 15] {
            let digit = char::from_digit(digit.into(), 16).unwrap_or_default();
            digits.push(digit.to_ascii_uppercase());
        }
    }
    digits
}

/// The field that a reference asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Title,
    UserName,
    Address,
    Password,
    Notes,
    Uuid,
}

impl Wanted {
    const ALL: [Self; 6] = [
        Self::Title,
        Self::UserName,
        Self::Address,
        Self::Password,
        Self::Notes,
        Self::Uuid,
    ];

    fn from_letter(letter: char) -> Option<Self> {
        match letter.to_ascii_uppercase() {
            'T' => Some(Self::Title),
            'U' => Some(Self::UserName),
            'A' => Some(Self::Address),
            'P' => Some(Self::Password),
            'N' => Some(Self::Notes),
            'I' => Some(Self::Uuid),
            _ => None,
        }
    }

    /// The name of the field. The identifier is not a field and has none.
    fn name(self) -> &'static str {
        match self {
            Self::Title => field_name::TITLE,
            Self::UserName => field_name::USER_NAME,
            Self::Address => field_name::URL,
            Self::Password => field_name::PASSWORD,
            Self::Notes => field_name::NOTES,
            Self::Uuid => "",
        }
    }
}

/// Where a reference searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Searched {
    Field(Wanted),
    /// All fields that are not standard fields.
    Others,
}

/// A reference that is taken apart.
#[derive(Clone, Copy)]
struct Reference<'a> {
    wanted: Wanted,
    searched: Searched,
    text: &'a str,
}

impl<'a> Reference<'a> {
    /// Takes the part between `{REF:` and `}` apart.
    fn parse(inner: &'a str) -> Option<Self> {
        let mut characters = inner.chars();
        let wanted = Wanted::from_letter(characters.next()?)?;
        if characters.next() != Some('@') {
            return None;
        }
        let searched = match characters.next()? {
            'O' | 'o' => Searched::Others,
            letter => Searched::Field(Wanted::from_letter(letter)?),
        };
        if characters.next() != Some(':') {
            return None;
        }
        Some(Self {
            wanted,
            searched,
            text: characters.as_str(),
        })
    }
}

/// The parts of a text.
enum Part<'a> {
    Text(&'a str),
    /// From the opening to the closing brace.
    Reference(&'a str),
}

/// Takes a text apart into references and what is between them. A reference
/// ends at the first closing brace.
///
/// The time grows with the length of the text only, also for a text that
/// consists of nothing but beginnings.
struct Parts<'a> {
    rest: &'a str,
}

impl<'a> Parts<'a> {
    fn new(rest: &'a str) -> Self {
        Self { rest }
    }

    /// Where the next reference begins and ends.
    fn next_reference(&self) -> Option<Range<usize>> {
        let starts = self.rest.match_indices('{').map(|(start, _)| start);
        let mut starts = starts.filter(|start| {
            let end = start.saturating_add(START.len());
            let head = self.rest.get(*start..end);
            head.is_some_and(|head| head.eq_ignore_ascii_case(START))
        });
        let start = starts.next()?;
        let length = self.rest.get(start..)?.find('}')?;
        Some(start..start.checked_add(length)?.checked_add(1)?)
    }
}

impl<'a> Iterator for Parts<'a> {
    type Item = Part<'a>;

    fn next(&mut self) -> Option<Part<'a>> {
        if self.rest.is_empty() {
            return None;
        }
        // Without a closing brace there is no reference in the whole rest.
        let next = self
            .next_reference()
            .unwrap_or(self.rest.len()..self.rest.len());
        let (end, is_reference) = match next.start {
            0 => (next.end, true),
            start => (start, false),
        };
        let (part, rest) = self.rest.split_at_checked(end)?;
        self.rest = rest;
        Some(if is_reference {
            Part::Reference(part)
        } else {
            Part::Text(part)
        })
    }
}

/// A lookup that was done before: where, for what, and what was found.
type Lookup<'a> = (Searched, &'a str, Option<&'a Entry>);

struct Resolver<'a> {
    database: &'a Database,
    text: SecretBytes,
    is_protected: bool,
    unresolved: Vec<Unresolved>,
    /// The fields that are being resolved, the outermost first.
    open: Vec<(&'a Entry, Wanted)>,
    /// How deep the text at hand is nested.
    level: usize,
    /// Length of the text when everything that is known now is inserted.
    planned: usize,
    lookups: Vec<Lookup<'a>>,
    count: usize,
    work: usize,
}

impl<'a> Resolver<'a> {
    fn new(database: &'a Database) -> Self {
        Self {
            database,
            text: SecretBytes::new(),
            is_protected: false,
            unresolved: Vec::new(),
            open: Vec::new(),
            level: 0,
            planned: 0,
            lookups: Vec::new(),
            count: 0,
            work: 0,
        }
    }

    fn resolve(mut self, text: &'a str) -> Result<Resolved> {
        self.planned = text.len();
        self.insert(text)?;
        Ok(Resolved {
            text: SecretText::from_utf8(self.text).unwrap_or_default(),
            is_protected: self.is_protected,
            unresolved: self.unresolved,
        })
    }

    /// Appends a text with its references resolved. It calls itself at most
    /// [`MAX_LEVELS`] times.
    fn insert(&mut self, text: &'a str) -> Result<()> {
        for part in Parts::new(text) {
            match part {
                Part::Text(text) => self.text.extend(text.as_bytes())?,
                Part::Reference(reference) => {
                    if let Some(reason) = self.follow(reference)? {
                        let start = self.text.len();
                        self.text.extend(reference.as_bytes())?;
                        let range = start..self.text.len();
                        push(&mut self.unresolved, Unresolved { range, reason })?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Appends what a reference leads to, or says why that is not possible.
    fn follow(&mut self, written: &'a str) -> Result<Option<Reason>> {
        let inner = written
            .get(START.len()..)
            .and_then(|rest| rest.strip_suffix('}'));
        let Some(reference) = inner.and_then(Reference::parse) else {
            return Ok(Some(Reason::Malformed));
        };
        if self.level >= MAX_LEVELS {
            return Ok(Some(Reason::TooDeep));
        }
        let entry = match self.find(&reference)? {
            Ok(entry) => entry,
            Err(reason) => return Ok(Some(reason)),
        };
        let wanted = reference.wanted;
        let is_open =
            |(open, field): &(&Entry, Wanted)| core::ptr::eq(*open, entry) && *field == wanted;
        if self.open.iter().any(is_open) {
            return Ok(Some(Reason::Loop));
        }
        if wanted == Wanted::Uuid {
            let digits = hexadecimal(entry);
            if !self.has_room(written, &digits) {
                return Ok(Some(Reason::TooLong));
            }
            self.text.extend(digits.as_bytes())?;
            return Ok(None);
        }

        let value = entry.current.text(wanted.name());
        if !self.has_room(written, value) {
            return Ok(Some(Reason::TooLong));
        }
        self.is_protected |= is_protected(self.database, entry, wanted.name());
        push(&mut self.open, (entry, wanted))?;
        self.level = self.level.saturating_add(1);
        self.insert(value)?;
        self.level = self.level.saturating_sub(1);
        self.open.pop();
        Ok(None)
    }

    /// Whether a value fits into the text in place of a reference. If so, the
    /// planned length counts it already.
    fn has_room(&mut self, written: &str, value: &str) -> bool {
        let planned = self.planned.saturating_sub(written.len());
        let planned = planned.saturating_add(value.len());
        // A text that was too long before may still become shorter.
        let has_room = planned <= MAX_LENGTH.max(self.planned);
        if has_room {
            self.planned = planned;
        }
        has_room
    }

    /// The entry that a reference leads to.
    fn find(
        &mut self,
        reference: &Reference<'a>,
    ) -> Result<core::result::Result<&'a Entry, Reason>> {
        let Reference { searched, text, .. } = *reference;
        if self.count >= MAX_LOOKUPS || self.work > MAX_WORK {
            return Ok(Err(Reason::TooMany));
        }
        self.count = self.count.saturating_add(1);
        let is_same = |lookup: &&Lookup<'_>| lookup.0 == searched && lookup.1 == text;
        if let Some((_, _, found)) = self.lookups.iter().find(is_same) {
            return Ok(found.ok_or(Reason::NoTarget));
        }

        let cost = text.len().saturating_mul(WORK_OF_A_BYTE);
        self.work = self.work.saturating_add(cost);
        if self.work > MAX_WORK {
            return Ok(Err(Reason::TooMany));
        }
        let query = Query::parse(text)?;
        if query.is_empty() {
            return Ok(Err(Reason::Malformed));
        }
        let mut found = None;
        let mut texts = Scan::new(&query);
        for entry in self.database.entries() {
            texts.clear();
            // A text of hundreds of MiB is not folded to its end if that is
            // more than is left to do.
            let left = MAX_WORK.saturating_sub(self.work);
            texts.limit_to(left.checked_div(query.len()).unwrap_or(left));
            match searched {
                Searched::Field(Wanted::Uuid) => texts.add(&hexadecimal(entry))?,
                Searched::Field(field) => texts.add(entry.current.text(field.name()))?,
                Searched::Others => texts.add_further_fields(&entry.current)?,
            }
            // Every term can lead to a comparison with the whole text.
            let cost = texts.len().saturating_add(1);
            self.work = self.work.saturating_add(cost.saturating_mul(query.len()));
            if self.work > MAX_WORK {
                return Ok(Err(Reason::TooMany));
            }
            if texts.is_match() {
                found = Some(entry);
                break;
            }
        }
        push(&mut self.lookups, (searched, text, found))?;
        Ok(found.ok_or(Reason::NoTarget))
    }
}

#[cfg(test)]
mod tests;
