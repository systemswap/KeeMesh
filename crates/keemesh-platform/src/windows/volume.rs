//! What stands behind a folder: a disk, a server or a program.

use std::{
    ffi::OsString,
    fs::File,
    io,
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::Path,
};

use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FILE_REMOTE_PROTOCOL_INFO, FileRemoteProtocolInfo, GetFinalPathNameByHandleW,
        VOLUME_NAME_NT,
    },
};

use super::{file_number::information, open_for_a_look};
use crate::files::Medium;

/// The disks of the computer and what is connected to it, in the names that the
/// system itself uses. Encrypted disks and memory sticks are among them. Programs that
/// offer a drive have another name, also if they call their file system "FAT32".
const DISK: &str = r"\Device\HarddiskVolume";

/// Everything that is reached over a network.
const NETWORK: &str = r"\Device\Mup\";

/// The numbers of the protocols SMB and NFS, as in `wnnc.h`.
const SMB: u32 = 0x0002_0000;
const NFS: u32 = 0x0042_0000;

/// The medium of a file or folder.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn medium_of(path: &Path) -> io::Result<Medium> {
    // A letter for a folder of a server leads to the server, and a folder into which a
    // drive is mounted leads to the drive.
    let file = open_for_a_look(path, false)?;
    let Some(name) = name_in_system(&file) else {
        return Ok(Medium::Unknown);
    };
    let protocol = || information(&file, FileRemoteProtocolInfo).ok();
    Ok(by_name(&name, || {
        protocol().map(|found: FILE_REMOTE_PROTOCOL_INFO| found.Protocol)
    }))
}

fn by_name(name: &str, protocol: impl Fn() -> Option<u32>) -> Medium {
    if name.starts_with(DISK) {
        Medium::ThisDevice
    } else if name.starts_with(NETWORK) && protocol().is_some_and(|it| [SMB, NFS].contains(&it)) {
        Medium::Server
    } else {
        // Other protocols are programs that keep a copy of what the server has.
        Medium::Unknown
    }
}

/// The path with the name of the device in front, such as
/// `\Device\HarddiskVolume2\folder`.
fn name_in_system(file: &File) -> Option<String> {
    let handle = HANDLE(file.as_raw_handle());
    let mut name = vec![0; 128];
    loop {
        // SAFETY: The handle belongs to `file` and is open. The system writes no more
        // than the place has room for.
        #[allow(unsafe_code)]
        let size = unsafe { GetFinalPathNameByHandleW(handle, &mut name, VOLUME_NAME_NT) };
        let size = usize::try_from(size).ok().filter(|size| *size > 0)?;
        if let Some(name) = name.get(..size) {
            return Some(OsString::from_wide(name).to_string_lossy().into_owned());
        }
        // The size that is needed, with the zero at the end. A path has a limit.
        if size > 1 << 16 {
            return None;
        }
        name.resize(size, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    #[test]
    fn only_a_disk_is_this_device() {
        let smb = || Some(SMB);
        for (name, expected) in [
            (r"\Device\HarddiskVolume3\a", Medium::ThisDevice),
            (r"\Device\Mup\server\share\a", Medium::Server),
            (r"\Device\Volume{0}\a", Medium::Unknown),
            (r"\Device\ImDisk0\a", Medium::Unknown),
            (r"\Device\CdRom0\a", Medium::Unknown),
            ("", Medium::Unknown),
        ] {
            assert_eq!(by_name(name, smb), expected, "{name}");
        }
        // WebDAV, and a program that does not say what it is.
        for protocol in [Some(0x002E_0000), None] {
            let medium = by_name(r"\Device\Mup\server\share", || protocol);
            assert_eq!(medium, Medium::Unknown);
        }
    }

    #[test]
    fn a_name_can_be_longer_than_expected() {
        let folder = TestFolder::new();
        for length in [1, 150] {
            let path = folder.path().join("a".repeat(length));
            std::fs::create_dir(&path).unwrap();
            let name = name_in_system(&open_for_a_look(&path, false).unwrap()).unwrap();
            assert!(name.starts_with(r"\Device\"), "{name}");
            assert!(
                name.ends_with(&format!(r"\{}", "a".repeat(length))),
                "{name}"
            );
        }
    }
}
