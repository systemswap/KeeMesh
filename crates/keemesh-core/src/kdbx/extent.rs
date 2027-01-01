//! Whether a file is there as a whole, as far as the bytes tell it without a key.

use super::reader::ByteReader;
use crate::signature;

/// The number of the header field that ends the header.
const END: u8 = 0;

/// Size of a hash or an HMAC.
const HASH_LEN: usize = 32;

/// Why a file cannot be followed to its end.
enum Problem {
    /// It ends before that.
    Cut,
    /// It is something else, or nobody can tell.
    Other,
}

/// Whether the file certainly ends before its content does, as if a transfer had
/// broken off. An empty file is one as well.
///
/// As of KDBX 4 the closing block tells where the content ends, and everything until
/// there has a size. In a file of KDBX 3.1 only the key tells that, so there the
/// answer is `false` once the header is complete. It is also `false` for what is no
/// database. Nothing is checked beyond the sizes: a file that is not cut off can be
/// damaged all the same.
#[must_use]
pub fn is_cut_off(file: &[u8]) -> bool {
    matches!(follow(file), Err(Problem::Cut))
}

fn follow(file: &[u8]) -> Result<(), Problem> {
    for (at, byte) in signature::COMMON.iter().chain(&signature::KDBX).enumerate() {
        if file.get(at).ok_or(Problem::Cut)? != byte {
            return Err(Problem::Other);
        }
    }
    let mut reader = ByteReader::new(file);
    take(&mut reader, signature::COMMON.len() + signature::KDBX.len())?;
    let version = reader.u16().zip(reader.u16());
    let (_, major) = version.ok_or(Problem::Cut)?;
    if !matches!(major, 3 | 4) {
        return Err(Problem::Other);
    }
    loop {
        let id = reader.u8().ok_or(Problem::Cut)?;
        if major == 3 {
            let size = reader.u16().ok_or(Problem::Cut)?;
            take(&mut reader, size.into())?;
        } else {
            sized(&mut reader)?;
        }
        if id == END {
            break;
        }
    }
    if major == 3 {
        return Err(Problem::Other);
    }
    // The hash of the header and its HMAC.
    take(&mut reader, 2 * HASH_LEN)?;
    loop {
        take(&mut reader, HASH_LEN)?;
        if sized(&mut reader)?.is_empty() {
            return Ok(());
        }
    }
}

fn take<'a>(reader: &mut ByteReader<'a>, len: usize) -> Result<&'a [u8], Problem> {
    reader.bytes(len).ok_or(Problem::Cut)
}

/// The bytes behind a size of 32 bits. A negative one comes from damage and not from
/// a cut.
fn sized<'a>(reader: &mut ByteReader<'a>) -> Result<&'a [u8], Problem> {
    let size = reader.array().map(i32::from_le_bytes).ok_or(Problem::Cut)?;
    take(reader, usize::try_from(size).map_err(|_| Problem::Other)?)
}
