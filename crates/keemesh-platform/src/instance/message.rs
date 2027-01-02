//! What two starts of the program say to each other.
//!
//! The request: [`KIND`], the version and the length of the rest as numbers of
//! four bytes with the lowest one first, then the mark of the desktop (empty
//! if there is none), the number of the files and their paths. Each text has
//! its length in bytes before it. A path is what the system has: a row of
//! bytes under Linux and of UTF-16 units with the lowest byte first under
//! Windows, and neither is always valid Unicode.
//!
//! The answer: [`KIND`] and one byte.
//!
//! Nothing in it is secret. Both sides treat what they read as hostile
//! (G-06): it has fixed limits and is refused as a whole if anything is wrong.

use std::{
    ffi::OsString,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{Request, StartError, StartMark};

/// Every message begins with it.
const KIND: [u8; 8] = *b"KeeMesh\n";

/// Grows with every change that an older program would not understand.
const VERSION: u32 = 1;

/// The most that a request can have after its length.
pub(super) const LARGEST: usize = 1 << 20;

/// The most files that one start can open.
pub(super) const MOST_FILES: usize = 1000;

/// What the running program answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    /// It does what is asked for.
    Taken = 1,
    /// It is about to end. Whoever asks can take its place then.
    Ending = 2,
    /// The request comes from another version, or it is damaged.
    NotUnderstood = 3,
}

/// Why there is no request.
#[derive(Debug)]
pub(super) enum Fault {
    /// It did not arrive.
    Lost,
    /// Something arrived that is not a request of this version.
    NotUnderstood,
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Self::Lost
    }
}

/// Writes a request.
///
/// # Errors
///
/// It is above the limits, or a path is not complete.
pub(super) fn request(request: &Request) -> Result<Vec<u8>, StartError> {
    if request.files.iter().any(|file| !file.is_absolute()) {
        return Err(StartError::UnknownFolder);
    }
    let mark = request.mark.as_ref().map_or("", StartMark::as_str);
    let mut body = Vec::new();
    put(&mut body, mark.as_bytes())?;
    body.extend(number(request.files.len())?);
    for file in &request.files {
        put(&mut body, &bytes_of(file))?;
    }
    if request.files.len() > MOST_FILES || body.len() > LARGEST {
        return Err(StartError::TooManyFiles);
    }
    let mut message = KIND.to_vec();
    message.extend(VERSION.to_le_bytes());
    message.extend(number(body.len())?);
    message.append(&mut body);
    Ok(message)
}

/// The path as it goes over to the other program.
#[cfg(unix)]
fn bytes_of(path: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

#[cfg(windows)]
fn bytes_of(path: &Path) -> Vec<u8> {
    let units = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str());
    units.flat_map(u16::to_le_bytes).collect()
}

/// The path from the other program. `None` for a zero in it, which no path has,
/// and for what is no path at all.
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    let text: OsString = std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec());
    (!bytes.contains(&0)).then(|| text.into())
}

#[cfg(windows)]
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    let (units, rest) = bytes.as_chunks();
    let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    let text: OsString = std::os::windows::ffi::OsStringExt::from_wide(&units);
    (rest.is_empty() && !units.contains(&0)).then(|| text.into())
}

fn number(value: usize) -> Result<[u8; 4], StartError> {
    let value = u32::try_from(value).map_err(|_| StartError::TooManyFiles)?;
    Ok(value.to_le_bytes())
}

fn put(body: &mut Vec<u8>, text: &[u8]) -> Result<(), StartError> {
    body.extend(number(text.len())?);
    body.extend(text);
    Ok(())
}

/// Reads a request.
pub(super) fn read_request(source: &mut impl Read) -> Result<Request, Fault> {
    read_kind(source)?;
    if read_number(source)? != VERSION {
        return Err(Fault::NotUnderstood);
    }
    let length = usize::try_from(read_number(source)?).unwrap_or(usize::MAX);
    if length > LARGEST {
        return Err(Fault::NotUnderstood);
    }
    let mut body = Vec::new();
    body.try_reserve_exact(length)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    body.resize(length, 0);
    source.read_exact(&mut body)?;
    parse(&body).ok_or(Fault::NotUnderstood)
}

fn read_kind(source: &mut impl Read) -> Result<(), Fault> {
    let mut kind = [0; KIND.len()];
    source.read_exact(&mut kind)?;
    if kind == KIND {
        Ok(())
    } else {
        Err(Fault::NotUnderstood)
    }
}

fn read_number(source: &mut impl Read) -> io::Result<u32> {
    let mut number = [0; 4];
    source.read_exact(&mut number)?;
    Ok(u32::from_le_bytes(number))
}

/// The request in a body. `None` if anything in it is wrong.
fn parse(mut body: &[u8]) -> Option<Request> {
    let mark = match take(&mut body)? {
        [] => None,
        mark => Some(StartMark::new(str::from_utf8(mark).ok()?)?),
    };
    let count = usize::try_from(read_number(&mut body).ok()?).ok()?;
    if count > MOST_FILES {
        return None;
    }
    let mut files = Vec::new();
    for _ in 0..count {
        let path = path_of(take(&mut body)?);
        // The working folder of the other program is not known here.
        files.push(path.filter(|path| path.is_absolute())?);
    }
    body.is_empty().then_some(Request { files, mark })
}

/// The next text with its length before it.
fn take<'a>(body: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = usize::try_from(read_number(body).ok()?).ok()?;
    let (text, rest) = body.split_at_checked(length)?;
    *body = rest;
    Some(text)
}

/// Writes an answer.
pub(super) fn answer(answer: Answer) -> [u8; 9] {
    let mut message = [answer as u8; 9];
    let (kind, _) = message.split_at_mut(KIND.len());
    kind.copy_from_slice(&KIND);
    message
}

/// Reads an answer. `None` if there is no valid one.
pub(super) fn read_answer(source: &mut impl Read) -> Option<Answer> {
    read_kind(source).ok()?;
    let mut code = [0];
    source.read_exact(&mut code).ok()?;
    [Answer::Taken, Answer::Ending, Answer::NotUnderstood]
        .into_iter()
        .find(|answer| *answer as u8 == code[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A complete path of the system with this end.
    fn path(end: &str) -> PathBuf {
        Path::new(if cfg!(windows) { r"C:\" } else { "/" }).join(end)
    }

    /// A name that is no Unicode, as the system allows it.
    fn odd_name() -> OsString {
        #[cfg(unix)]
        return std::os::unix::ffi::OsStringExt::from_vec(b"tw\n\xff o.kdbx".to_vec());
        #[cfg(windows)]
        return std::os::windows::ffi::OsStringExt::from_wide(&[0x74, 0xD800, 0x6F]);
    }

    fn example() -> Request {
        Request {
            files: vec![path("one.kdbx"), path("b").join(odd_name())],
            mark: StartMark::new("mark_TIME1"),
        }
    }

    fn read(message: &[u8]) -> Result<Request, Fault> {
        read_request(&mut &*message)
    }

    #[test]
    fn a_request_arrives_as_it_was() {
        for request in [example(), Request::default()] {
            let message = super::request(&request).unwrap();
            let read = read(&message).unwrap();
            assert!(read == request, "{read:?}");
        }
    }

    #[test]
    fn nothing_above_the_limits_is_sent() {
        let many = |count| Request {
            files: vec![path("a"); count],
            mark: None,
        };
        assert!(read(&request(&many(MOST_FILES)).unwrap()).unwrap() == many(MOST_FILES));
        let long = Request {
            files: vec![path(&"x".repeat(LARGEST))],
            mark: None,
        };
        for refused in [many(MOST_FILES + 1), long] {
            assert_eq!(request(&refused), Err(StartError::TooManyFiles));
        }
    }

    #[test]
    fn a_path_without_its_folder_is_not_sent() {
        let relative = Request {
            files: vec!["one.kdbx".into()],
            mark: None,
        };
        assert_eq!(request(&relative), Err(StartError::UnknownFolder));
    }

    /// The number of the files and the lengths are changed to these values.
    const NUMBERS: [u32; 6] = [0, 1, 2, 7, u32::MAX / 2, u32::MAX];

    #[test]
    fn a_damaged_request_is_refused() {
        let message = request(&example()).unwrap();
        // Cut off anywhere, it has not arrived.
        for end in 0..message.len() {
            let result = read(&message[..end]);
            assert!(matches!(result, Err(Fault::Lost)), "{end}: {result:?}");
        }
        let refused = |message: &[u8], what: &str| {
            let result = read(message);
            assert!(
                matches!(result, Err(Fault::NotUnderstood)),
                "{what}: {result:?}"
            );
        };
        // Another kind, another version, more than the limit.
        for place in 0..12 {
            let mut other = message.clone();
            other[place] ^= 1;
            refused(&other, &format!("byte {place}"));
        }
        let mut large = message.clone();
        large[12..16].copy_from_slice(&(LARGEST as u32 + 1).to_le_bytes());
        refused(&large, "too large");
        // The length of the mark, the number of the files, the lengths of the
        // two paths.
        let first = bytes_of(&example().files[0]).len();
        for place in [16, 30, 34, 38 + first] {
            let before = u32::from_le_bytes(message[place..place + 4].try_into().unwrap());
            for number in NUMBERS.into_iter().filter(|number| *number != before) {
                let mut other = message.clone();
                other[place..place + 4].copy_from_slice(&number.to_le_bytes());
                refused(&other, &format!("{number} at {place}"));
            }
        }
        // Something behind the last path.
        let mut longer = message.clone();
        longer.push(b'x');
        let length = u32::try_from(longer.len() - 16).unwrap();
        longer[12..16].copy_from_slice(&length.to_le_bytes());
        refused(&longer, "a rest");
    }

    /// A partner that does not keep to what [`request`] refuses to send.
    #[test]
    fn wrong_texts_are_refused() {
        let body = |mark: &[u8], file: &[u8]| {
            let mut body = Vec::new();
            put(&mut body, mark).unwrap();
            body.extend(1_u32.to_le_bytes());
            put(&mut body, file).unwrap();
            body
        };
        let file = |name: &str| bytes_of(&path(name));
        assert!(parse(&body(b"mark", &file("a"))).is_some());
        let relative = bytes_of(Path::new("a"));
        assert_eq!(parse(&body(b"mark", &relative)), None, "a relative path");
        assert_eq!(parse(&body(b"mark", b"")), None, "an empty path");
        assert_eq!(parse(&body(b"mark", &file("a\0b"))), None, "a zero");
        assert_eq!(
            parse(&body(b"ma\0rk", &file("a"))),
            None,
            "a zero in the mark"
        );
        assert_eq!(
            parse(&body(b"ma\xffrk", &file("a"))),
            None,
            "no text as mark"
        );
        #[cfg(windows)]
        {
            let mut half = file("a");
            half.push(b'x');
            assert_eq!(parse(&body(b"mark", &half)), None, "half a unit");
        }
    }

    #[test]
    fn only_a_valid_answer_counts() {
        for expected in [Answer::Taken, Answer::Ending, Answer::NotUnderstood] {
            let message = answer(expected);
            assert_eq!(read_answer(&mut message.as_slice()), Some(expected));
            assert_eq!(read_answer(&mut &message[..8]), None);
        }
        assert_eq!(read_answer(&mut b"KeeMesh\n\0".as_slice()), None);
        assert_eq!(read_answer(&mut b"KeeMesh\n\x04".as_slice()), None);
        assert_eq!(read_answer(&mut b"KEEMESH\n\x01".as_slice()), None);
        assert_eq!(read_answer(&mut b"".as_slice()), None);
    }
}
