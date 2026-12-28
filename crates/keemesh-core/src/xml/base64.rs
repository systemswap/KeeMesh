//! Base64 (RFC 4648) as the documents use it.

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

use super::chars::is_space;
use crate::{
    error::{Error, Result},
    secret::SecretBytes,
};

/// Accepts what the original accepts. The last character of a value can carry
/// bits without a meaning. Some encoders leave something in them, and
/// refusing that would refuse the whole file.
const ENGINE: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

/// Longest text of a value with a fixed size: 16 bytes with some white space
/// around them.
const SMALL: usize = 64;

/// Decodes a value of any length, or returns `None` if it is not Base64.
/// White space between the characters is allowed.
pub(super) fn decode(text: &str) -> Result<Option<SecretBytes>> {
    let bytes = text.as_bytes();
    if !bytes.iter().copied().any(is_space) {
        return decode_dense(bytes);
    }
    let mut dense = SecretBytes::with_capacity(bytes.len())?;
    for part in bytes.split(|byte| is_space(*byte)) {
        dense.extend(part)?;
    }
    decode_dense(dense.expose())
}

fn decode_dense(text: &[u8]) -> Result<Option<SecretBytes>> {
    let mut out = SecretBytes::new();
    out.extend_with_zeros(base64::decoded_len_estimate(text.len()))?;
    let Ok(len) = ENGINE.decode_slice(text, out.expose_mut()) else {
        return Ok(None);
    };
    out.truncate(len);
    Ok(Some(out))
}

/// Decodes a value that has exactly `N` bytes, at most 48. Returns `None` for
/// everything else. Such values are times and identifiers and no secrets.
pub(super) fn decode_exactly<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut dense = [0; SMALL];
    let mut places = dense.iter_mut();
    for byte in text.bytes().filter(|byte| !is_space(*byte)) {
        *places.next()? = byte;
    }
    let len = SMALL.checked_sub(places.len())?;
    let mut out = [0; SMALL];
    let len = ENGINE.decode_slice(dense.get(..len)?, &mut out).ok()?;
    out.get(..len)?.try_into().ok()
}

/// Appends the encoded value.
pub(super) fn append(data: &[u8], out: &mut SecretBytes) -> Result<()> {
    let start = out.len();
    let len = base64::encoded_len(data.len(), true).ok_or(Error::OutOfMemory)?;
    out.extend_with_zeros(len)?;
    let target = out.expose_mut().get_mut(start..).unwrap_or_default();
    // The size was computed above, so it always fits.
    ENGINE
        .encode_slice(data, target)
        .map(|_| ())
        .map_err(|_| Error::OutOfMemory)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(text: &str) -> Option<Vec<u8>> {
        decode(text).unwrap().map(|bytes| bytes.expose().to_vec())
    }

    #[test]
    fn decodes_what_the_original_decodes() {
        for (text, expected) in [
            ("", &b""[..]),
            (" \r\n\t", b""),
            ("YWJj", b"abc"),
            ("YWI=", b"ab"),
            ("YQ==", b"a"),
            // The last character carries bits that mean nothing.
            ("YR==", b"a"),
            (" Y W\r\nI\t= ", b"ab"),
        ] {
            assert_eq!(decoded(text).as_deref(), Some(expected), "{text:?}");
        }
        for text in [
            "YWI",
            "YQ=",
            "Y",
            "=",
            "YWJj=",
            "YWI=YWJj",
            "YW-_",
            "YWJ\u{A0}",
            "ä",
        ] {
            assert_eq!(decoded(text), None, "{text:?}");
        }
    }

    #[test]
    fn values_with_a_fixed_size() {
        assert_eq!(decode_exactly::<3>(" YWJj\n"), Some(*b"abc"));
        assert_eq!(decode_exactly::<2>("YWJj"), None);
        assert_eq!(decode_exactly::<4>("YWJj"), None);
        assert_eq!(decode_exactly::<0>(""), Some([]));
        assert_eq!(decode_exactly::<3>("YWJ"), None);
        let long = "A".repeat(SMALL);
        assert_eq!(decode_exactly::<48>(&long), Some([0; 48]));
        assert_eq!(decode_exactly::<48>(&(long + "A")), None);
    }

    #[test]
    fn encodes_behind_what_is_there() {
        let mut out = SecretBytes::from(b"x".to_vec());
        for data in [&b""[..], b"a", b"ab", b"abc"] {
            append(data, &mut out).unwrap();
        }
        assert_eq!(out.expose(), b"xYQ==YWI=YWJj");
    }
}
