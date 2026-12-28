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
/// element would also find it in a comment or in a value of the user.
///
/// # Errors
///
/// * [`Damage::HeaderHash`] if the hash does not match or is not one,
/// * [`Damage::Xml`] if the document cannot be read up to the element,
/// * [`Error::LimitExceeded`] if the elements up to there are nested too
///   deeply or have a name that is too long.
pub(super) fn matches(document: &[u8], header: &[u8]) -> Result<bool> {
    let mut reader = Reader::from_reader(document);
    let mut path = XmlPath::new(PATH);
    let mut stored = String::new();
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
                    break;
                }
                depth = depth.saturating_sub(1);
                path.leave();
            }
            Event::Text(text) if path.is_here() => stored.push_str(text.as_ref().trim()),
            Event::CData(text) if path.is_here() => stored.push_str(text.as_ref().trim()),
            // Base64 never needs one.
            Event::GeneralRef(_) if path.is_here() => {
                return Err(Error::Damaged(Damage::HeaderHash));
            }
            Event::Eof => return Ok(false),
            _ => {}
        }
    }
    match STANDARD.decode(stored) {
        Ok(hash) if hash == sha256(&[header]) => Ok(true),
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
        for wrong in [&other[..], "AAAA", "not base64!", &hash[1..], "&amp;"] {
            let element = format!("<HeaderHash>{wrong}</HeaderHash>");
            assert_eq!(
                hash_in(&document(&element)),
                Err(Error::Damaged(Damage::HeaderHash)),
                "{wrong}"
            );
        }
    }

    #[test]
    fn missing_hash() {
        for meta in ["", "<HeaderHash/>", "<HeaderHash></HeaderHash>", "<A>b</A>"] {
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
