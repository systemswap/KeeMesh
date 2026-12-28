//! Variant dictionaries: lists of names with typed values in the outer
//! header.

use std::borrow::Cow;

use self::Problem::Malformed;
use super::reader::{ByteReader, stored_size};
use crate::{
    error::Error,
    memory::{copy_of, copy_of_text, extend, push},
};

/// Most items that are accepted. An item takes nine bytes in the file but far
/// more in memory; without this limit a file that is only just small enough
/// could ask for gigabytes.
const MAX_ITEMS: usize = 1 << 16;

/// The version of the form that is described here. The high byte is the major
/// version.
const VERSION: u16 = 0x0100;

/// A list of names with typed values, in the order of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDictionary {
    version: u16,
    items: Vec<(String, VariantValue)>,
}

/// A value of a variant dictionary.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum VariantValue {
    /// Type `0x04`.
    UInt32(u32),
    /// Type `0x05`.
    UInt64(u64),
    /// Type `0x08`.
    Bool(bool),
    /// Type `0x0C`.
    Int32(i32),
    /// Type `0x0D`.
    Int64(i64),
    /// Type `0x18`.
    String(String),
    /// Type `0x42`.
    Bytes(Vec<u8>),
    /// A type of a later version of the format. It is kept and written back
    /// unchanged (KDBX-04).
    Unknown {
        /// The type in the file.
        kind: u8,
        /// The value in the file.
        data: Vec<u8>,
    },
}

impl Default for VariantDictionary {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a dictionary cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Problem {
    /// It does not have the form of the format.
    Malformed,
    /// [`Error::OutOfMemory`]: a value can have hundreds of MiB.
    Other(Error),
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

impl VariantDictionary {
    /// An empty dictionary.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            version: VERSION,
            items: Vec::new(),
        }
    }

    /// The names and values in the order of the file.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &VariantValue)> {
        self.items
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    /// The first value with this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&VariantValue> {
        self.iter()
            .find(|(other, _)| *other == name)
            .map(|(_, value)| value)
    }

    /// Sets the value with this name. A new name comes at the end.
    pub fn set(&mut self, name: &str, value: VariantValue) {
        match self.items.iter_mut().find(|(other, _)| other == name) {
            Some((_, old)) => *old = value,
            None => self.items.push((name.to_owned(), value)),
        }
    }

    /// Whether there are no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// A dictionary with these items. The version is the newer one of two.
    pub(crate) fn united(one: &Self, other: &Self, items: Vec<(String, VariantValue)>) -> Self {
        let version = one.version.max(other.version);
        Self { version, items }
    }

    /// Whether there are values of a type this program does not know.
    pub(super) fn has_unknown_types(&self) -> bool {
        self.iter()
            .any(|(_, value)| matches!(value, VariantValue::Unknown { .. }))
    }

    pub(super) fn parse(data: &[u8]) -> Result<Self, Problem> {
        let mut reader = ByteReader::new(data);
        let version = reader.u16().ok_or(Malformed)?;
        // The high byte is critical. The low byte only announces additions.
        if version >> 8 != VERSION >> 8 {
            return Err(Malformed);
        }
        let mut items = Vec::new();
        loop {
            let kind = reader.u8().ok_or(Malformed)?;
            if kind == 0 {
                break;
            }
            if items.len() >= MAX_ITEMS {
                return Err(Malformed);
            }
            let name = reader.sized_bytes().ok_or(Malformed)?;
            let name = core::str::from_utf8(name).map_err(|_| Malformed)?;
            let value = reader.sized_bytes().ok_or(Malformed)?;
            let item = (copy_of_text(name)?, VariantValue::parse(kind, value)?);
            push(&mut items, item)?;
        }
        if reader.rest().is_empty() {
            Ok(Self { version, items })
        } else {
            Err(Malformed)
        }
    }

    /// The form in the file, or `None` if a name or value is larger than the
    /// format allows.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(super) fn write(&self) -> Result<Option<Vec<u8>>, Error> {
        let mut out = self.version.to_le_bytes().to_vec();
        for (name, value) in &self.items {
            let (kind, value) = value.write();
            let name = name.as_bytes();
            let (Some(name_size), Some(size)) = (stored_size(name), stored_size(&value)) else {
                return Ok(None);
            };
            for part in [&[kind][..], &name_size, name, &size, &value] {
                extend(&mut out, part)?;
            }
        }
        push(&mut out, 0)?;
        Ok(Some(out))
    }

    /// A copy.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(crate) fn copy(&self) -> Result<Self, Error> {
        let mut items = Vec::new();
        for (name, value) in &self.items {
            push(&mut items, (copy_of_text(name)?, value.copy()?))?;
        }
        Ok(Self {
            version: self.version,
            items,
        })
    }
}

impl VariantValue {
    fn parse(kind: u8, data: &[u8]) -> Result<Self, Problem> {
        fn number<const N: usize>(data: &[u8]) -> Result<[u8; N], Problem> {
            data.try_into().map_err(|_| Malformed)
        }
        Ok(match kind {
            0x04 => VariantValue::UInt32(u32::from_le_bytes(number(data)?)),
            0x05 => VariantValue::UInt64(u64::from_le_bytes(number(data)?)),
            0x08 => match number(data)? {
                [0] => VariantValue::Bool(false),
                [1] => VariantValue::Bool(true),
                [_] => return Err(Malformed),
            },
            0x0C => VariantValue::Int32(i32::from_le_bytes(number(data)?)),
            0x0D => VariantValue::Int64(i64::from_le_bytes(number(data)?)),
            0x18 => {
                let text = core::str::from_utf8(data).map_err(|_| Malformed)?;
                VariantValue::String(copy_of_text(text)?)
            }
            0x42 => VariantValue::Bytes(copy_of(data)?),
            kind => VariantValue::Unknown {
                kind,
                data: copy_of(data)?,
            },
        })
    }

    /// A copy of a value from a file.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(crate) fn copy(&self) -> Result<Self, Error> {
        Ok(match self {
            VariantValue::String(text) => VariantValue::String(copy_of_text(text)?),
            VariantValue::Bytes(bytes) => VariantValue::Bytes(copy_of(bytes)?),
            VariantValue::Unknown { kind, data } => VariantValue::Unknown {
                kind: *kind,
                data: copy_of(data)?,
            },
            // The others have no memory of their own.
            number => number.clone(),
        })
    }

    fn write(&self) -> (u8, Cow<'_, [u8]>) {
        match self {
            VariantValue::UInt32(value) => (0x04, value.to_le_bytes().to_vec().into()),
            VariantValue::UInt64(value) => (0x05, value.to_le_bytes().to_vec().into()),
            VariantValue::Bool(value) => (0x08, vec![u8::from(*value)].into()),
            VariantValue::Int32(value) => (0x0C, value.to_le_bytes().to_vec().into()),
            VariantValue::Int64(value) => (0x0D, value.to_le_bytes().to_vec().into()),
            VariantValue::String(value) => (0x18, value.as_bytes().into()),
            VariantValue::Bytes(value) => (0x42, value.into()),
            VariantValue::Unknown { kind, data } => (*kind, data.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: u8, name: &[u8], value: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name);
        out.extend((value.len() as u32).to_le_bytes());
        out.extend(value);
        out
    }

    fn dictionary(items: &[Vec<u8>]) -> Vec<u8> {
        [&[0, 1][..], &items.concat(), &[0]].concat()
    }

    #[test]
    fn every_type_comes_back_byte_for_byte() {
        let data = dictionary(&[
            item(0x42, b"bytes", &[0, 255]),
            item(0x04, b"u32", &u32::MAX.to_le_bytes()),
            item(0x05, b"u64", &(1u64 << 40).to_le_bytes()),
            item(0x08, b"yes", &[1]),
            item(0x08, b"no", &[0]),
            item(0x0C, b"i32", &(-9i32).to_le_bytes()),
            item(0x0D, b"i64", &(-10i64).to_le_bytes()),
            item(0x18, "Schlüssel".as_bytes(), "ä€".as_bytes()),
            item(0x18, b"", b""),
            item(0x77, b"later", &[1, 2, 3]),
        ]);
        let parsed = VariantDictionary::parse(&data).unwrap();
        let expected = [
            ("bytes", VariantValue::Bytes(vec![0, 255])),
            ("u32", VariantValue::UInt32(u32::MAX)),
            ("u64", VariantValue::UInt64(1 << 40)),
            ("yes", VariantValue::Bool(true)),
            ("no", VariantValue::Bool(false)),
            ("i32", VariantValue::Int32(-9)),
            ("i64", VariantValue::Int64(-10)),
            ("Schlüssel", VariantValue::String("ä€".into())),
            ("", VariantValue::String(String::new())),
            (
                "later",
                VariantValue::Unknown {
                    kind: 0x77,
                    data: vec![1, 2, 3],
                },
            ),
        ];
        assert!(parsed.iter().eq(expected.iter().map(|(n, v)| (*n, v))));
        assert!(parsed.has_unknown_types());
        assert_eq!(parsed.write().unwrap().unwrap(), data);
    }

    #[test]
    fn empty_and_newer_minor_version() {
        let empty = VariantDictionary::parse(&[0, 1, 0]).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.write().unwrap().unwrap(), [0, 1, 0]);
        let newer = VariantDictionary::parse(&[7, 1, 0]).unwrap();
        assert!(newer.is_empty());
        assert_eq!(newer.write().unwrap().unwrap(), [7, 1, 0]);
    }

    #[test]
    fn set_replaces_or_appends() {
        let mut dictionary = VariantDictionary::new();
        dictionary.set("a", VariantValue::Bool(true));
        dictionary.set("b", VariantValue::UInt32(1));
        dictionary.set("a", VariantValue::UInt32(2));
        let names: Vec<&str> = dictionary.iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(dictionary.get("a"), Some(&VariantValue::UInt32(2)));
        assert_eq!(dictionary.get("c"), None);
    }

    #[test]
    fn malformed_dictionaries() {
        let good = dictionary(&[item(0x04, b"abc", &[1, 2, 3, 4]), item(0x42, b"d", &[5])]);
        assert!(VariantDictionary::parse(&good).is_ok());
        for len in 0..good.len() {
            assert_eq!(VariantDictionary::parse(&good[..len]), Err(Malformed));
        }
        let mut longer = good.clone();
        longer.push(0);
        let mut other_version = good.clone();
        other_version[1] = 2;
        let mut negative = good.clone();
        negative[6] = 0x80;
        let bad = [
            longer,
            other_version,
            negative,
            dictionary(&[item(0x04, b"a", &[1, 2, 3])]),
            dictionary(&[item(0x05, b"a", &[1, 2, 3, 4])]),
            dictionary(&[item(0x08, b"a", &[2])]),
            dictionary(&[item(0x08, b"a", &[])]),
            dictionary(&[item(0x18, b"a", &[0xFF])]),
            dictionary(&[item(0x18, &[0xFF], b"a")]),
        ];
        for data in bad {
            assert_eq!(VariantDictionary::parse(&data), Err(Malformed), "{data:?}");
        }
        let many = dictionary(&vec![item(0x42, b"", b""); MAX_ITEMS + 1]);
        assert_eq!(VariantDictionary::parse(&many), Err(Malformed));
    }
}
