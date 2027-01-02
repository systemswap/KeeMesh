//! Who may do what with a file.

use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle},
};

use windows::Win32::{
    Foundation::HANDLE,
    Security::{
        DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, INHERITED_ACE,
        OBJECT_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        SE_DACL_PROTECTED, SetKernelObjectSecurity, UNPROTECTED_DACL_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{
        FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        READ_CONTROL, ReOpenFile, WRITE_DAC,
    },
};

use super::system_error;

/// The list of rights that somebody has given to a file itself.
///
/// Usually a file has only what its folder passes on to all files in it. Then there is
/// nothing to keep: a new file gets the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccessList {
    /// A security descriptor in the form that is one block of memory. The numbers are
    /// only there because the system wants to have it at a multiple of their size.
    descriptor: Vec<u32>,
    /// The folder passes nothing on to this file.
    is_protected: bool,
}

impl AccessList {
    /// The list of an open file, or `None` if it has none of its own or the file system
    /// knows none.
    pub(crate) fn of(file: &File) -> Option<Self> {
        let handle = HANDLE(file.as_raw_handle());
        let descriptor = security_of(handle, DACL_SECURITY_INFORMATION).ok()?;
        let bytes: Vec<u8> = descriptor
            .iter()
            .flat_map(|part| part.to_le_bytes())
            .collect();
        let found = Entries::of(&bytes)?;
        (found.is_protected || found.has_own).then_some(Self {
            descriptor,
            is_protected: found.is_protected,
        })
    }

    /// Gives a file this list, exactly as it is.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub(crate) fn apply(&self, file: &File) -> io::Result<()> {
        let everybody = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let access = (WRITE_DAC | READ_CONTROL).0;
        let inheritance = if self.is_protected {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            UNPROTECTED_DACL_SECURITY_INFORMATION
        };
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: The handle belongs to `file` and is open. The second one belongs to
        // nobody else and is closed once, with `again`. The descriptor came from the
        // system and nobody has changed it.
        #[allow(unsafe_code)]
        unsafe {
            // Whoever writes a file cannot change its rights with the same handle.
            let again = ReOpenFile(handle, access, everybody, FILE_FLAGS_AND_ATTRIBUTES(0));
            let again = File::from_raw_handle(again.map_err(system_error)?.0);
            SetKernelObjectSecurity(
                HANDLE(again.as_raw_handle()),
                DACL_SECURITY_INFORMATION | inheritance,
                PSECURITY_DESCRIPTOR(self.descriptor.as_ptr().cast_mut().cast()),
            )
            .map_err(system_error)
        }
    }
}

/// A part of what the system knows of the rights to something, as a security descriptor. Nobody
/// else may close the handle meanwhile.
///
/// # Errors
///
/// The errors of the system.
pub(super) fn security_of(
    handle: HANDLE,
    what: OBJECT_SECURITY_INFORMATION,
) -> io::Result<Vec<u32>> {
    let mut size = 0;
    // SAFETY: Without a place, the system only tells the size. For a handle that is not open it
    // returns an error.
    #[allow(unsafe_code)]
    let _ = unsafe { GetKernelObjectSecurity(handle, what.0, None, 0, &raw mut size) };
    let room = usize::try_from(size).map_err(|_| io::ErrorKind::OutOfMemory)?;
    let mut descriptor = vec![0_u32; room.div_ceil(4)];
    let place = PSECURITY_DESCRIPTOR(descriptor.as_mut_ptr().cast());
    // SAFETY: As above, and the place has room for `size` bytes.
    #[allow(unsafe_code)]
    unsafe { GetKernelObjectSecurity(handle, what.0, Some(place), size, &raw mut size) }
        .map_err(system_error)?;
    Ok(descriptor)
}

/// What is in a security descriptor (MS-DTYP, sections 2.4.2, 2.4.4.1, 2.4.5 and 2.4.6).
///
/// For a file on a server, the server has made it. Only one whose parts all lie in the
/// block is accepted: whoever gets the block after this reads as far as the lengths in it
/// say, and would otherwise take what lies behind it in the memory to the server.
struct Entries {
    is_protected: bool,
    /// Whether there is an entry that does not come from the folder.
    has_own: bool,
}

impl Entries {
    fn of(descriptor: &[u8]) -> Option<Self> {
        let short = |bytes: &[u8], at: usize| {
            let found = bytes.get(at..at + 2)?;
            Some(u16::from_le_bytes(found.try_into().ok()?))
        };
        // Where a part begins. Zero stands for a part that is not there.
        let start_of = |at: usize| {
            let start = descriptor.get(at..at + 4)?;
            usize::try_from(u32::from_le_bytes(start.try_into().ok()?)).ok()
        };
        // A list tells its own length, in a head of eight bytes.
        let list_at = |start: usize| {
            let list = descriptor.get(start..)?;
            list.get(..usize::from(short(list, 2)?).max(8))
        };
        let is_protected = short(descriptor, 2)? & SE_DACL_PROTECTED.0 != 0;
        // The owner and the group, which tell how many numbers they have.
        for start in [start_of(4)?, start_of(8)?] {
            if start != 0 {
                let id = descriptor.get(start..)?;
                id.get(..8 + 4 * usize::from(*id.get(1)?))?;
            }
        }
        let audit = start_of(12)?;
        if audit != 0 {
            list_at(audit)?;
        }
        let start = start_of(16)?;
        // No list at all: everybody may do everything. Nobody sets this by hand.
        if start == 0 {
            return None;
        }
        let list = list_at(start)?;
        let mut has_own = false;
        let mut entry = list.get(8..)?;
        for _ in 0..short(list, 4)? {
            has_own |= u32::from(*entry.get(1)?) & INHERITED_ACE.0 == 0;
            entry = entry.get(usize::from(short(entry, 2)?)..)?;
        }
        Some(Self {
            is_protected,
            has_own,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    const EVERYBODY: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    const WHOEVER_IS_SIGNED_IN: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 11, 0, 0, 0];
    const READING: u32 = 0x0012_0089;
    const ALL: u32 = 0x001F_01FF;
    /// That there is a list, and that it is in one block.
    const USUAL: u16 = 0x8004;

    /// A security descriptor with a list of flags, rights and people.
    fn descriptor(control: u16, entries: &[(u8, u32, [u8; 12])]) -> Vec<u8> {
        let size = u16::try_from(8 + entries.len() * 20).unwrap();
        let mut bytes = vec![1, 0];
        bytes.extend(control.to_le_bytes());
        bytes.extend([[0; 4], [0; 4], [0; 4], [20, 0, 0, 0]].concat());
        bytes.extend([2, 0]);
        bytes.extend(size.to_le_bytes());
        bytes.extend(u16::try_from(entries.len()).unwrap().to_le_bytes());
        bytes.extend([0, 0]);
        for (flags, rights, who) in entries {
            bytes.extend([0, *flags, 20, 0]);
            bytes.extend(rights.to_le_bytes());
            bytes.extend(who);
        }
        bytes
    }

    #[test]
    fn what_comes_from_the_folder_is_no_list_of_its_own() {
        let found = |bytes: &[u8]| Entries::of(bytes).map(|it| (it.is_protected, it.has_own));
        let from_folder = (0x10, READING, EVERYBODY);
        let own = (0, ALL, WHOEVER_IS_SIGNED_IN);
        assert_eq!(
            found(&descriptor(USUAL, &[from_folder])),
            Some((false, false))
        );
        assert_eq!(
            found(&descriptor(USUAL, &[from_folder, own])),
            Some((false, true))
        );
        assert_eq!(
            found(&descriptor(USUAL | 0x1000, &[own])),
            Some((true, true))
        );
        assert_eq!(found(&descriptor(USUAL | 0x1000, &[])), Some((true, false)));
        let whole = descriptor(USUAL, &[from_folder, own]);
        for length in 0..whole.len() - 20 {
            assert_eq!(found(&whole[..length]), None, "{length}");
        }
        assert_eq!(found(&[0; 20]), None);
    }

    /// The system reads as far as the lengths say, not as far as the block goes.
    #[test]
    fn a_list_that_is_longer_than_its_block_is_none() {
        let own = (0, ALL, WHOEVER_IS_SIGNED_IN);
        let usual = descriptor(USUAL, &[own]);
        let changed = |at: usize, value: &[u8]| {
            let mut bytes = usual.clone();
            bytes[at..at + value.len()].copy_from_slice(value);
            Entries::of(&bytes).is_some()
        };
        let size = u16::try_from(usual.len() - 20).unwrap();
        assert!(changed(22, &size.to_le_bytes()));
        for longer in [size + 1, size + 4, u16::MAX] {
            assert!(!changed(22, &longer.to_le_bytes()), "{longer}");
        }
        // The same for the owner, the group and the other list.
        let length = u32::try_from(usual.len()).unwrap();
        for at in [4, 8, 12] {
            // There is an identifier at 36, and a list at 20.
            assert!(changed(at, &[if at == 12 { 20 } else { 36 }, 0, 0, 0]));
            for outside in [length - 4, length, u32::MAX] {
                assert!(!changed(at, &outside.to_le_bytes()), "{at}: {outside}");
            }
        }
    }

    #[test]
    fn a_file_gets_the_list_of_another_one() {
        let folder = TestFolder::new();
        let create = |name: &str| File::create(folder.path().join(name)).unwrap();
        let (old, new) = (create("old"), create("new"));
        let bytes = descriptor(USUAL | 0x1000, &[(0, ALL, WHOEVER_IS_SIGNED_IN)]);
        let parts = bytes
            .chunks(4)
            .map(|part| u32::from_le_bytes(part.try_into().unwrap()));
        let list = AccessList {
            descriptor: parts.collect(),
            is_protected: true,
        };
        list.apply(&old).unwrap();
        let of_old = AccessList::of(&old).unwrap();
        assert_ne!(AccessList::of(&new), Some(of_old.clone()));
        of_old.apply(&new).unwrap();
        assert_eq!(AccessList::of(&new), Some(of_old));
    }
}
