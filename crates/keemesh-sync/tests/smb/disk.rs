//! The files of a server, in memory, and who has them open.
//!
//! What a server has to do here is taken from [MS-SMB2] and [MS-FSA]. That real
//! servers do the same is not shown here.

use std::collections::BTreeMap;

use keemesh_sync::target::Control;
use smb2::{
    msg::create::{CreateDisposition, CreateRequest},
    types::flags::FileAccessMask as Access,
};

use crate::support::control::User;

/// The time of the server at the beginning: 2027-01-31 14:05:59 UTC.
pub(crate) const NOW: u64 = 116_444_736_000_000_000 + 1_801_404_359 * SECOND;
pub(crate) const SECOND: u64 = 10_000_000;

pub(crate) mod status {
    pub(crate) const SUCCESS: u32 = 0;
    pub(crate) const NO_MORE_FILES: u32 = 0x8000_0006;
    pub(crate) const INVALID_PARAMETER: u32 = 0xC000_000D;
    pub(crate) const END_OF_FILE: u32 = 0xC000_0011;
    pub(crate) const ACCESS_DENIED: u32 = 0xC000_0022;
    pub(crate) const NAME_INVALID: u32 = 0xC000_0033;
    pub(crate) const NAME_NOT_FOUND: u32 = 0xC000_0034;
    pub(crate) const NAME_COLLISION: u32 = 0xC000_0035;
    pub(crate) const PATH_NOT_FOUND: u32 = 0xC000_003A;
    pub(crate) const SHARING_VIOLATION: u32 = 0xC000_0043;
    pub(crate) const DELETE_PENDING: u32 = 0xC000_0056;
    pub(crate) const LOGON_FAILURE: u32 = 0xC000_006D;
    pub(crate) const DISK_FULL: u32 = 0xC000_007F;
    pub(crate) const IS_A_DIRECTORY: u32 = 0xC000_00BA;
    pub(crate) const NOT_SUPPORTED: u32 = 0xC000_00BB;
    pub(crate) const BAD_NETWORK_NAME: u32 = 0xC000_00CC;
    pub(crate) const NOT_A_DIRECTORY: u32 = 0xC000_0103;
    pub(crate) const FILE_CLOSED: u32 = 0xC000_0128;
    pub(crate) const SESSION_DELETED: u32 = 0xC000_0203;
}

/// The result of a request to the disk, or the reason of a refusal.
pub(crate) type Done<T> = Result<T, u32>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) content: Vec<u8>,
    pub(crate) number: u64,
    pub(crate) modified: u64,
    pub(crate) changed: u64,
    /// Changes by reading, as on a real server.
    pub(crate) accessed: u64,
    /// Whether everything that was written is on the disk.
    pub(crate) is_flushed: bool,
}

#[derive(Debug, Clone)]
struct Handle {
    session: u64,
    /// The number of the file. `None` for a folder.
    file: Option<u64>,
    path: String,
    access: u32,
    sharing: u32,
    /// What is still to be listed.
    list: Option<Vec<String>>,
}

#[derive(Debug, Default)]
pub(crate) struct Disk {
    /// The files by their paths. Upper and lower case count here, which is
    /// stricter than Windows.
    pub(crate) files: BTreeMap<String, File>,
    /// The folders by their paths. The share itself is always there.
    pub(crate) folders: Vec<String>,
    handles: BTreeMap<u64, Handle>,
    /// The numbers of files that vanish as soon as nobody has them open.
    doomed: Vec<u64>,
    number: u64,
    pub(crate) now: u64,
    /// If it is there, the time goes on as it does for this user.
    pub(crate) clock: Option<User>,
    /// So many bytes still fit.
    pub(crate) space: Option<usize>,
    pub(crate) is_read_only: bool,
    /// Writes at most so many bytes at once and says so.
    pub(crate) most_at_once: Option<usize>,
    /// Whether the files have numbers.
    pub(crate) has_no_numbers: bool,
    /// Whether it says that a name is missing when a folder is.
    pub(crate) is_vague: bool,
}

const READS: u32 = Access::FILE_READ_DATA;
const WRITES: u32 = Access::FILE_WRITE_DATA | Access::FILE_APPEND_DATA;

impl Disk {
    pub(crate) fn new() -> Self {
        Self {
            now: NOW,
            number: 1000,
            ..Self::default()
        }
    }

    pub(crate) fn now(&self) -> u64 {
        let passed = self
            .clock
            .as_ref()
            .map(|user| user.uptime().as_nanos() / 100);
        self.now + passed.map_or(0, |passed| u64::try_from(passed).unwrap())
    }

    pub(crate) fn put(&mut self, path: &str, content: &[u8]) {
        self.number += 1;
        let now = self.now();
        let file = File {
            content: content.to_vec(),
            number: self.number,
            modified: now,
            changed: now,
            accessed: now,
            is_flushed: true,
        };
        self.files.insert(path.to_owned(), file);
    }

    pub(crate) fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|file| file.content.as_slice())
    }

    /// The paths and contents of all files.
    pub(crate) fn contents(&self) -> BTreeMap<String, Vec<u8>> {
        let files = self.files.iter();
        files
            .map(|(path, file)| (path.clone(), file.content.clone()))
            .collect()
    }

    /// Whether anybody has anything open.
    pub(crate) fn is_in_use(&self) -> bool {
        !self.handles.is_empty()
    }

    /// Opens a file for somebody else than the client.
    pub(crate) fn hold(&mut self, path: &str, access: u32, sharing: u32) -> u64 {
        let file = Some(self.files[path].number);
        self.enter(Handle {
            session: u64::MAX,
            file,
            path: path.to_owned(),
            access,
            sharing,
            list: None,
        })
    }

    fn enter(&mut self, handle: Handle) -> u64 {
        self.number += 1;
        self.handles.insert(self.number, handle);
        self.number
    }

    /// Closes everything that a session has open.
    pub(crate) fn end_session(&mut self, session: u64) {
        let handles = self.handles.iter();
        let ended = handles.filter(|(_, handle)| handle.session == session);
        let ended: Vec<u64> = ended.map(|(number, _)| *number).collect();
        for handle in ended {
            self.close(handle).unwrap();
        }
    }

    fn parent_is_there(&self, path: &str) -> bool {
        path.rsplit_once('\\')
            .is_none_or(|(parent, _)| self.folders.iter().any(|folder| folder == parent))
    }

    pub(crate) fn open(&mut self, request: &CreateRequest, session: u64) -> Done<(u64, bool)> {
        let path = request.name.as_str();
        let pieces = path.split('\\');
        for piece in pieces.filter(|_| !path.is_empty()) {
            let is_wrong = piece.is_empty()
                || matches!(piece, "." | "..")
                || piece.contains(['/', ':', '*', '?', '"', '<', '>', '|', '\0']);
            if is_wrong {
                return Err(status::NAME_INVALID);
            }
        }
        if !self.parent_is_there(path) {
            return Err(if self.is_vague {
                status::NAME_NOT_FOUND
            } else {
                status::PATH_NOT_FOUND
            });
        }
        let is_folder = path.is_empty() || self.folders.iter().any(|folder| folder == path);
        let wants_folder = request.create_options & 1 != 0;
        let access = request.desired_access.bits();
        if is_folder || wants_folder {
            if !is_folder {
                return Err(if self.files.contains_key(path) {
                    status::NOT_A_DIRECTORY
                } else {
                    status::NAME_NOT_FOUND
                });
            }
            if !wants_folder {
                return Err(status::IS_A_DIRECTORY);
            }
            let handle = self.enter(Handle {
                session,
                file: None,
                path: path.to_owned(),
                access,
                sharing: request.share_access.0,
                list: None,
            });
            return Ok((handle, false));
        }
        assert_ne!(request.create_options & 0x40, 0, "a file or a folder?");
        if self.is_read_only && access & (WRITES | Access::DELETE) != 0 {
            return Err(status::ACCESS_DENIED);
        }
        let is_new = !self.files.contains_key(path);
        match (request.create_disposition, is_new) {
            (CreateDisposition::FileOpen, true) => return Err(status::NAME_NOT_FOUND),
            (CreateDisposition::FileCreate, false) => return Err(status::NAME_COLLISION),
            (CreateDisposition::FileOpen, false)
            | (CreateDisposition::FileCreate | CreateDisposition::FileOpenIf, true) => {}
            (CreateDisposition::FileOpenIf, false) => {}
            (other, _) => panic!("nobody needs {other:?}"),
        }
        if is_new {
            if self.space == Some(0) {
                return Err(status::DISK_FULL);
            }
            self.put(path, b"");
        }
        let number = self.files[path].number;
        if self.doomed.contains(&number) {
            return Err(status::DELETE_PENDING);
        }
        let sharing = request.share_access.0;
        let others = self.handles.values();
        let mut others = others.filter(|other| other.file == Some(number));
        if others.any(|other| collides(access, other.sharing) || collides(other.access, sharing)) {
            return Err(status::SHARING_VIOLATION);
        }
        let handle = self.enter(Handle {
            session,
            file: Some(number),
            path: path.to_owned(),
            access,
            sharing,
            list: None,
        });
        Ok((handle, is_new))
    }

    pub(crate) fn close(&mut self, handle: u64) -> Done<()> {
        let handle = self.handles.remove(&handle).ok_or(status::FILE_CLOSED)?;
        let Some(number) = handle.file else {
            return Ok(());
        };
        let is_open = self.handles.values().any(|it| it.file == Some(number));
        if !is_open && self.doomed.contains(&number) {
            self.doomed.retain(|it| *it != number);
            self.files.retain(|_, file| file.number != number);
        }
        Ok(())
    }

    fn handle(&self, handle: u64, access: u32) -> Done<&Handle> {
        let handle = self.handles.get(&handle).ok_or(status::FILE_CLOSED)?;
        if handle.access & access != access {
            return Err(status::ACCESS_DENIED);
        }
        Ok(handle)
    }

    fn file(&mut self, handle: u64, access: u32) -> Done<&mut File> {
        let number = self.handle(handle, access)?.file;
        let mut files = self.files.values_mut();
        let file = files.find(|file| Some(file.number) == number);
        file.ok_or(status::INVALID_PARAMETER)
    }

    /// The file behind a handle. `None` for a folder.
    pub(crate) fn opened(&self, handle: u64) -> Option<&File> {
        let number = self.handles.get(&handle)?.file?;
        self.files.values().find(|file| file.number == number)
    }

    /// Whether the file behind a handle is going to vanish.
    pub(crate) fn is_doomed(&self, handle: u64) -> bool {
        let file = self.opened(handle);
        file.is_some_and(|file| self.doomed.contains(&file.number))
    }

    /// Whether something was written that is not on the disk yet, and that is to
    /// stay.
    pub(crate) fn is_unfinished(&self, handle: u64) -> bool {
        let can_write = self.handle(handle, Access::FILE_WRITE_DATA).is_ok();
        let is_flushed = self.opened(handle).is_none_or(|file| file.is_flushed);
        can_write && !is_flushed && !self.is_doomed(handle)
    }

    pub(crate) fn number_of(&mut self, handle: u64) -> Done<u64> {
        if self.has_no_numbers {
            return Ok(u64::MAX);
        }
        Ok(self.file(handle, Access::FILE_READ_ATTRIBUTES)?.number)
    }

    pub(crate) fn read(&mut self, handle: u64, offset: u64, length: u32) -> Done<Vec<u8>> {
        let now = self.now();
        let file = self.file(handle, READS)?;
        file.accessed = now + 1;
        let start = usize::try_from(offset).unwrap();
        let end = start + usize::try_from(length).unwrap();
        if start >= file.content.len() {
            return Err(status::END_OF_FILE);
        }
        Ok(file.content[start..end.min(file.content.len())].to_vec())
    }

    pub(crate) fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Done<usize> {
        let data = &data[..data.len().min(self.most_at_once.unwrap_or(usize::MAX))];
        let (now, space) = (self.now(), self.space);
        let file = self.file(handle, WRITES)?;
        let start = usize::try_from(offset).unwrap();
        let end = start + data.len();
        let more = end.saturating_sub(file.content.len());
        if space.is_some_and(|space| more > space) {
            return Err(status::DISK_FULL);
        }
        file.content.resize(file.content.len() + more, 0);
        file.content[start..end].copy_from_slice(data);
        file.modified = now;
        file.changed = now;
        file.is_flushed = false;
        self.space = space.map(|space| space - more);
        Ok(data.len())
    }

    pub(crate) fn flush(&mut self, handle: u64) -> Done<()> {
        self.file(handle, WRITES)?.is_flushed = true;
        Ok(())
    }

    pub(crate) fn set_size(&mut self, handle: u64, size: u64) -> Done<()> {
        let now = self.now();
        let file = self.file(handle, WRITES)?;
        file.content.resize(usize::try_from(size).unwrap(), 0);
        file.modified = now;
        file.changed = now;
        file.is_flushed = false;
        Ok(())
    }

    pub(crate) fn mark_deleted(&mut self, handle: u64) -> Done<()> {
        let number = self.file(handle, Access::DELETE)?.number;
        self.doomed.push(number);
        Ok(())
    }

    pub(crate) fn rename(&mut self, handle: u64, path: &str, replaces: bool) -> Done<()> {
        let number = self.file(handle, Access::DELETE)?.number;
        if self.doomed.contains(&number) {
            return Err(status::DELETE_PENDING);
        }
        if !self.parent_is_there(path) {
            return Err(status::PATH_NOT_FOUND);
        }
        if let Some(existing) = self.files.get(path) {
            if !replaces {
                return Err(status::NAME_COLLISION);
            }
            // Whoever has it open has to allow that it is deleted.
            let mut others = self.handles.values();
            let is_held = |other: &Handle| {
                other.file == Some(existing.number) && collides(Access::DELETE, other.sharing)
            };
            if others.any(is_held) {
                return Err(status::ACCESS_DENIED);
            }
        }
        let now = self.now();
        let mut files = self.files.iter();
        let (old, _) = files.find(|(_, file)| file.number == number).unwrap();
        let old = old.clone();
        let mut file = self.files.remove(&old).unwrap();
        file.changed = now;
        self.files.insert(path.to_owned(), file);
        Ok(())
    }

    /// Whoever lists a folder gets everything once more.
    pub(crate) fn list_again(&mut self) {
        for handle in self.handles.values_mut() {
            handle.list = None;
        }
    }

    /// Nobody expects a flush any more for what was written up to now.
    pub(crate) fn forgive(&mut self) {
        for file in self.files.values_mut() {
            file.is_flushed = true;
        }
    }

    /// The next entries of a folder, as many as fit.
    pub(crate) fn list(&mut self, handle: u64, room: usize) -> Done<Vec<u8>> {
        let folder = self.handle(handle, READS)?.path.clone();
        let inside = |path: &str| {
            let name = if folder.is_empty() {
                path
            } else {
                path.strip_prefix(&folder)?.strip_prefix('\\')?
            };
            (!name.contains('\\')).then(|| name.to_owned())
        };
        let mut all = vec![".".to_owned(), "..".to_owned()];
        all.extend(self.folders.iter().filter_map(|path| inside(path)));
        all.extend(self.files.keys().filter_map(|path| inside(path)));
        let left = self.handles.get_mut(&handle).unwrap();
        let left = left.list.get_or_insert(all);
        if left.is_empty() {
            return Err(status::NO_MORE_FILES);
        }
        let mut entries: Vec<Vec<u8>> = Vec::new();
        let mut used = 0;
        while let Some(name) = left.first() {
            let path = if folder.is_empty() {
                name.clone()
            } else {
                format!("{folder}\\{name}")
            };
            let entry = entry(name, self.files.get(&path));
            if used + entry.len() > room {
                break;
            }
            used += entry.len();
            entries.push(entry);
            left.remove(0);
        }
        let count = entries.len();
        for entry in &mut entries[..count - 1] {
            let length = u32::try_from(entry.len()).unwrap();
            entry[..4].copy_from_slice(&length.to_le_bytes());
        }
        Ok(entries.concat())
    }
}

/// Whether somebody with this access is not allowed to have the file open.
fn collides(access: u32, sharing: u32) -> bool {
    [(READS, 1), (WRITES, 2), (Access::DELETE, 4)]
        .iter()
        .any(|(kind, allowed)| access & kind != 0 && sharing & allowed == 0)
}

fn entry(name: &str, file: Option<&File>) -> Vec<u8> {
    let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut entry = vec![0; 8];
    let modified = file.map_or(NOW, |file| file.modified);
    for time in [NOW, NOW, modified, NOW] {
        entry.extend(time.to_le_bytes());
    }
    let size = file.map_or(0, |file| u64::try_from(file.content.len()).unwrap());
    entry.extend(size.to_le_bytes());
    entry.extend(size.next_multiple_of(4096).to_le_bytes());
    entry.extend(if file.is_some() { 0x20_u32 } else { 0x10 }.to_le_bytes());
    entry.extend(u32::try_from(name.len()).unwrap().to_le_bytes());
    entry.extend(name);
    entry.resize(entry.len().next_multiple_of(8), 0);
    entry
}
