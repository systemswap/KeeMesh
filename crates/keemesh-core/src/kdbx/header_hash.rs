//! The hash of the outer header in the XML document of KDBX 3.1.

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{Reader, events::Event};

use crate::{
    crypto::sha256,
    error::{Damage, Error, Result},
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
/// [`Damage::HeaderHash`] if the hash does not match or is not one, and
/// [`Damage::Xml`] if the document cannot be read up to the element.
pub(super) fn matches(document: &[u8], header: &[u8]) -> Result<bool> {
    let mut reader = Reader::from_reader(document);
    let mut path = XmlPath::new(PATH);
    let mut stored = String::new();
    loop {
        match reader
            .read_event()
            .map_err(|_| Error::Damaged(Damage::Xml))?
        {
            Event::Start(tag) => path.enter(tag.name().as_ref()),
            Event::End(_) => {
                if path.is_here() && !stored.is_empty() {
                    break;
                }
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

    fn check(document: &str) -> Result<bool> {
        matches(document.as_bytes(), HEADER)
    }

    #[test]
    fn right_and_wrong_hash() {
        let hash = STANDARD.encode(sha256(&[HEADER]));
        let element = format!("<Generator>a</Generator><HeaderHash>{hash}</HeaderHash>");
        assert_eq!(check(&document(&element)), Ok(true));
        let spaced = format!("<HeaderHash>\r\n\t{hash}\r\n</HeaderHash>");
        assert_eq!(check(&document(&spaced)), Ok(true));

        let other = STANDARD.encode(sha256(&[b"another header"]));
        for wrong in [&other[..], "AAAA", "not base64!", &hash[1..], "&amp;"] {
            let element = format!("<HeaderHash>{wrong}</HeaderHash>");
            assert_eq!(
                check(&document(&element)),
                Err(Error::Damaged(Damage::HeaderHash)),
                "{wrong}"
            );
        }
    }

    #[test]
    fn missing_hash() {
        for meta in ["", "<HeaderHash/>", "<HeaderHash></HeaderHash>", "<A>b</A>"] {
            assert_eq!(check(&document(meta)), Ok(false), "{meta}");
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
            assert_eq!(check(&document(&meta)), Ok(false), "{meta}");
        }
    }

    #[test]
    fn damaged_document() {
        for text in ["<KeePassFile><Meta></Wrong>", "<KeePassFile><Meta"] {
            assert_eq!(check(text), Err(Error::Damaged(Damage::Xml)), "{text}");
        }
    }
}
