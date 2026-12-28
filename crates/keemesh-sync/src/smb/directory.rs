//! Reads what a server says about the content of a folder.
//!
//! The library has a reader for this as well. It allows entries that lie within
//! each other, and with those a small answer can become a very long list.

use super::{clock::moment, names::is_name};
use crate::target::{Listed, Result, TargetError};

/// So many files and folders are read. A folder with a database never has as
/// many, and every one of them needs memory and time.
const MOST: usize = 50_000;

/// The length of an entry without its name ([MS-FSCC], section 2.4.10).
const FIXED: usize = 64;

/// The mark of a folder among the attributes.
const IS_FOLDER: u32 = 0x10;

/// The files and folders in a folder, as far as they are known.
#[derive(Debug, Default)]
pub(super) struct Items {
    pub(super) items: Vec<Listed>,
    /// How many entries there were, with those that were left out. Without this, a
    /// server could go on for ever.
    seen: usize,
}

impl Items {
    /// Reads a part of the list and appends the files and folders in it.
    ///
    /// Names that are none are left out: the folder itself and the one above it,
    /// which are part of every list, and everything that could lead out of the
    /// folder.
    ///
    /// # Errors
    ///
    /// * [`TargetError::TooLarge`] if there are more than [`MOST`], or if there is
    ///   no memory for them,
    /// * [`TargetError::Refused`] if the answer makes no sense.
    pub(super) fn read(&mut self, part: &[u8]) -> Result<()> {
        let mut rest = part;
        loop {
            let (entry, next) = Entry::read(rest).ok_or(TargetError::Refused)?;
            self.seen = self.seen.saturating_add(1);
            if self.seen > MOST {
                return Err(TargetError::TooLarge);
            }
            if let Some(item) = entry.item() {
                self.items
                    .try_reserve(1)
                    .map_err(|_| TargetError::TooLarge)?;
                self.items.push(item);
            }
            let Some(next) = next else {
                return Ok(());
            };
            rest = next;
        }
    }
}

struct Entry<'a> {
    modified: u64,
    size: u64,
    attributes: u32,
    /// UTF-16 with the lower byte first.
    name: &'a [u8],
}

impl<'a> Entry<'a> {
    /// The first entry, and everything after it if there is another one.
    fn read(bytes: &'a [u8]) -> Option<(Self, Option<&'a [u8]>)> {
        let next = usize::try_from(number(bytes, 0)?).ok()?;
        let length = usize::try_from(number(bytes, 60)?).ok()?;
        let entry = Self {
            modified: long_number(bytes, 24)?,
            size: long_number(bytes, 40)?,
            attributes: number(bytes, 56)?,
            name: bytes.get(FIXED..)?.get(..length)?,
        };
        let next = match next {
            0 => None,
            // The next one begins behind this one.
            next if next >= FIXED.checked_add(length)? => Some(bytes.get(next..)?),
            _ => return None,
        };
        Some((entry, next))
    }

    fn item(&self) -> Option<Listed> {
        let (units, rest) = self.name.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let units = units.iter().map(|unit| u16::from_le_bytes(*unit));
        let name: String = char::decode_utf16(units)
            .collect::<core::result::Result<_, _>>()
            .ok()?;
        let is_folder = self.attributes & IS_FOLDER != 0;
        is_name(&name).then(|| Listed {
            name,
            is_folder,
            size: (!is_folder).then_some(self.size),
            modified: moment(self.modified),
        })
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*bytes))
}

fn long_number(bytes: &[u8], at: usize) -> Option<u64> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u64::from_le_bytes(*bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::Moment;

    /// 1970, in the steps of SMB.
    const START: u64 = 116_444_736_000_000_000;

    /// An entry that says that the next one begins after `next` bytes.
    fn entry(name: &[u16], attributes: u32, next: u32) -> Vec<u8> {
        let mut entry = Vec::new();
        entry.extend_from_slice(&next.to_le_bytes());
        entry.extend_from_slice(&[0; 4 + 16]);
        entry.extend_from_slice(&(START + 50_000_000).to_le_bytes());
        entry.extend_from_slice(&[0; 8]);
        entry.extend_from_slice(&7_u64.to_le_bytes());
        entry.extend_from_slice(&[0xFF; 8]);
        entry.extend_from_slice(&attributes.to_le_bytes());
        entry.extend_from_slice(&u32::try_from(name.len() * 2).unwrap().to_le_bytes());
        entry.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        entry
    }

    fn list(names: &[&str]) -> Vec<u8> {
        let mut list = Vec::new();
        for (number, name) in names.iter().enumerate() {
            let name: Vec<u16> = name.encode_utf16().collect();
            let length = (FIXED + name.len() * 2).next_multiple_of(8);
            let is_last = number + 1 == names.len();
            let next = if is_last {
                0
            } else {
                u32::try_from(length).unwrap()
            };
            let mut entry = entry(&name, 0x20, next);
            entry.resize(length, 0);
            list.extend(entry);
        }
        list
    }

    fn names(part: &[u8]) -> Result<Vec<String>> {
        let mut list = Items::default();
        list.read(part)?;
        Ok(list.items.into_iter().map(|item| item.name).collect())
    }

    #[test]
    fn files_and_folders() {
        let name: Vec<u16> = "Müsli".encode_utf16().collect();
        for (attributes, is_folder, size) in [
            (0x20, false, Some(7)),
            (0x80, false, Some(7)),
            (0x10, true, None),
            (0x430, true, None),
        ] {
            let mut list = Items::default();
            list.read(&entry(&name, attributes, 0)).unwrap();
            let expected = Listed {
                name: "Müsli".to_owned(),
                is_folder,
                size,
                modified: Moment::new(5, 0),
            };
            assert_eq!(list.items, [expected]);
        }
        let all = [".", "..", "a.kdbx", "b c", "日本"];
        assert_eq!(names(&list(&all)).unwrap(), all[2..]);
        assert_eq!(names(&list(&["."])).unwrap(), [""; 0]);
    }

    /// Whatever a server says, nothing gets out that leads out of the folder.
    #[test]
    fn names_that_are_none_are_left_out() {
        let bad = ["../a", "..\\a", "a\\b", "a/b", "C:", "a\0", "", "a.", "a:b"];
        let mut all = bad.to_vec();
        all.push("last");
        assert_eq!(names(&list(&all)).unwrap(), ["last"]);
        // Half a character, and half a unit.
        assert_eq!(names(&entry(&[0xD83D], 0, 0)).unwrap(), [""; 0]);
        let mut odd = entry(&[0x61, 0x62], 0, 0);
        odd[60] = 3;
        assert_eq!(names(&odd).unwrap(), [""; 0]);
    }

    #[test]
    fn entries_within_each_other() {
        let name = [0x61; 4];
        for (next, is_right) in [(72, true), (71, false), (64, false), (1, false), (8, false)] {
            let mut list = entry(&name, 0, next);
            list.extend(entry(&name, 0, 0));
            assert_eq!(names(&list).is_ok(), is_right, "{next}");
        }
        // Behind the end.
        for next in [73, 136, u32::MAX] {
            assert_eq!(names(&entry(&name, 0, next)), Err(TargetError::Refused));
        }
    }

    #[test]
    fn lists_that_end_too_early() {
        let whole = list(&["a.kdbx", "b.kdbx"]);
        // The last entry is filled up, and nobody needs that.
        let needed = whole.len() - 4;
        for end in 0..whole.len() {
            assert_eq!(names(&whole[..end]).is_ok(), end >= needed, "{end}");
        }
    }

    /// Also if none of them is one that can be used.
    #[test]
    fn too_many_files() {
        for name in ["a", "."] {
            let part = list(&[name; 500]);
            let mut list = Items::default();
            for _ in 0..MOST / 500 {
                list.read(&part).unwrap();
            }
            assert_eq!(list.read(&part), Err(TargetError::TooLarge));
            let expected = if name == "a" { MOST } else { 0 };
            assert_eq!(list.items.len(), expected);
        }
    }
}
