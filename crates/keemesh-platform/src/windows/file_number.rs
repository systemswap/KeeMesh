//! What tells one file from all others on this computer.

use std::{fs::File, io, os::windows::io::AsRawHandle, ptr::from_mut};

use windows::Win32::{
    Foundation::{
        ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL,
        ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, HANDLE, WIN32_ERROR,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS,
        FileBasicInfo, FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    },
};

use super::system_error;

/// The number of a file, as [`number_of`] finds it.
pub(crate) struct FileNumber {
    /// The serial number of the volume.
    pub(crate) device: u64,
    /// The number of the file on it. The old file systems of memory sticks make it
    /// of the place in the folder, so there it is only good for files that exist
    /// at the same time.
    pub(crate) file: u128,
    /// When the content or the properties were changed, in steps of 100
    /// nanoseconds since 1601. 0 if the file system does not note it.
    pub(crate) changed: i64,
}

/// The number of an open file or folder, or `None` if its file system has no
/// numbers.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn number_of(file: &File) -> io::Result<Option<FileNumber>> {
    let basic: FILE_BASIC_INFO = information(file, FileBasicInfo)?;
    let (device, number) = match information::<FILE_ID_INFO>(file, FileIdInfo) {
        Ok(id) => (
            id.VolumeSerialNumber,
            u128::from_le_bytes(id.FileId.Identifier),
        ),
        // Many servers and simple file systems only know the older call. Both
        // calls give the same file two numbers, so a call that has failed for
        // another reason must not lead there.
        Err(error) if is_unknown_call(&error) => old_number(file)?,
        Err(error) => return Err(error),
    };
    // What stands for "none".
    let has_number = number != 0 && number != u128::from(u64::MAX) && number != u128::MAX;
    Ok(has_number.then_some(FileNumber {
        device,
        file: number,
        changed: basic.ChangeTime,
    }))
}

fn is_unknown_call(error: &io::Error) -> bool {
    [
        ERROR_CALL_NOT_IMPLEMENTED,
        ERROR_INVALID_FUNCTION,
        ERROR_INVALID_LEVEL,
        ERROR_INVALID_PARAMETER,
        ERROR_NOT_SUPPORTED,
    ]
    .iter()
    .any(|WIN32_ERROR(number)| error.raw_os_error() == Some(number.cast_signed()))
}

/// What the system knows of an open file. `T` has to be the structure that belongs to
/// the class.
pub(super) fn information<T: Default>(
    file: &File,
    class: FILE_INFO_BY_HANDLE_CLASS,
) -> io::Result<T> {
    let mut found = T::default();
    let size = u32::try_from(size_of::<T>()).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: The handle belongs to `file` and is open. The system writes at most
    // `size` bytes to the place, and that is its size. All callers name the class
    // whose structure `T` is, and it consists of numbers only.
    #[allow(unsafe_code)]
    unsafe {
        let place = from_mut(&mut found).cast();
        GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), class, place, size)
    }
    .map_err(system_error)?;
    Ok(found)
}

fn old_number(file: &File) -> io::Result<(u64, u128)> {
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: The handle belongs to `file` and is open, and the place has the type
    // that the call fills.
    #[allow(unsafe_code)]
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut found) }
        .map_err(system_error)?;
    let number = u128::from(found.nFileIndexHigh) << 32 | u128::from(found.nFileIndexLow);
    Ok((found.dwVolumeSerialNumber.into(), number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    /// Not every file system knows the newer call, so the older one is tried on its
    /// own.
    #[test]
    fn the_older_call_tells_files_apart_as_well() {
        let folder = TestFolder::new();
        let file = |name: &str| File::create(folder.path().join(name)).unwrap();
        let (one, other) = (file("one"), file("other"));
        let again = File::open(folder.path().join("one")).unwrap();
        let number = old_number(&one).unwrap();
        assert_eq!(number, old_number(&again).unwrap());
        assert_ne!(number, old_number(&other).unwrap());
        assert_eq!(number.0, old_number(&other).unwrap().0);
    }

    #[test]
    fn only_a_call_that_is_not_known_leads_to_the_older_one() {
        for (number, expected) in [(87, true), (50, true), (1, true), (5, false), (64, false)] {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(is_unknown_call(&error), expected, "{number}");
        }
    }
}
