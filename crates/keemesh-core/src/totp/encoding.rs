//! The spellings of keys and names: Base32 and Base64 (RFC 4648),
//! hexadecimal digits, and the percent signs of addresses (RFC 3986).
//!
//! Everything that is decoded can be a key, so the results are overwritten
//! when they are released.

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

use super::SetupProblem;
use crate::{
    error::{Error, Result},
    secret::{SecretBytes, SecretText},
};

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Base64 that may lack its padding.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The error for a key that is not written correctly.
fn malformed() -> Error {
    Error::OneTimeCode(SetupProblem::Secret)
}

/// Reads Base32 as services show it: in groups with spaces or hyphens, in
/// small letters, with or without padding.
///
/// Bits at the end that do not fill a byte are dropped, whatever the number
/// of characters. RFC 4648 allows only certain numbers, but there are
/// services whose keys have another one; the original and the usual
/// authenticators read them this way.
pub(super) fn from_base32(text: &str) -> Result<SecretBytes> {
    let text = text.trim_ascii_end().trim_end_matches(['=', ' ']);
    let mut bytes = SecretBytes::with_capacity(text.len())?;
    let (mut bits, mut count) = (0u16, 0u32);
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() || byte == b'-' {
            continue;
        }
        let value = match byte.to_ascii_uppercase() {
            letter @ b'A'..=b'Z' => letter - b'A',
            digit @ b'2'..=b'7' => digit - b'2' + 26,
            _ => return Err(malformed()),
        };
        // At most seven bits are waiting, so twelve are in use at most.
        bits = bits << 5 | u16::from(value);
        count += 5;
        if count >= 8 {
            count -= 8;
            let [_, byte] = (bits >> count).to_be_bytes();
            bytes.extend(&[byte])?;
            bits &= (1 << count) - 1;
        }
    }
    Ok(bytes)
}

/// Writes Base32 in capital letters without padding. This is the form that
/// every program reads.
pub(super) fn to_base32(bytes: &[u8]) -> Result<SecretText> {
    let mut text = SecretBytes::with_capacity(bytes.len().div_ceil(5).saturating_mul(8))?;
    for chunk in bytes.chunks(5) {
        let mut group = 0u64;
        for place in 0..5 {
            group = group << 8 | u64::from(chunk.get(place).copied().unwrap_or(0));
        }
        let characters = (chunk.len() * 8).div_ceil(5);
        for place in 0..characters {
            let value = usize::try_from(group >> (35 - 5 * place) & 31).unwrap_or(0);
            text.extend(BASE32.get(value..=value).unwrap_or_default())?;
        }
    }
    Ok(SecretText::from_utf8(text).unwrap_or_default())
}

/// Reads hexadecimal digits. White space does not count.
pub(super) fn from_hex(text: &str) -> Result<SecretBytes> {
    let mut bytes = SecretBytes::with_capacity(text.len() / 2)?;
    let mut first = None;
    for character in text.chars().filter(|c| !c.is_ascii_whitespace()) {
        let digit = character
            .to_digit(16)
            .and_then(|digit| u8::try_from(digit).ok());
        let digit = digit.ok_or_else(malformed)?;
        first = match first {
            None => Some(digit),
            Some(high) => {
                bytes.extend(&[high << 4 | digit])?;
                None
            }
        };
    }
    if first.is_some() {
        return Err(malformed());
    }
    Ok(bytes)
}

/// Writes hexadecimal digits.
pub(super) fn to_hex(bytes: &[u8]) -> Result<SecretText> {
    let mut text = SecretBytes::with_capacity(bytes.len().saturating_mul(2))?;
    for byte in bytes {
        append_hex(&mut text, *byte)?;
    }
    Ok(SecretText::from_utf8(text).unwrap_or_default())
}

/// Appends the two digits of a byte.
fn append_hex(text: &mut SecretBytes, byte: u8) -> Result<()> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    for digit in [byte >> 4, byte & 15] {
        let digit = usize::from(digit);
        text.extend(DIGITS.get(digit..=digit).unwrap_or_default())?;
    }
    Ok(())
}

/// Reads Base64. White space does not count, and the padding may be missing.
pub(super) fn from_base64(text: &str) -> Result<SecretBytes> {
    let mut plain = SecretBytes::with_capacity(text.len())?;
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        plain.extend(&[byte])?;
    }
    let mut bytes = SecretBytes::new();
    bytes.extend_with_zeros(base64::decoded_len_estimate(plain.len()))?;
    let decoded = BASE64.decode_slice(plain.expose(), bytes.expose_mut());
    bytes.truncate(decoded.map_err(|_| malformed())?);
    Ok(bytes)
}

/// Writes Base64 with padding.
pub(super) fn to_base64(bytes: &[u8]) -> Result<SecretText> {
    let len = base64::encoded_len(bytes.len(), true).ok_or(Error::OutOfMemory)?;
    let mut text = SecretBytes::new();
    text.extend_with_zeros(len)?;
    let written = BASE64.encode_slice(bytes, text.expose_mut());
    text.truncate(written.map_err(|_| Error::OutOfMemory)?);
    Ok(SecretText::from_utf8(text).unwrap_or_default())
}

/// Reads a part of an address. A percent sign without two digits behind it
/// stands for itself, and bytes that are not a text become the character for
/// that (U+FFFD): a broken name is no reason to show no code.
///
/// In the parameters a plus means a space. The standard for addresses does
/// not say so, but it is how forms are sent, and there are services that
/// write their names this way. In the name in front of the parameters it is
/// a plus, as in `user+tag@example.org`.
pub(super) fn from_percent(text: &str, plus_is_space: bool) -> Result<SecretText> {
    let mut bytes = SecretBytes::with_capacity(text.len())?;
    let mut rest = text.as_bytes();
    while let Some((byte, behind)) = rest.split_first() {
        rest = behind;
        let byte = match byte {
            b'+' if plus_is_space => b' ',
            b'%' => match behind.split_first_chunk::<2>() {
                Some(([high, low], behind)) if is_hex(*high) && is_hex(*low) => {
                    rest = behind;
                    hex_value(*high) << 4 | hex_value(*low)
                }
                _ => b'%',
            },
            other => *other,
        };
        bytes.extend(&[byte])?;
    }
    if core::str::from_utf8(bytes.expose()).is_err() {
        bytes = without_broken_characters(bytes.expose())?;
    }
    Ok(SecretText::from_utf8(bytes).unwrap_or_default())
}

/// Puts U+FFFD in the place of everything that is not UTF-8. The function of
/// the standard library for this ends the program if there is no memory, and
/// leaves pieces of a key behind when its text grows.
fn without_broken_characters(bytes: &[u8]) -> Result<SecretBytes> {
    let mut text = SecretBytes::with_capacity(bytes.len())?;
    for chunk in bytes.utf8_chunks() {
        text.extend(chunk.valid().as_bytes())?;
        if !chunk.invalid().is_empty() {
            text.extend("\u{FFFD}".as_bytes())?;
        }
    }
    Ok(text)
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

/// The value of a character for which [`is_hex`] is true.
fn hex_value(byte: u8) -> u8 {
    let digit = char::from(byte).to_digit(16).unwrap_or(0);
    u8::try_from(digit).unwrap_or(0)
}

/// Appends a text to an address. Everything except the letters, digits and
/// the four signs that RFC 3986 (section 2.3) calls unreserved is written
/// with percent signs, so no reader can take it for something else.
pub(super) fn append_percent(address: &mut SecretBytes, text: &str) -> Result<()> {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            address.extend(&[byte])?;
        } else {
            address.extend(b"%")?;
            append_hex(address, byte)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base32(text: &str) -> Option<Vec<u8>> {
        from_base32(text).ok().map(|bytes| bytes.expose().to_vec())
    }

    /// RFC 4648, section 10.
    #[test]
    fn vectors_of_rfc_4648() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "MY======"),
            ("fo", "MZXQ===="),
            ("foo", "MZXW6==="),
            ("foob", "MZXW6YQ="),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI======"),
        ] {
            assert_eq!(base32(encoded).unwrap(), plain.as_bytes());
            let written = to_base32(plain.as_bytes()).unwrap();
            assert_eq!(written.expose(), encoded.trim_end_matches('='));
        }
        for (plain, encoded) in [("f", "Zg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(from_base64(encoded).unwrap().expose(), plain.as_bytes());
            assert_eq!(to_base64(plain.as_bytes()).unwrap().expose(), encoded);
        }
        assert_eq!(from_hex("666F6F626172").unwrap().expose(), b"foobar");
        assert_eq!(to_hex(b"foobar").unwrap().expose(), "666F6F626172");
    }

    #[test]
    fn every_byte_survives_in_every_place() {
        for len in 0..12 {
            for start in 0..=255u8 {
                let bytes: Vec<u8> = (0..len)
                    .map(|n| start.wrapping_add(n).rotate_left(3))
                    .collect();
                assert_eq!(base32(to_base32(&bytes).unwrap().expose()).unwrap(), bytes);
                assert_eq!(
                    from_hex(to_hex(&bytes).unwrap().expose()).unwrap().expose(),
                    bytes
                );
                let encoded = to_base64(&bytes).unwrap();
                assert_eq!(from_base64(encoded.expose()).unwrap().expose(), bytes);
            }
        }
    }

    #[test]
    fn base32_as_services_show_it() {
        for text in [
            "jbswy3dpehpk3pxp",
            " JBSW Y3DP  EHPK 3PXP ",
            "JBSW-Y3DP-EHPK-3PXP",
            "JBSWY3DPEHPK3PXP====",
            "JBSWY3DPEHPK3PXP == = ",
            "JBSWY3DPEHPK3PXP\n",
        ] {
            assert_eq!(base32(text).unwrap(), b"Hello!\xDE\xAD\xBE\xEF", "{text}");
        }
        // Five bits too many, which no reader uses.
        assert_eq!(
            base32("JBSWY3DPEHPK3PXPB").unwrap(),
            b"Hello!\xDE\xAD\xBE\xEF"
        );
        for text in [
            "JBSWY3DPEHPK3PX1",
            "JBSW0",
            "JBSW8",
            "JB=SW",
            "JBSWä",
            "JB_SW",
        ] {
            assert_eq!(base32(text), None, "{text}");
        }
    }

    #[test]
    fn malformed_keys_are_refused() {
        for text in ["1", "123", "0x12", "zz", "1ä"] {
            assert_eq!(from_hex(text), Err(malformed()), "{text}");
        }
        assert_eq!(from_hex("48 65\n6c").unwrap().expose(), b"Hel");
        for text in ["S", "SGVsbG8*", "SGVs=bG8", "SGVsbG8==="] {
            assert_eq!(from_base64(text), Err(malformed()), "{text}");
        }
        for text in ["SGVsbG8=", "SGVsbG8", "SGVs bG8=\n"] {
            assert_eq!(from_base64(text).unwrap().expose(), b"Hello", "{text}");
        }
    }

    #[test]
    fn percent_signs() {
        let read = |text: &str, plus| from_percent(text, plus).map(|text| text.expose().to_owned());
        assert_eq!(read("a%20b+c%2Bd", true).unwrap(), "a b c+d");
        assert_eq!(read("a%20b+c%2bd", false).unwrap(), "a b+c+d");
        assert_eq!(read("%C3%A4%", true).unwrap(), "ä%");
        assert_eq!(read("100%zz%2", true).unwrap(), "100%zz%2");
        for bytes in [
            &b"a\xFFb"[..],
            b"\xC3",
            b"\xE2\x82a\xFF\xFF",
            b"\xF0\x9F\x94\xF0\x9F\x94\x91",
        ] {
            let digits = to_hex(bytes).unwrap();
            let digits = digits.expose().as_bytes().chunks(2);
            let digits = digits.map(|pair| core::str::from_utf8(pair).unwrap());
            let escaped: String = digits.map(|pair| format!("%{pair}")).collect();
            let expected = String::from_utf8_lossy(bytes);
            assert_eq!(read(&escaped, true).unwrap(), expected, "{escaped}");
        }

        let mut address = SecretBytes::new();
        append_percent(&mut address, "A-z_0.~ä b+c&d=e:f%/?#").unwrap();
        let address = SecretText::from_utf8(address).unwrap();
        assert_eq!(
            address.expose(),
            "A-z_0.~%C3%A4%20b%2Bc%26d%3De%3Af%25%2F%3F%23"
        );
        assert_eq!(
            read(address.expose(), true).unwrap(),
            "A-z_0.~ä b+c&d=e:f%/?#"
        );
        assert_eq!(
            read(address.expose(), false).unwrap(),
            "A-z_0.~ä b+c&d=e:f%/?#"
        );
    }
}
