//! The blocks that protect the payload against changes.
//!
//! KDBX 4 stores the encrypted payload in blocks with an HMAC. They are
//! checked before anything is decrypted. KDBX 3.1 stores blocks with a plain
//! hash inside the encrypted payload.

use super::{
    compression::as_u64,
    keys::HmacKeys,
    limits::{LimitKind, check},
    reader::{ByteReader, stored_size},
};
use crate::{
    crypto::{hmac_sha256, hmac_sha256_matches, sha256},
    error::{Damage, Error, Result},
    secret::SecretBytes,
};

/// Size of the blocks that are written.
const BLOCK_SIZE: usize = 1 << 20;

/// Size of a hash or an HMAC.
const HASH_LEN: usize = 32;

/// Checks every block of KDBX 4 and joins their contents. The second value
/// is what follows the last block.
///
/// # Errors
///
/// [`Damage::BlockFrame`] if a block is broken off, has a negative size or if
/// the closing block is missing, and [`Damage::BlockHash`] if an HMAC does
/// not match.
pub(super) fn join_authenticated<'a>(
    data: &'a [u8],
    keys: &HmacKeys,
) -> Result<(SecretBytes, &'a [u8])> {
    let mut reader = ByteReader::new(data);
    // Never more than the data that is really there.
    let mut out = SecretBytes::with_capacity(data.len())?;
    for index in 0u64.. {
        let frame = Error::Damaged(Damage::BlockFrame(index));
        let block = reader
            .array::<HASH_LEN>()
            .zip(reader.sized_bytes())
            .zip(Some(index.to_le_bytes()));
        let Some(((hmac, content), number)) = block else {
            return Err(frame);
        };
        let size = stored_size(content).ok_or(frame)?;
        if !hmac_sha256_matches(&keys.block(index), &[&number, &size, content], &hmac) {
            return Err(Error::Damaged(Damage::BlockHash(index)));
        }
        if content.is_empty() {
            break;
        }
        out.extend(content)?;
    }
    Ok((out, reader.rest()))
}

/// Appends `payload` in blocks of KDBX 4 with the closing block.
///
/// # Errors
///
/// [`Error::LimitExceeded`] if the file becomes larger than `maximum`, and
/// [`Error::OutOfMemory`].
pub(super) fn split_authenticated(
    out: &mut Vec<u8>,
    payload: &[u8],
    keys: &HmacKeys,
    maximum: u64,
) -> Result<()> {
    let frame_len = HASH_LEN + size_of::<i32>();
    let frames = payload.len().div_ceil(BLOCK_SIZE).saturating_add(1);
    let len = frames
        .saturating_mul(frame_len)
        .saturating_add(payload.len());
    check(
        LimitKind::FileSize,
        as_u64(out.len().saturating_add(len)),
        maximum,
    )?;
    out.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)?;
    for (index, content) in (0u64..).zip(payload.chunks(BLOCK_SIZE).chain([&[][..]])) {
        let size = stored_size(content).ok_or(Error::OutOfMemory)?;
        let number = index.to_le_bytes();
        out.extend(hmac_sha256(&keys.block(index), &[&number, &size, content]));
        out.extend(size);
        out.extend(content);
    }
    Ok(())
}

/// Checks every block of KDBX 3.1 and moves their contents together, so that
/// `payload` afterwards holds only them. The blocks begin at `start`; what
/// comes before is dropped. Returns whether anything followed the last block.
///
/// # Errors
///
/// [`Damage::BlockFrame`] if a block is broken off, has the wrong number or
/// a negative size or if the closing block is missing, and
/// [`Damage::BlockHash`] if a hash does not match.
pub(super) fn join_hashed(payload: &mut SecretBytes, start: usize) -> Result<bool> {
    let mut from = start;
    let mut to = 0;
    for index in 0u64.. {
        let frame = Error::Damaged(Damage::BlockFrame(index));
        let mut reader = ByteReader::new(payload.expose().get(from..).unwrap_or_default());
        let block = reader
            .u32()
            .zip(reader.array::<HASH_LEN>())
            .zip(reader.sized_bytes());
        let Some(((number, hash), content)) = block else {
            return Err(frame);
        };
        if u64::from(number) != index {
            return Err(frame);
        }
        let len = content.len();
        // The hash of the closing block is all zeros.
        let expected = if len == 0 {
            [0; HASH_LEN]
        } else {
            sha256(&[content])
        };
        if hash != expected {
            return Err(Error::Damaged(Damage::BlockHash(index)));
        }
        let end = from.saturating_add(reader.position());
        if len == 0 {
            from = end;
            break;
        }
        // A block moves only towards the front, so nothing unread is lost.
        payload
            .expose_mut()
            .copy_within(end.saturating_sub(len)..end, to);
        to = to.saturating_add(len);
        from = end;
    }
    let trailing = from < payload.len();
    payload.truncate(to);
    Ok(trailing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authenticated(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        split_authenticated(&mut out, payload, &HmacKeys::for_test(), u64::MAX).unwrap();
        out
    }

    fn hashed(contents: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for (index, content) in (0u32..).zip(contents.iter().chain([&&[][..]])) {
            out.extend(index.to_le_bytes());
            out.extend(if content.is_empty() {
                [0; 32]
            } else {
                sha256(&[content])
            });
            out.extend(stored_size(content).unwrap());
            out.extend(*content);
        }
        out
    }

    fn join_4(data: &[u8]) -> Result<(Vec<u8>, usize)> {
        join_authenticated(data, &HmacKeys::for_test())
            .map(|(payload, rest)| (payload.expose().to_vec(), rest.len()))
    }

    fn join_3(data: &[u8], start: usize) -> Result<(Vec<u8>, bool)> {
        let mut payload = SecretBytes::copy_of(data).unwrap();
        let trailing = join_hashed(&mut payload, start)?;
        Ok((payload.expose().to_vec(), trailing))
    }

    #[test]
    fn authenticated_blocks_come_back() {
        for len in [0, 1, BLOCK_SIZE - 1, BLOCK_SIZE, 2 * BLOCK_SIZE + 3] {
            let payload: Vec<u8> = (0..len).map(|i| (i / 3) as u8).collect();
            let blocks = len.div_ceil(BLOCK_SIZE) + 1;
            let stream = authenticated(&payload);
            assert_eq!(stream.len(), len + blocks * 36);
            assert_eq!(join_4(&stream), Ok((payload, 0)));
        }
    }

    #[test]
    fn hashed_blocks_come_back() {
        let contents: [&[u8]; 3] = [b"first", b"2", &[3; 70_000]];
        let mut stream = vec![9; 32];
        stream.extend(hashed(&contents));
        assert_eq!(join_3(&stream, 32), Ok((contents.concat(), false)));
        stream.push(0);
        assert_eq!(join_3(&stream, 32), Ok((contents.concat(), true)));
        assert_eq!(join_3(&hashed(&[]), 0), Ok((Vec::new(), false)));
    }

    #[test]
    fn data_behind_the_last_block_is_reported() {
        let mut stream = authenticated(b"abc");
        stream.extend([1, 2]);
        assert_eq!(join_4(&stream), Ok((b"abc".to_vec(), 2)));
    }

    #[test]
    fn a_stream_cut_anywhere_is_damaged() {
        let stream = authenticated(b"some content");
        for len in 0..stream.len() {
            let index = u64::from(len >= 36 + 12);
            assert_eq!(
                join_4(&stream[..len]),
                Err(Error::Damaged(Damage::BlockFrame(index)))
            );
        }
        let stream = hashed(&[b"some content"]);
        for len in 0..stream.len() {
            let index = u64::from(len >= 40 + 12);
            assert_eq!(
                join_3(&stream[..len], 0),
                Err(Error::Damaged(Damage::BlockFrame(index)))
            );
        }
        assert_eq!(
            join_3(&stream, stream.len() + 1),
            Err(Error::Damaged(Damage::BlockFrame(0)))
        );
    }

    /// Every bit counts: hash, size and content of every block including the
    /// closing one.
    #[test]
    fn a_changed_bit_is_noticed() {
        let stream = authenticated(b"content");
        for bit in 0..stream.len() * 8 {
            let mut changed = stream.clone();
            changed[bit / 8] ^= 1 << (bit % 8);
            assert!(join_4(&changed).is_err(), "bit {bit}");
        }
        let stream = hashed(&[b"content"]);
        for bit in 0..stream.len() * 8 {
            let mut changed = stream.clone();
            changed[bit / 8] ^= 1 << (bit % 8);
            assert!(join_3(&changed, 0).is_err(), "bit {bit}");
        }
    }

    #[test]
    fn blocks_cannot_change_places_or_be_left_out() {
        let block = |payload: &[u8]| {
            let stream = authenticated(payload);
            stream[..stream.len() - 36].to_vec()
        };
        let first = block(&vec![1; BLOCK_SIZE]);
        let both = authenticated(&[vec![1; BLOCK_SIZE], vec![2; 5]].concat());
        let second = &both[first.len()..];
        assert_eq!(both[..first.len()], first);
        assert_eq!(join_4(second), Err(Error::Damaged(Damage::BlockHash(0))));
        let twice = [&first[..], &both].concat();
        assert_eq!(join_4(&twice), Err(Error::Damaged(Damage::BlockHash(1))));
    }

    #[test]
    fn impossible_sizes() {
        for size in [-1, i32::MIN, i32::MAX, 13] {
            let mut stream = authenticated(b"some content");
            stream[32..36].copy_from_slice(&i32::to_le_bytes(size));
            let error = join_4(&stream).unwrap_err();
            // One byte more than the content is there in the next block.
            let expected = if size == 13 {
                Damage::BlockHash(0)
            } else {
                Damage::BlockFrame(0)
            };
            assert_eq!(error, Error::Damaged(expected));

            let mut stream = hashed(&[b"some content"]);
            stream[36..40].copy_from_slice(&i32::to_le_bytes(size));
            assert_eq!(join_3(&stream, 0).unwrap_err(), Error::Damaged(expected));
        }
    }

    #[test]
    fn the_file_does_not_grow_beyond_the_limit() {
        let mut out = vec![0; 10];
        let keys = HmacKeys::for_test();
        let result = split_authenticated(&mut out, &[0; 100], &keys, 100);
        assert!(matches!(
            result,
            Err(Error::LimitExceeded {
                limit: LimitKind::FileSize,
                ..
            })
        ));
        assert_eq!(split_authenticated(&mut out, &[0; 100], &keys, 182), Ok(()));
        assert_eq!(out.len(), 182);
    }
}
