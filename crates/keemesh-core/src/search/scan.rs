//! Looks for the terms of a query in texts of any length.
//!
//! A text can become much longer when it is folded: one sign of three bytes
//! becomes eighteen letters. A small file can hold hundreds of MiB of such a
//! text, and with all of it folded at once a search would need gigabytes.
//! A text is therefore folded and looked through piece by piece (KDBX-07).

use super::{fold::fold_into, query::Query};
use crate::{
    error::Result,
    memory::push,
    model::{EntryVersion, Field, Group, field_name},
    secret::{SecretBytes, SecretText},
    totp,
};

/// Ends every text, so that no term is found across the border of two. No text
/// of a file can contain it.
const BORDER: &[u8] = b"\0";

/// Bytes of a text that are folded at once. The folded form is at most a
/// dozen times as long.
const PIECE: usize = 1 << 14;

/// Folded bytes that are kept before they are looked through. The texts of
/// nearly all entries stay below, so that they are looked through once.
const FULL: usize = 1 << 16;

/// The folded texts of a group or an entry, as far as they are not looked
/// through yet, and which terms were found in the rest.
///
/// The buffer is used again for the next one, and what it held is
/// overwritten: titles and notes are nothing that should stay in memory.
pub(crate) struct Scan<'q> {
    query: &'q Query,
    buffer: SecretBytes,
    /// For the wanted terms and then the excluded ones: found in a part that
    /// is not in the buffer any more. Empty as long as there is none.
    found: Vec<bool>,
    /// Bytes that have to stay in the buffer: a term can begin at its end.
    overlap: usize,
    folded: usize,
    limit: usize,
}

impl<'q> Scan<'q> {
    pub(crate) fn new(query: &'q Query) -> Self {
        let terms = query.wanted.iter().chain(&query.excluded);
        let longest = terms.map(|term| term.expose().len()).max().unwrap_or(0);
        Self {
            query,
            buffer: SecretBytes::new(),
            found: Vec::new(),
            overlap: longest.saturating_sub(1),
            folded: 0,
            limit: usize::MAX,
        }
    }

    /// Takes texts only until their folded length is larger than `limit`.
    /// Whoever sets it has to look at [`Scan::len`]: nothing is known about
    /// what was not taken any more.
    pub(crate) fn limit_to(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Forgets the texts.
    pub(crate) fn clear(&mut self) {
        self.buffer.truncate(0);
        self.found.clear();
        self.folded = 0;
    }

    /// Adds a text.
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        let mut rest = text;
        while !rest.is_empty() && self.folded <= self.limit {
            let (piece, behind) = rest
                .split_at_checked(rest.floor_char_boundary(PIECE))
                .unwrap_or((rest, ""));
            rest = behind;
            let before = self.buffer.len();
            fold_into(&mut self.buffer, piece)?;
            if rest.is_empty() {
                self.buffer.extend(BORDER)?;
            }
            let new = self.buffer.len().saturating_sub(before);
            self.folded = self.folded.saturating_add(new);
            if self.buffer.len() >= FULL.max(self.overlap.saturating_mul(2)) {
                self.look_through()?;
            }
        }
        Ok(())
    }

    /// Adds all fields that are not standard fields, protected or not.
    pub(crate) fn add_further_fields(&mut self, version: &EntryVersion) -> Result<()> {
        let is_further = |field: &&Field| !field_name::STANDARD.contains(&field.name.expose());
        let mut fields = version.fields.iter().filter(is_further);
        fields.try_for_each(|field| self.add(field.value.expose()))
    }

    pub(super) fn add_group(&mut self, group: &Group) -> Result<()> {
        self.add(group.name())?;
        self.add(group.notes.as_ref().map_or("", |notes| notes.expose()))
    }

    pub(super) fn add_entry(&mut self, version: &EntryVersion) -> Result<()> {
        for field in &version.fields {
            let name = field.name.expose();
            let is_searched = if field_name::STANDARD.contains(&name) {
                name != field_name::PASSWORD
            } else {
                !field.protected && !totp::is_secret_field(name)
            };
            if is_searched {
                self.add(field.value.expose())?;
            }
        }
        version.tag_texts().try_for_each(|tag| self.add(tag))
    }

    /// Length of the folded texts in bytes.
    pub(crate) fn len(&self) -> usize {
        self.folded
    }

    /// Whether the texts contain what the query asks for.
    pub(crate) fn is_match(&self) -> bool {
        let rest = self.rest();
        let mut wanted = 0..self.query.wanted.len();
        wanted.all(|index| self.has_wanted(index, rest)) && !self.has_excluded(rest)
    }

    /// What is not looked through yet, for the two functions below. Looking
    /// at it once saves time for queries with several terms.
    pub(super) fn rest(&self) -> &str {
        // The parts are texts, so all of them together are one.
        core::str::from_utf8(self.buffer.expose()).unwrap_or_default()
    }

    /// Whether the texts contain the wanted term with this number.
    pub(super) fn has_wanted(&self, index: usize, rest: &str) -> bool {
        let term = self.query.wanted.get(index);
        self.is_found(index) || term.is_some_and(|term| rest.contains(term.expose()))
    }

    /// Whether the texts contain one of the excluded terms.
    pub(super) fn has_excluded(&self, rest: &str) -> bool {
        let first = self.query.wanted.len();
        let mut terms = self.query.excluded.iter().zip(first..);
        terms.any(|(term, index)| self.is_found(index) || rest.contains(term.expose()))
    }

    fn is_found(&self, index: usize) -> bool {
        self.found.get(index).copied().unwrap_or(false)
    }

    /// Looks for the terms in the buffer and keeps only its end.
    fn look_through(&mut self) -> Result<()> {
        let terms = || self.query.wanted.iter().chain(&self.query.excluded);
        if self.found.is_empty() {
            for _ in terms() {
                push(&mut self.found, false)?;
            }
        }
        let text = core::str::from_utf8(self.buffer.expose()).unwrap_or_default();
        let contains = |term: &SecretText| text.contains(term.expose());
        for (term, found) in terms().zip(&mut self.found) {
            *found = *found || contains(term);
        }
        let start = text.floor_char_boundary(text.len().saturating_sub(self.overlap));
        let kept = text.len().saturating_sub(start);
        self.buffer.expose_mut().copy_within(start.., 0);
        self.buffer.truncate(kept);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_match(query: &str, texts: &[&str]) -> bool {
        let query = Query::parse(query).unwrap();
        let mut scan = Scan::new(&query);
        for text in texts {
            scan.add(text).unwrap();
        }
        scan.is_match()
    }

    /// Every place around the ends of the pieces, with letters of different
    /// lengths in front.
    #[test]
    fn a_term_is_found_wherever_it_stands() {
        for (filler, count) in [("a", 1), ("\u{e4}", 1), ("\u{4e00}", 3), ("\u{fdfa}", 33)] {
            for end in [PIECE, 2 * PIECE, FULL, FULL + PIECE, 3 * FULL] {
                let end = end / if count == 33 { 3 } else { filler.len() };
                for place in end.saturating_sub(12)..end + 4 {
                    let text = format!("{}n\u{e9}edle{}", filler.repeat(place), "b".repeat(20));
                    assert!(is_match("needle", &[&text]), "{filler} {place}");
                    assert!(is_match("needle \"bbb\"", &[&text]), "{filler} {place}");
                    assert!(!is_match("needles", &[&text]), "{filler} {place}");
                    assert!(!is_match("b -needle", &[&text]), "{filler} {place}");
                }
            }
        }
    }

    #[test]
    fn terms_of_different_parts_count_together() {
        let long = "x".repeat(3 * FULL);
        assert!(is_match("first last", &["first", &long, "last"]));
        assert!(!is_match("first last", &["first", &long]));
        assert!(!is_match("\"first last\"", &["first", "last"]));
        assert!(!is_match("last -first", &["first", &long, "last"]));
        let mut half = "x".repeat(FULL - 4);
        half.push_str("need");
        assert!(!is_match("needle", &[&half, "le"]));
    }

    #[test]
    fn a_term_can_be_longer_than_the_buffer() {
        let long = "long ".repeat(FULL);
        let query = format!("\"{long}end\"");
        assert!(is_match(&query, &[&format!("a {long}end b")]));
        assert!(!is_match(&query, &[&format!("a {long}")]));
    }

    #[test]
    fn little_is_kept() {
        let query = Query::parse("needle").unwrap();
        let mut scan = Scan::new(&query);
        // Folded, this has eleven times as many bytes.
        scan.add(&"\u{fdfa}".repeat(1 << 18)).unwrap();
        assert!(scan.len() > 8 << 20);
        assert!(scan.buffer.len() < FULL);
        scan.clear();
        assert_eq!((scan.len(), scan.is_match()), (0, false));
        scan.add("needle").unwrap();
        assert!(scan.is_match());
    }

    #[test]
    fn a_limit_ends_the_work_early() {
        let query = Query::parse("needle").unwrap();
        let mut scan = Scan::new(&query);
        scan.limit_to(1 << 20);
        scan.add(&"a".repeat(100 << 20)).unwrap();
        assert!(scan.len() > 1 << 20 && scan.len() < 2 << 20);
    }
}
