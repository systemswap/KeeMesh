//! What a certificate says about itself, for the dialog in which the user
//! confirms it (NET-13, NET-14).

use core::fmt;

use keemesh_core::model::{CalendarTime, Time};
use rustls::pki_types::CertificateDer;

use super::der::{Element, Elements, tag};
use crate::{fingerprint::Checksum, target::Moment};

/// Longest name in characters that is shown. The standard allows 64.
const MAX_NAME: usize = 100;

/// The SHA-256 of a whole certificate, as browsers and servers show it.
///
/// It stands for the certificate and not only for its key: if a server gets a new
/// certificate for the same key, the user confirms that as well (NET-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CertificateFingerprint(Checksum);

impl CertificateFingerprint {
    pub(super) fn of(certificate: &CertificateDer<'_>) -> Self {
        Self(Checksum::of(certificate))
    }

    /// Reads 64 hexadecimal digits, with or without colons between the pairs, as
    /// `Display` and other programs write them. `None` for everything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let is_right = |(at, c): (usize, char)| (c == ':') == (at % 3 == 2);
        if text.contains(':') && !(text.len() == 95 && text.chars().enumerate().all(is_right)) {
            return None;
        }
        Checksum::parse(&text.replace(':', "")).map(Self)
    }
}

/// 32 pairs of hexadecimal digits with colons between them.
impl fmt::Display for CertificateFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (number, byte) in self.0.as_bytes().iter().enumerate() {
            let colon = if number > 0 { ":" } else { "" };
            write!(f, "{colon}{byte:02X}")?;
        }
        Ok(())
    }
}

/// A certificate that a server has shown.
///
/// The server has proven that it has the key for it. Everything else in it is
/// only what whoever has made it wanted to say. Therefore only the fingerprint
/// counts, and [`Certificate::is_trusted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// What identifies it.
    pub fingerprint: CertificateFingerprint,
    /// Whether it passes the normal check: an authority that the system trusts
    /// has issued it for this server, and it is valid today (NET-12).
    pub is_trusted: bool,
    /// Who has it.
    pub owner: Party,
    /// Who has issued it. A certificate that a server has made itself has the
    /// same names here.
    pub issuer: Party,
    /// The time from which it is valid.
    pub valid_from: Option<Moment>,
    /// The time until which it is valid.
    pub valid_until: Option<Moment>,
}

/// The names of somebody in a certificate. They can be shown as they are: they
/// have a limited length and no control characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Party {
    /// The common name, often the name of the server.
    pub name: Option<String>,
    /// The organisation.
    pub organisation: Option<String>,
}

impl Certificate {
    /// Reads a certificate. What cannot be read is left out.
    pub(super) fn read(certificate: &CertificateDer<'_>, is_trusted: bool) -> Self {
        let mut this = Self {
            fingerprint: CertificateFingerprint::of(certificate),
            is_trusted,
            owner: Party::default(),
            issuer: Party::default(),
            valid_from: None,
            valid_until: None,
        };
        // RFC 5280, section 4.1. Reading ends where something is not as described
        // there.
        let _ = this.read_details(certificate);
        this
    }

    fn read_details(&mut self, certificate: &[u8]) -> Option<()> {
        let certificate = Elements::of(certificate).expect(tag::SEQUENCE)?;
        let mut parts = Elements::of(Elements::of(certificate).expect(tag::SEQUENCE)?);
        // The version is missing in the oldest certificates. The serial number
        // comes after it.
        if parts.next()?.tag == tag::EXPLICIT_0 {
            parts.next()?;
        }
        let _algorithm = parts.expect(tag::SEQUENCE)?;
        self.issuer = Party::read(parts.expect(tag::SEQUENCE)?);
        let mut validity = Elements::of(parts.expect(tag::SEQUENCE)?);
        self.valid_from = validity.next().and_then(time);
        self.valid_until = validity.next().and_then(time);
        self.owner = Party::read(parts.expect(tag::SEQUENCE)?);
        Some(())
    }
}

impl Party {
    fn read(names: &[u8]) -> Self {
        let mut party = Self::default();
        for set in Elements::of(names).filter(|part| part.tag == tag::SET) {
            for attribute in Elements::of(set.content).filter(|part| part.tag == tag::SEQUENCE) {
                let mut attribute = Elements::of(attribute.content);
                let place = match attribute.expect(tag::OBJECT_IDENTIFIER) {
                    // 2.5.4.3 and 2.5.4.10
                    Some([0x55, 0x04, 3]) => &mut party.name,
                    Some([0x55, 0x04, 10]) => &mut party.organisation,
                    _ => continue,
                };
                if place.is_none() {
                    *place = attribute.next().and_then(text);
                }
            }
        }
        party
    }
}

/// A text that can be shown without doing any harm.
fn text(element: Element<'_>) -> Option<String> {
    let content = element.content;
    let text: String = match element.tag {
        tag::UTF8_STRING | tag::PRINTABLE_STRING | tag::IA5_STRING => {
            String::from_utf8_lossy(content).into_owned()
        }
        // Officially another alphabet, but everybody has always written this.
        tag::TELETEX_STRING => content.iter().map(|byte| char::from(*byte)).collect(),
        tag::BMP_STRING => {
            let (units, []) = content.as_chunks::<2>() else {
                return None;
            };
            let units = units.iter().map(|unit| u16::from_be_bytes(*unit));
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        _ => return None,
    };
    let shown = text.chars().take(MAX_NAME).map(|c| {
        if is_harmful(c) {
            char::REPLACEMENT_CHARACTER
        } else {
            c
        }
    });
    let shown: String = shown.collect();
    (!shown.trim().is_empty()).then_some(shown)
}

/// Whether a character could make the dialog show something else than what is
/// there: line breaks, characters without a shape, and those that turn the
/// direction of the text around.
fn is_harmful(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// `YYMMDDhhmmssZ` or `YYYYMMDDhhmmssZ` (RFC 5280, section 4.1.2.5).
fn time(element: Element<'_>) -> Option<Moment> {
    let digits = element.content.strip_suffix(b"Z")?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    let numbers: Vec<u8> = pairs
        .iter()
        .map(|[tens, ones]| (tens - b'0') * 10 + (ones - b'0'))
        .collect();
    let (year, rest) = match (element.tag, numbers.as_slice()) {
        (tag::UTC_TIME, [year, rest @ ..]) => {
            let century = if *year < 50 { 2000 } else { 1900 };
            (century + i64::from(*year), rest)
        }
        (tag::GENERALIZED_TIME, [century, year, rest @ ..]) => {
            (i64::from(*century) * 100 + i64::from(*year), rest)
        }
        _ => return None,
    };
    let [month, day, hour, minute, second] = *rest else {
        return None;
    };
    let time = Time::from_calendar(CalendarTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    });
    time?.to_unix().map(Moment::from_seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(tag: u8, content: &[u8]) -> Element<'_> {
        Element { tag, content }
    }

    #[test]
    fn a_fingerprint_is_written_as_browsers_do_it() {
        let fingerprint = CertificateFingerprint::of(&CertificateDer::from(vec![1, 2, 3]));
        let text = fingerprint.to_string();
        assert_eq!(text.len(), 95);
        assert!(text.starts_with("03:90:58:C6:F2:C0:CB:49"));
        for text in [
            text.clone(),
            text.to_lowercase(),
            text.replace(':', ""),
            text.replace(':', "").to_lowercase(),
        ] {
            assert_eq!(CertificateFingerprint::parse(&text), Some(fingerprint));
        }
        for wrong in [
            "",
            ":",
            &text[1..],
            &text[..94],
            &text.replacen(':', "", 1),
            &text.replacen(":90", "90:", 1),
            &text.replacen("03", "0G", 1),
            &format!("{text}:"),
            &format!("{text}:00"),
            &text.replace(':', " "),
        ] {
            assert_eq!(CertificateFingerprint::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn times() {
        let read = |tag, text: &str| time(element(tag, text.as_bytes())).map(Moment::seconds);
        for (tag, text, expected) in [
            (tag::UTC_TIME, "270131140559Z", Some(1_801_404_359)),
            (tag::UTC_TIME, "700101000000Z", Some(0)),
            (tag::UTC_TIME, "491231235959Z", Some(2_524_607_999)),
            (tag::UTC_TIME, "500101000000Z", Some(-631_152_000)),
            (
                tag::GENERALIZED_TIME,
                "20270131140559Z",
                Some(1_801_404_359),
            ),
            (
                tag::GENERALIZED_TIME,
                "99991231235959Z",
                Some(253_402_300_799),
            ),
            (tag::UTC_TIME, "20270131140559Z", None),
            (tag::GENERALIZED_TIME, "270131140559Z", None),
            (tag::UTC_TIME, "270131140559", None),
            (tag::UTC_TIME, "270131140559+0100", None),
            (tag::UTC_TIME, "2701311405Z", None),
            (tag::UTC_TIME, "271331140559Z", None),
            (tag::UTC_TIME, "270229000000Z", None),
            (tag::UTC_TIME, "27013114055Z", None),
            (tag::UTC_TIME, "27013114055:Z", None),
            (tag::UTC_TIME, "Z", None),
            (tag::UTC_TIME, "", None),
            (tag::UTF8_STRING, "270131140559Z", None),
        ] {
            assert_eq!(read(tag, text), expected, "{text}");
        }
    }

    #[test]
    fn texts_of_every_kind() {
        for (tag, content, expected) in [
            (tag::UTF8_STRING, "Müsli".as_bytes(), Some("Müsli")),
            (tag::PRINTABLE_STRING, b"nas", Some("nas")),
            (tag::IA5_STRING, b"nas", Some("nas")),
            (tag::TELETEX_STRING, b"M\xFCsli", Some("Müsli")),
            (tag::BMP_STRING, b"\0M\0\xFC", Some("Mü")),
            (tag::BMP_STRING, b"\0M\xD8\0", Some("M\u{FFFD}")),
            (tag::BMP_STRING, b"\0M\0", None),
            (tag::UTF8_STRING, b"M\xFC", Some("M\u{FFFD}")),
            (tag::UTF8_STRING, b"", None),
            (tag::UTF8_STRING, b"  ", None),
            (tag::SEQUENCE, b"nas", None),
        ] {
            let text = text(element(tag, content));
            assert_eq!(text.as_deref(), expected, "{content:?}");
        }
    }

    /// Whoever makes a certificate chooses the names in it.
    #[test]
    fn a_name_cannot_disturb_the_dialog() {
        let text = |text: &str| text_of(text).unwrap();
        fn text_of(content: &str) -> Option<String> {
            super::text(element(tag::UTF8_STRING, content.as_bytes()))
        }
        assert_eq!(text("a\nb\u{202E}c\u{200B}d\0"), "a�b�c�d�");
        assert_eq!(text(&"ä".repeat(5000)).chars().count(), MAX_NAME);
    }

    /// Cut off or changed at any place, a certificate is still only text.
    #[test]
    fn a_damaged_certificate_shows_less() {
        let name = |text: &[u8]| {
            let value = der(tag::UTF8_STRING, text);
            let attribute = [der(tag::OBJECT_IDENTIFIER, &[0x55, 4, 3]), value].concat();
            der(
                tag::SEQUENCE,
                &der(tag::SET, &der(tag::SEQUENCE, &attribute)),
            )
        };
        let validity = [
            der(tag::UTC_TIME, b"270131140559Z"),
            der(tag::GENERALIZED_TIME, b"20370131140559Z"),
        ];
        let parts = [
            der(tag::EXPLICIT_0, &der(0x02, &[2])),
            der(0x02, &[1]),
            der(tag::SEQUENCE, &[]),
            name(b"issuer"),
            der(tag::SEQUENCE, &validity.concat()),
            name(b"owner"),
        ];
        let read = |parts: &[Vec<u8>]| {
            let all = der(tag::SEQUENCE, &der(tag::SEQUENCE, &parts.concat()));
            (
                Certificate::read(&CertificateDer::from(all.clone()), false),
                all,
            )
        };
        let (whole, bytes) = read(&parts);
        assert_eq!(whole.issuer.name.as_deref(), Some("issuer"));
        assert_eq!(whole.owner.name.as_deref(), Some("owner"));
        assert_eq!(whole.valid_from, Some(Moment::from_seconds(1_801_404_359)));
        assert_eq!(whole.valid_until, Some(Moment::from_seconds(2_117_023_559)));
        // The oldest kind has no version.
        let (oldest, _) = read(&parts[1..]);
        assert_eq!(oldest.owner, whole.owner);

        for end in 0..bytes.len() {
            let part = CertificateDer::from(bytes[..end].to_vec());
            assert_eq!(Certificate::read(&part, false).owner, Party::default());
        }
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut damaged = bytes.clone();
                damaged[at] ^= 1 << bit;
                let read = Certificate::read(&CertificateDer::from(damaged), false);
                assert_ne!(read.fingerprint, whole.fingerprint);
            }
        }
    }

    fn der(tag: u8, content: &[u8]) -> Vec<u8> {
        let length = u8::try_from(content.len()).unwrap();
        assert!(length < 0x80);
        [&[tag, length], content].concat()
    }
}
