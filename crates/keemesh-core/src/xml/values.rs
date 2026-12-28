//! How the single values of a database are written in a document.

use std::sync::Arc;

use super::{base64, chars::append_text, weight};
use crate::{
    error::Result,
    model::{Inheritable, Time, Uuid},
    secret::SecretBytes,
};

/// A value with a text form.
pub(super) trait TextForm: Sized {
    /// Reads the value, or returns `None` if the text is not one.
    fn read(text: &str) -> Result<Option<Self>>;

    /// Appends the text of the value.
    fn append_to(&self, out: &mut SecretBytes) -> Result<()>;

    /// What the value needs beside its place in the model.
    fn weight(&self) -> u64 {
        0
    }
}

impl TextForm for bool {
    /// Only the exact spelling counts, as in the original.
    fn read(text: &str) -> Result<Option<Self>> {
        Ok(match text {
            "True" => Some(true),
            "False" => Some(false),
            _ => None,
        })
    }

    fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
        out.extend(if *self { b"True" } else { b"False" })
    }
}

impl TextForm for Inheritable {
    /// Capital and small letters do not matter here: the original writes
    /// `null` in older versions and `Null` in newer ones.
    fn read(text: &str) -> Result<Option<Self>> {
        let known = [
            ("null", Inheritable::Inherit),
            ("true", Inheritable::Yes),
            ("false", Inheritable::No),
        ];
        let mut known = known.into_iter();
        let found = known.find(|(name, _)| name.eq_ignore_ascii_case(text));
        Ok(found.map(|(_, value)| value))
    }

    fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
        out.extend(match self {
            Inheritable::Inherit => b"Null",
            Inheritable::Yes => b"True",
            Inheritable::No => b"False",
        })
    }
}

/// Numbers may have white space around them and a sign in front.
macro_rules! number {
    ($($kind:ty),*) => {$(
        impl TextForm for $kind {
            fn read(text: &str) -> Result<Option<Self>> {
                Ok(text.trim_ascii().parse().ok())
            }

            fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
                append_text(&self.to_string(), out)
            }
        }
    )*};
}

number!(u32, i32, u64, i64);

impl TextForm for Time {
    /// KDBX 4 stores the seconds as eight bytes, lowest first, KDBX 3.1 a
    /// date. The characters `-` and `:` of a date do not occur in Base64, so
    /// both can be read in every file.
    ///
    /// A value with another number of bytes is not read. The original fills
    /// it up or cuts it, which gives a time that nobody has written.
    fn read(text: &str) -> Result<Option<Self>> {
        let seconds = base64::decode_exactly::<8>(text).map(i64::from_le_bytes);
        Ok(seconds
            .map(Time::from_seconds)
            .or_else(|| Time::parse_iso(text)))
    }

    fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
        base64::append(&self.seconds().to_le_bytes(), out)
    }
}

impl TextForm for Uuid {
    /// An element without content means "none", as in the original.
    fn read(text: &str) -> Result<Option<Self>> {
        if text.trim_ascii().is_empty() {
            return Ok(Some(Uuid::ZERO));
        }
        Ok(base64::decode_exactly(text).map(Uuid::from_bytes))
    }

    fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
        base64::append(self.as_bytes(), out)
    }
}

/// The image of an icon.
impl TextForm for Arc<SecretBytes> {
    fn read(text: &str) -> Result<Option<Self>> {
        Ok(base64::decode(text)?.map(Arc::new))
    }

    fn append_to(&self, out: &mut SecretBytes) -> Result<()> {
        base64::append(self.expose(), out)
    }

    fn weight(&self) -> u64 {
        weight::bytes(self.expose())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read<T: TextForm>(text: &str) -> Option<T> {
        T::read(text).unwrap()
    }

    fn write<T: TextForm>(value: &T) -> String {
        let mut out = SecretBytes::new();
        value.append_to(&mut out).unwrap();
        String::from_utf8(out.expose().to_vec()).unwrap()
    }

    #[test]
    fn booleans_have_one_spelling() {
        assert_eq!(read("True"), Some(true));
        assert_eq!(read("False"), Some(false));
        for text in ["", "true", "FALSE", "1", " True", "Null"] {
            assert_eq!(read::<bool>(text), None, "{text}");
        }
        assert_eq!(
            (write(&true), write(&false)),
            ("True".into(), "False".into())
        );
    }

    #[test]
    fn inheritable_settings_have_many() {
        for text in ["Null", "null", "NULL"] {
            assert_eq!(read(text), Some(Inheritable::Inherit));
        }
        for text in ["True", "true", "tRUE"] {
            assert_eq!(read(text), Some(Inheritable::Yes));
        }
        for text in ["False", "false"] {
            assert_eq!(read(text), Some(Inheritable::No));
        }
        for text in ["", "yes", "0"] {
            assert_eq!(read::<Inheritable>(text), None, "{text}");
        }
        let written = [Inheritable::Inherit, Inheritable::Yes, Inheritable::No];
        assert_eq!(
            written.map(|value| write(&value)),
            ["Null", "True", "False"]
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(read("0"), Some(0u32));
        assert_eq!(read(" +12\r\n"), Some(12u32));
        assert_eq!(read("-1"), Some(-1i64));
        assert_eq!(read("18446744073709551615"), Some(u64::MAX));
        for text in [
            "",
            "-",
            "1.0",
            "1,000",
            "0x10",
            "1 2",
            "4294967296",
            "-1",
            "١",
        ] {
            assert_eq!(read::<u32>(text), None, "{text}");
        }
        assert_eq!(read::<u64>("18446744073709551616"), None);
        assert_eq!(write(&i64::MIN), "-9223372036854775808");
        assert_eq!(write(&i32::MAX), "2147483647");
    }

    #[test]
    fn times_in_both_forms() {
        let time = Time::parse_iso("2024-02-29T12:30:01Z").unwrap();
        let text = write(&time);
        assert_eq!(text.len(), 12);
        assert_eq!(read(&text), Some(time));
        assert_eq!(read("2024-02-29T12:30:01Z"), Some(time));
        assert_eq!(read("AAAAAAAAAAA="), Some(Time::from_seconds(0)));
        assert_eq!(read("//////////8="), Some(Time::from_seconds(-1)));
        // Seven and nine bytes.
        for text in ["", "AAAAAAAAAA==", "AAAAAAAAAAAA", "yesterday"] {
            assert_eq!(read::<Time>(text), None, "{text}");
        }
    }

    #[test]
    fn identifiers() {
        let uuid = Uuid::from_bytes(*b"icon-blue----001");
        assert_eq!(write(&uuid), "aWNvbi1ibHVlLS0tLTAwMQ==");
        assert_eq!(read(" aWNvbi1ibHVlLS0tLTAwMQ==\n"), Some(uuid));
        assert_eq!(read(""), Some(Uuid::ZERO));
        for text in [
            "AAAA",
            "aWNvbi1ibHVlLS0tLTAwMQ",
            "aWNvbi1ibHVlLS0tLTAwMTAx",
            "x",
        ] {
            assert_eq!(read::<Uuid>(text), None, "{text}");
        }
    }

    #[test]
    fn images() {
        let image: Arc<SecretBytes> = read("YWJj").unwrap();
        assert_eq!(image.expose(), b"abc");
        assert_eq!(write(&image), "YWJj");
        assert!(read::<Arc<SecretBytes>>("?").is_none());
    }
}
