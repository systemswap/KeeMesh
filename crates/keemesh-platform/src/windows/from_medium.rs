//! Reading a file past what the system keeps of it in memory.

use std::{
    fs::File,
    io::{self, Read},
    os::windows::{
        fs::FileExt,
        io::{AsRawHandle, FromRawHandle},
    },
};

use windows::Win32::{
    Foundation::{GENERIC_READ, HANDLE},
    Storage::FileSystem::{
        FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, ReOpenFile,
    },
};

/// Position, size and place in memory of every reading have to be multiples of the size
/// of a sector. The largest one that is in use is this one.
const SECTOR: usize = 4096;

/// Bytes that are read at once.
const SIZE: usize = 256 * SECTOR;

/// The content of a file as the medium has it, from the beginning on. For a file on a
/// server this is what the server has.
///
/// If the file system cannot do it, the file is read in the usual way.
#[derive(Debug)]
pub(crate) struct FromMedium<'a> {
    file: &'a File,
    direct: Option<File>,
    /// The next byte for the caller.
    position: u64,
    /// The file from `start` on, at a place that fits. It is longer than what fits.
    memory: Vec<u8>,
    start: u64,
    /// How much of it is there.
    size: usize,
}

impl<'a> FromMedium<'a> {
    pub(crate) fn new(file: &'a File) -> Self {
        Self {
            file,
            direct: without_memory(file).ok(),
            position: 0,
            memory: Vec::new(),
            start: 0,
            size: 0,
        }
    }

    /// What was read already from the next byte on.
    fn rest(&self) -> &[u8] {
        let skipped = self.position.checked_sub(self.start);
        let skipped = skipped.and_then(|skipped| usize::try_from(skipped).ok());
        let offset = offset(&self.memory);
        let read = self.memory.get(offset..offset + self.size);
        let read = read.unwrap_or_default();
        skipped
            .and_then(|skipped| read.get(skipped..))
            .unwrap_or_default()
    }

    /// Reads the part in which the next byte lies.
    fn fill(&mut self, direct: &File) -> io::Result<()> {
        if self.memory.is_empty() {
            self.memory.try_reserve_exact(SIZE + SECTOR)?;
            self.memory.resize(SIZE + SECTOR, 0);
        }
        self.size = 0;
        self.start = self.position - self.position % SECTOR as u64;
        let offset = offset(&self.memory);
        let place = self
            .memory
            .get_mut(offset..offset + SIZE)
            .unwrap_or_default();
        self.size = direct.seek_read(place, self.start)?;
        Ok(())
    }
}

/// Where the first sector begins in this memory.
fn offset(memory: &[u8]) -> usize {
    memory.as_ptr().align_offset(SECTOR)
}

impl Read for FromMedium<'_> {
    fn read(&mut self, place: &mut [u8]) -> io::Result<usize> {
        if self.rest().is_empty()
            && let Some(direct) = self.direct.take()
            && self.fill(&direct).is_ok()
        {
            self.direct = Some(direct);
        }
        let size = if self.direct.is_some() {
            let mut rest = self.rest();
            rest.read(place)?
        } else {
            self.file.seek_read(place, self.position)?
        };
        self.position += size as u64;
        Ok(size)
    }
}

/// The same file once more, so that nothing of it is kept in memory for this handle.
fn without_memory(file: &File) -> io::Result<File> {
    let everybody = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: The handle belongs to `file` and is open. The new one belongs to nobody
    // else, so it is closed once, with the new file.
    #[allow(unsafe_code)]
    unsafe {
        let handle = HANDLE(file.as_raw_handle());
        let again = ReOpenFile(handle, GENERIC_READ.0, everybody, FILE_FLAG_NO_BUFFERING);
        Ok(File::from_raw_handle(again.map_err(super::system_error)?.0))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::TestFolder;

    fn content(size: usize) -> Vec<u8> {
        (0..size).map(|n| (n * 7 % 251) as u8).collect()
    }

    #[test]
    fn the_content_is_that_of_the_file() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        for size in [
            0,
            1,
            SECTOR,
            SECTOR + 1,
            SIZE,
            SIZE + SECTOR + 7,
            3 * SIZE - 1,
        ] {
            let expected = content(size);
            fs::write(&path, &expected).unwrap();
            let file = File::open(&path).unwrap();
            let mut reader = FromMedium::new(&file);
            assert!(reader.direct.is_some());
            let mut found = Vec::new();
            reader.read_to_end(&mut found).unwrap();
            assert!(found == expected, "{size}");
            assert_eq!(reader.read(&mut [0]).unwrap(), 0);
            // Nothing has led to the usual way, and everything is a multiple of a sector.
            assert!(reader.direct.is_some(), "{size}");
            assert_eq!(reader.start % SECTOR as u64, 0);
            let place = reader.memory[offset(&reader.memory)..].as_ptr();
            assert_eq!(place as usize % SECTOR, 0);
            // Pieces that fit nowhere, and the usual way from the middle on.
            for is_direct in [true, false] {
                let mut reader = FromMedium::new(&file);
                let mut found = Vec::new();
                let mut piece = [0; 1021];
                loop {
                    let size = reader.read(&mut piece).unwrap();
                    if size == 0 {
                        break;
                    }
                    found.extend_from_slice(&piece[..size]);
                    if !is_direct && found.len() > size {
                        reader.direct = None;
                    }
                }
                assert!(found == expected, "{size} {is_direct}");
            }
        }
    }
}
