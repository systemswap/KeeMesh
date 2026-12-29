//! The shares of the server, and the pipe through which it says which ones there
//! are ([MS-SRVS], section 3.1.4.8, over [MS-RPCE]).

use std::collections::BTreeMap;

use smb2::types::FileId;

use super::{
    disk::{Done, status},
    server::SHARE,
};

/// The share that every server has for questions to itself.
const PIPES: &str = "IPC$";
/// The pipe for questions about shares.
const PIPE: &str = "srvsvc";
/// The number of the pipe while it is open. No file has it.
const HANDLE: u64 = 0x00FF_0000_0000;

/// The kinds of shares ([MS-SRVS], section 2.2.2.4).
pub(crate) mod kind {
    pub(crate) const DISK: u32 = 0;
    pub(crate) const PRINTER: u32 = 1;
    pub(crate) const PIPES: u32 = 3;
    pub(crate) const SPECIAL: u32 = 0x8000_0000;
}

pub(crate) struct Shares {
    /// The names and the kinds. All of them have the same files.
    pub(crate) all: Vec<(String, u32)>,
    /// What the server says instead of telling them.
    pub(crate) refuses_with: Option<u32>,
    /// The shares to which somebody has gone, one after the other.
    pub(crate) visited: Vec<String>,
    /// The numbers of the shares that somebody is in.
    open: BTreeMap<u32, String>,
    last: u32,
    /// What the pipe says next.
    answer: Vec<u8>,
}

impl Shares {
    pub(crate) fn new() -> Self {
        Self {
            all: vec![(SHARE.to_owned(), kind::DISK)],
            refuses_with: None,
            visited: Vec::new(),
            open: BTreeMap::new(),
            last: 6,
            answer: Vec::new(),
        }
    }

    /// Somebody goes to a share. Returns whether it is the one with the pipes.
    pub(crate) fn enter(&mut self, path: &str) -> Done<bool> {
        let name = path.strip_prefix("\\\\127.0.0.1\\");
        let name = name.ok_or(status::BAD_NETWORK_NAME)?;
        if name != PIPES {
            let mut names = self.all.iter().map(|(name, _)| name);
            names
                .find(|own| *own == name)
                .ok_or(status::BAD_NETWORK_NAME)?;
            self.visited.push(name.to_owned());
        }
        self.last += 1;
        self.open.insert(self.last, name.to_owned());
        Ok(name == PIPES)
    }

    /// The number of the share to which somebody has gone last.
    pub(crate) fn last(&self) -> u32 {
        self.last
    }

    pub(crate) fn leave(&mut self, number: u32) {
        self.open.remove(&number);
    }

    pub(crate) fn is_open(&self, number: u32) -> bool {
        self.open.contains_key(&number)
    }

    /// Opens the pipe, if it is this one.
    pub(crate) fn open(&mut self, path: &str) -> Option<Done<FileId>> {
        let file = FileId {
            persistent: !HANDLE,
            volatile: HANDLE,
        };
        (path == PIPE).then(|| self.refuses_with.map_or(Ok(file), Err))
    }

    pub(crate) fn is_pipe(file: FileId) -> bool {
        file.volatile == HANDLE
    }

    /// Hears a question.
    pub(crate) fn hear(&mut self, question: &[u8]) {
        self.answer = match question[2] {
            // Which questions are possible?
            11 => agreement(),
            0 => {
                assert_eq!(question[22], 15, "the number of the question");
                answer(&self.all)
            }
            kind => panic!("nobody needs {kind}"),
        };
    }

    pub(crate) fn say(&mut self, most: u32) -> Vec<u8> {
        assert!(self.answer.len() <= usize::try_from(most).unwrap());
        std::mem::take(&mut self.answer)
    }
}

/// A message with its head.
fn message(kind: u8, content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(16 + content.len()).unwrap();
    let mut message = vec![5, 0, kind, 3, 0x10, 0, 0, 0];
    message.extend(length.to_le_bytes());
    message.extend([0, 0, 1, 0, 0, 0]);
    message.extend(content);
    message
}

fn agreement() -> Vec<u8> {
    let mut content = vec![0xB8, 0x10, 0xB8, 0x10, 1, 0, 0, 0];
    // No second address, and one answer: yes.
    content.extend([0; 4]);
    content.extend([1, 0, 0, 0]);
    content.extend([0; 24]);
    message(12, &content)
}

fn answer(shares: &[(String, u32)]) -> Vec<u8> {
    let count = u32::try_from(shares.len()).unwrap();
    let mut numbers = vec![1, 1, 1, count, 1, count];
    for (_, kind) in shares {
        numbers.extend([1, *kind, 1]);
    }
    let mut content: Vec<u8> = numbers.into_iter().flat_map(u32::to_le_bytes).collect();
    for text in shares.iter().flat_map(|(name, _)| [name, "a remark"]) {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let length = u32::try_from(units.len()).unwrap();
        content.extend([length, 0, length].into_iter().flat_map(u32::to_le_bytes));
        content.extend(units.into_iter().flat_map(u16::to_le_bytes));
        content.resize(content.len().next_multiple_of(4), 0);
    }
    content.extend([count, 0, 0].into_iter().flat_map(u32::to_le_bytes));
    let length = u32::try_from(content.len()).unwrap();
    let start = [&length.to_le_bytes()[..], &[0; 4]].concat();
    message(2, &[start, content].concat())
}
