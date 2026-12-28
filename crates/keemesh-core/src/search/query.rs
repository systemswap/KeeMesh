//! What is searched for.

use super::{fold::fold_into, scan::Scan};
use crate::{
    error::Result,
    memory::push,
    secret::{SecretBytes, SecretText},
};

/// A search text, taken apart into its terms.
///
/// The terms are separated by white space. Quotation marks keep a term
/// together and do not belong to it themselves. A minus in front of a term
/// excludes what contains it; a minus alone is an ordinary term. Upper and
/// lower case and accents make no difference.
#[derive(Debug)]
pub struct Query {
    pub(super) wanted: Vec<SecretText>,
    pub(super) excluded: Vec<SecretText>,
}

impl Query {
    /// Takes a search text apart.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn parse(text: &str) -> Result<Self> {
        let mut query = Self {
            wanted: Vec::new(),
            excluded: Vec::new(),
        };
        let mut term = SecretBytes::new();
        let mut is_quoted = false;
        let mut bytes = [0; 4];
        for character in text.chars() {
            match character {
                '"' => is_quoted = !is_quoted,
                ' ' | '\t' | '\r' | '\n' if !is_quoted => query.add(&mut term)?,
                other => term.extend(other.encode_utf8(&mut bytes).as_bytes())?,
            }
        }
        query.add(&mut term)?;
        for terms in [&mut query.wanted, &mut query.excluded] {
            terms.sort_unstable_by(|a, b| a.expose().cmp(b.expose()));
            terms.dedup();
        }
        Ok(query)
    }

    /// Adds a term and empties the buffer for the next one.
    fn add(&mut self, term: &mut SecretBytes) -> Result<()> {
        let term = core::mem::take(term);
        let Some(term) = SecretText::from_utf8(term) else {
            return Ok(());
        };
        let (terms, text) = match term.expose().strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (&mut self.excluded, rest),
            _ => (&mut self.wanted, term.expose()),
        };
        let mut folded = SecretBytes::new();
        fold_into(&mut folded, text)?;
        // Nothing is left of a term that consists of accents only. It would
        // be contained in every text.
        match SecretText::from_utf8(folded) {
            Some(folded) if !folded.is_empty() => push(terms, folded),
            _ => Ok(()),
        }
    }

    /// Whether a single text has what the query asks for, for lists that are no
    /// part of a search in the database. Every text has it if the query is
    /// empty.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn fits(&self, text: &str) -> Result<bool> {
        let mut scan = Scan::new(self);
        scan.add(text)?;
        Ok(scan.is_match())
    }

    /// Whether there is nothing to search for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty() && self.excluded.is_empty()
    }

    /// Number of terms.
    pub(crate) fn len(&self) -> usize {
        self.wanted.len().saturating_add(self.excluded.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> (Vec<String>, Vec<String>) {
        let query = Query::parse(text).unwrap();
        let texts = |terms: &[SecretText]| {
            let texts = terms.iter().map(|term| term.expose().to_owned());
            texts.collect()
        };
        (texts(&query.wanted), texts(&query.excluded))
    }

    #[test]
    fn terms_and_quotation_marks() {
        for (text, wanted, excluded) in [
            ("", &[][..], &[][..]),
            (" \t\r\n ", &[], &[]),
            ("one", &["one"], &[]),
            (" Two\tone\r\nthree ", &["one", "three", "two"], &[]),
            ("\"two words\" x", &["two words", "x"], &[]),
            ("a\"b c\"d", &["ab cd"], &[]),
            ("\"not closed x", &["not closed x"], &[]),
            ("\"\" a \"\"", &["a"], &[]),
            ("a A á", &["a"], &[]),
            ("a -b", &["a"], &["b"]),
            ("-\"b c\" \"-d e\"", &[], &["b c", "d e"]),
            ("- a", &["-", "a"], &[]),
            ("--a", &[], &["-a"]),
            ("a-b", &["a-b"], &[]),
            ("\u{301} \u{200B} -\u{301}", &[], &[]),
        ] {
            let (found, without) = terms(text);
            assert_eq!(found, wanted, "{text:?}");
            assert_eq!(without, excluded, "{text:?}");
            let query = Query::parse(text).unwrap();
            assert_eq!(query.is_empty(), wanted.is_empty() && excluded.is_empty());
            assert_eq!(query.len(), wanted.len() + excluded.len());
        }
    }

    #[test]
    fn all_terms_must_match_and_no_excluded_one() {
        for (query, text, expected) in [
            ("one two", "two and one", true),
            ("one two", "one", false),
            ("on", "one", true),
            ("one -two", "one", true),
            ("one -two", "one two", false),
            ("-two", "one", true),
            ("\"one two\"", "one two", true),
            ("\"one two\"", "one  two", false),
            ("STRASSE", "Hauptstraße", true),
            ("", "anything", true),
        ] {
            let terms = Query::parse(query).unwrap();
            assert_eq!(terms.fits(text), Ok(expected), "{query} {text}");
        }
    }

    #[test]
    fn a_query_is_not_in_the_debug_output() {
        let output = format!("{:?}", Query::parse("shop -anna").unwrap());
        assert!(
            !output.contains("shop") && !output.contains("anna"),
            "{output}"
        );
    }
}
