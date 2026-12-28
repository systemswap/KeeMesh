//! The hash of the outer header in the XML document of KDBX 3.1.

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{Reader, events::Event};

use crate::{
    crypto::sha256,
    error::{Damage, Error, Result},
    kdbx::{LimitKind, MAX_ELEMENT_DEPTH, check, check_tag_name},
    xml_path::XmlPath,
};

/// The element with the hash.
const PATH: &[&str] = &["KeePassFile", "Meta", "HeaderHash"];

/// Letters that the element can have besides white space. The hash needs 44 in
/// Base64. A longer text is none, and it could need hundreds of MiB.
const LONGEST: usize = 64;

/// Compares the hash in the document with the one of `header`. Returns
/// whether there is one.
///
/// KDBX 3.1 has no other protection for its outer header. Without this check
/// somebody without the key could change it: with another algorithm for the
/// protected values, for example, all passwords are decrypted to something
/// else, and the next save would make that permanent. A document without the
/// element is not refused, because some programs do not write it, but the
/// caller has to know.
///
/// The document is read with a real XML parser. A search for the name of the
/// element would also find it in a comment or in a value of the user. Base64
/// may contain white space and XML may write every character as a reference;
/// the original reads the hash in each of these forms, and refusing one would
/// refuse the whole file. If the element occurs again, every hash has to
/// match, as in the original.
///
/// # Errors
///
/// * [`Damage::HeaderHash`] if a hash does not match or is not one,
/// * [`Damage::Xml`] if the document is not XML,
/// * [`Error::LimitExceeded`] if its elements are nested too deeply or have a
///   name that is too long.
pub(super) fn matches(document: &[u8], header: &[u8]) -> Result<bool> {
    let mut reader = Reader::from_reader(document);
    let mut path = XmlPath::new(PATH);
    let mut stored = String::new();
    // The header can have hundreds of MiB and the document a million of these
    // elements, so the hash is computed only once.
    let mut expected = None;
    let mut depth: u64 = 0;
    loop {
        let position = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        check_tag_name(document.get(position..).unwrap_or_default())?;
        match reader
            .read_event()
            .map_err(|_| Error::Damaged(Damage::Xml))?
        {
            Event::Start(tag) => {
                depth = depth.saturating_add(1);
                check(LimitKind::ElementDepth, depth, MAX_ELEMENT_DEPTH)?;
                path.enter(tag.name().as_ref());
            }
            Event::End(_) => {
                if path.is_here() && !stored.is_empty() {
                    let expected = expected.get_or_insert_with(|| sha256(&[header]));
                    compare(&stored, expected)?;
                    stored.clear();
                }
                depth = depth.saturating_sub(1);
                path.leave();
            }
            Event::Text(text) if path.is_here() => push(&mut stored, text.as_ref())?,
            Event::CData(text) if path.is_here() => push(&mut stored, text.as_ref())?,
            Event::GeneralRef(name) if path.is_here() => {
                // Base64 has none of the characters with a name.
                let character = name.resolve_char_ref().ok().flatten();
                let character = character.ok_or(Error::Damaged(Damage::HeaderHash))?;
                push(&mut stored, character.encode_utf8(&mut [0; 4]))?;
            }
            Event::Eof => return Ok(expected.is_some()),
            _ => {}
        }
    }
}

/// Appends a piece of the hash without the white space in it.
fn push(stored: &mut String, piece: &str) -> Result<()> {
    for part in piece.split_ascii_whitespace() {
        if stored.len().saturating_add(part.len()) > LONGEST {
            return Err(Error::Damaged(Damage::HeaderHash));
        }
        stored.push_str(part);
    }
    Ok(())
}

fn compare(stored: &str, expected: &[u8; 32]) -> Result<()> {
    match STANDARD.decode(stored) {
        Ok(hash) if hash == expected => Ok(()),
        _ => Err(Error::Damaged(Damage::HeaderHash)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &[u8] = b"the header";

    fn document(meta: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><KeePassFile><Meta>{meta}</Meta>\
             <Root><Group><Name>x</Name></Group></Root></KeePassFile>"
        )
    }

    fn hash_in(document: &str) -> Result<bool> {
        matches(document.as_bytes(), HEADER)
    }

    #[test]
    fn right_and_wrong_hash() {
        let hash = STANDARD.encode(sha256(&[HEADER]));
        let element = format!("<Generator>a</Generator><HeaderHash>{hash}</HeaderHash>");
        assert_eq!(hash_in(&document(&element)), Ok(true));
        let spaced = format!("<HeaderHash>\r\n\t{hash}\r\n</HeaderHash>");
        assert_eq!(hash_in(&document(&spaced)), Ok(true));

        let other = STANDARD.encode(sha256(&[b"another header"]));
        let twice = hash.repeat(2);
        for wrong in [
            &other[..],
            &twice,
            "AAAA",
            "not base64!",
            &hash[1..],
            "&amp;",
            "&#0;",
        ] {
            let element = format!("<HeaderHash>{wrong}</HeaderHash>");
            assert_eq!(
                hash_in(&document(&element)),
                Err(Error::Damaged(Damage::HeaderHash)),
                "{wrong}"
            );
        }
    }

    /// All these are the same text for a reader of XML and Base64.
    #[test]
    fn other_ways_to_write_the_hash() {
        let hash = STANDARD.encode(sha256(&[HEADER]));
        let (start, end) = hash.split_at(7);
        let (first, others) = hash.split_at(1);
        let number = first.as_bytes()[0];
        for written in [
            format!("{start} {end}"),
            format!("{start}\r\n\t{end}\n"),
            format!("&#{number};{others}"),
            format!("&#x{number:x};{others}&#10;"),
            format!("<![CDATA[{start}]]>{end}"),
            format!("{start}<!-- a -->{end}"),
            format!("{}{start} {end}", " \n".repeat(10_000)),
        ] {
            let element = format!("<HeaderHash>{written}</HeaderHash>");
            assert_eq!(hash_in(&document(&element)), Ok(true), "{written}");
        }
        for middle in ["\u{a0}", "\u{85}", "\u{2003}", "&#160;", "&lt;", "&other;"] {
            let element = format!("<HeaderHash>{start}{middle}{end}</HeaderHash>");
            let expected = Err(Error::Damaged(Damage::HeaderHash));
            assert_eq!(hash_in(&document(&element)), expected, "{middle}");
        }
    }

    #[test]
    fn every_hash_has_to_match() {
        let right = STANDARD.encode(sha256(&[HEADER]));
        let wrong = STANDARD.encode(sha256(&[b"another header"]));
        let two = |a: &str, b: &str| {
            let element = |hash| format!("<HeaderHash>{hash}</HeaderHash>");
            hash_in(&document(&(element(a) + &element(b))))
        };
        assert_eq!(two(&right, &right), Ok(true));
        assert_eq!(two("", &right), Ok(true));
        for (a, b) in [(&right, &wrong), (&wrong, &right)] {
            assert_eq!(two(a, b), Err(Error::Damaged(Damage::HeaderHash)));
        }
    }

    #[test]
    fn missing_hash() {
        for meta in [
            "",
            "<HeaderHash/>",
            "<HeaderHash></HeaderHash>",
            "<HeaderHash> \r\n&#32;</HeaderHash>",
            "<A>b</A>",
        ] {
            assert_eq!(hash_in(&document(meta)), Ok(false), "{meta}");
        }
    }

    /// The name at other places is content of the user and proves nothing.
    #[test]
    fn only_the_element_itself_counts() {
        let hash = STANDARD.encode(sha256(&[HEADER]));
        for meta in [
            format!("<!-- <HeaderHash>{hash}</HeaderHash> -->"),
            format!("<A><![CDATA[<HeaderHash>{hash}</HeaderHash>]]></A>"),
            format!("<A>&lt;HeaderHash&gt;{hash}&lt;/HeaderHash&gt;</A>"),
            format!("<CustomData><HeaderHash>{hash}</HeaderHash></CustomData>"),
        ] {
            assert_eq!(hash_in(&document(&meta)), Ok(false), "{meta}");
        }
    }

    #[test]
    fn damaged_document() {
        for text in ["<KeePassFile><Meta></Wrong>", "<KeePassFile><Meta"] {
            assert_eq!(hash_in(text), Err(Error::Damaged(Damage::Xml)), "{text}");
        }
    }

    #[test]
    fn nesting_has_a_limit() {
        let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
        assert_eq!(hash_in(&nested(1024)), Ok(false));
        assert_eq!(
            hash_in(&nested(1025)),
            Err(Error::LimitExceeded {
                limit: LimitKind::ElementDepth,
                value: 1025,
                maximum: 1024,
            })
        );
        assert_eq!(hash_in(&"<a></a>".repeat(5000)), Ok(false));
    }

    #[test]
    fn names_have_a_limit() {
        let element = |len: usize| format!("<a>x<{}/></a>", "n".repeat(len));
        assert_eq!(hash_in(&element(65_536)), Ok(false));
        assert!(matches!(
            hash_in(&element(65_537)),
            Err(Error::LimitExceeded {
                limit: LimitKind::NameLength,
                maximum: 65_536,
                ..
            })
        ));
    }
}
