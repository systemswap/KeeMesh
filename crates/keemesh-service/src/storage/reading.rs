//! Reading a file that other programs may write at the same time.

use std::{
    fs::{File, Metadata},
    io::{self, Read},
    path::Path,
    thread,
    time::Duration,
};

use keemesh_platform::files::{FileStamp, from_medium};

use super::compare::open_only_file;

/// How often a file is looked at again if it changes all the time.
pub(super) const ROUNDS: u32 = 5;

/// How long a missing file may take to come back, and how long another program
/// may take to complete a file. Some programs, the original among them, save by
/// deleting the old file and renaming the new one.
pub(crate) const GRACE: Duration = Duration::from_millis(300);

/// Bytes that are read at once.
const PIECE: u64 = 1 << 20;

/// What was read.
#[derive(Debug)]
pub(crate) struct Reading {
    pub(crate) content: Vec<u8>,
    pub(crate) file: File,
    /// The metadata before the content was read.
    pub(crate) metadata: Metadata,
    /// Whether nobody has touched the file while it was read. If somebody has,
    /// the content may be a mixture.
    pub(crate) is_settled: bool,
}

/// Reads a file until nobody touches it while it is read, but not more often
/// than [`ROUNDS`]. At most `limit` bytes and one more are read, so that the
/// caller notices a file that is too large.
///
/// `next` is asked before every piece. `other` runs each time the end of the
/// file was reached.
///
/// # Errors
///
/// The errors of the system and of `next`, [`io::ErrorKind::IsADirectory`] or
/// [`io::ErrorKind::InvalidInput`] if it is no file, and
/// [`io::ErrorKind::OutOfMemory`].
pub(crate) fn read_settled(
    path: &Path,
    limit: u64,
    next: &dyn Fn() -> io::Result<()>,
    other: &dyn Fn(),
) -> io::Result<Reading> {
    let mut round = 0;
    loop {
        round += 1;
        let file = open_only_file(path)?;
        let (metadata, before) = (file.metadata()?, FileStamp::of(&file)?);
        let content = read_content(&file, &metadata, limit, next)?;
        other();
        let is_settled = before == FileStamp::of(&file)?;
        if is_settled || round == ROUNDS {
            return Ok(Reading {
                content,
                file,
                metadata,
                is_settled,
            });
        }
        thread::sleep(GRACE);
    }
}

/// Reads a file without ever asking for memory that may not be there. What is read
/// comes from the medium: for what was just written, it is the proof.
fn read_content(
    file: &File,
    metadata: &Metadata,
    limit: u64,
    next: &dyn Fn() -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let most = limit.saturating_add(1);
    let mut content = Vec::new();
    reserve(&mut content, metadata.len().min(most))?;
    let mut file = from_medium(file).take(most);
    loop {
        next()?;
        let room = content.capacity().saturating_sub(content.len());
        let size = if room == 0 {
            // Usually this is the end, which needs no more room.
            let mut probe = [0; 64];
            let size = file.read(&mut probe)?;
            let probe = probe.get(..size).unwrap_or_default();
            if !probe.is_empty() {
                reserve(&mut content, PIECE)?;
                content.extend_from_slice(probe);
            }
            size
        } else {
            let room = u64::try_from(room).unwrap_or(PIECE);
            let mut piece = file.by_ref().take(PIECE.min(room));
            piece.read_to_end(&mut content)?
        };
        if size == 0 {
            return Ok(content);
        }
    }
}

fn reserve(content: &mut Vec<u8>, size: u64) -> io::Result<()> {
    let size = usize::try_from(size).map_err(|_| io::ErrorKind::OutOfMemory)?;
    let result = content.try_reserve_exact(size);
    result.map_err(|_| io::ErrorKind::OutOfMemory.into())
}
