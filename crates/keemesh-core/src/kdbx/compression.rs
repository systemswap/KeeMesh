//! The compression of the payload.

use core::hint::black_box;
use std::io::{self, BufRead, ErrorKind, Read};

use flate2::{Compress, Crc, FlushCompress, Status, bufread::GzDecoder};

use super::limits::{LimitKind, check};
use crate::{
    crypto::{Control, NoControl},
    error::{Damage, Error, Result},
    secret::SecretBytes,
};

/// Most bytes that are unpacked in one step.
const STEP: usize = 1 << 16;

/// How the payload is compressed (KDBX-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compression {
    /// Not at all.
    None,
    /// GZip (RFC 1952).
    GZip,
}

impl Compression {
    /// The number in the outer header.
    #[must_use]
    pub fn id(self) -> u32 {
        match self {
            Compression::None => 0,
            Compression::GZip => 1,
        }
    }

    /// The method with this number.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownCompression`] if there is none.
    pub fn from_id(id: u32) -> Result<Self> {
        match id {
            0 => Ok(Compression::None),
            1 => Ok(Compression::GZip),
            other => Err(Error::UnknownCompression(other)),
        }
    }
}

/// Reads the unpacked payload from the decrypted one.
///
/// A few kilobytes can unpack to gigabytes. The payload is therefore unpacked
/// piece by piece, and memory grows only with what has really been unpacked.
/// As soon as there is more than the limit allows, reading ends with an error
/// (KDBX-07).
pub(crate) struct PayloadReader<'a> {
    source: Source<'a>,
    /// Bytes unpacked so far. Never more than `maximum`.
    unpacked: u64,
    maximum: u64,
}

enum Source<'a> {
    Plain(&'a [u8]),
    GZip(Box<Unpacker<'a>>),
}

/// The decoder of the library. Its window holds up to 32 KiB of the payload,
/// for a small database all of it, and is overwritten on release (KDBX-08).
struct Unpacker<'a>(GzDecoder<Packed<'a>>);

impl Drop for Unpacker<'_> {
    fn drop(&mut self) {
        // The library fills its window with zeros when it starts anew. The
        // compiler has to assume that they are read: it could leave out what
        // is only written before the memory is released.
        self.0.reset(Packed::new(&[]));
        black_box(&self.0);
    }
}

/// The packed data, handed to the decoder in pieces.
///
/// The decoder makes its tables anew for every block, which can be ten bits
/// long and unpack to nothing or to a single letter. 256 MiB of such blocks
/// take minutes. No limit can tell them from the blocks of a program that
/// packs badly, so the caller is asked before every piece whether to go on
/// (KDBX-07). A piece takes less than a tenth of a second.
struct Packed<'a> {
    data: &'a [u8],
    control: &'a dyn Control,
    is_cancelled: bool,
}

impl<'a> Packed<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            control: &NoControl,
            is_cancelled: false,
        }
    }
}

impl BufRead for Packed<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.is_cancelled = self.control.is_cancelled();
        if self.is_cancelled {
            return Err(ErrorKind::Other.into());
        }
        Ok(self.data.get(..STEP).unwrap_or(self.data))
    }

    fn consume(&mut self, count: usize) {
        self.data = self.data.get(count..).unwrap_or_default();
    }
}

impl Read for Packed<'_> {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        let count = self.fill_buf()?.read(target)?;
        self.consume(count);
        Ok(count)
    }
}

impl<'a> PayloadReader<'a> {
    pub(crate) fn new(compression: Compression, data: &'a [u8], maximum: u64) -> Self {
        let source = match compression {
            Compression::None => Source::Plain(data),
            Compression::GZip => {
                Source::GZip(Box::new(Unpacker(GzDecoder::new(Packed::new(data)))))
            }
        };
        Self {
            source,
            unpacked: 0,
            maximum,
        }
    }

    /// Asks this one whether to go on. Cancelling is [`Error::Cancelled`].
    pub(crate) fn asking(mut self, control: &'a dyn Control) -> Self {
        if let Source::GZip(decoder) = &mut self.source {
            decoder.0.get_mut().control = control;
        }
        self
    }

    fn is_cancelled(&self) -> bool {
        matches!(&self.source, Source::GZip(decoder) if decoder.0.get_ref().is_cancelled)
    }

    /// Counts what other readers have unpacked before, so that one limit
    /// holds for all of them together.
    pub(crate) fn continuing(mut self, unpacked: u64) -> Self {
        self.unpacked = unpacked;
        self
    }

    /// Number of bytes unpacked so far.
    pub(crate) fn unpacked(&self) -> u64 {
        self.unpacked
    }

    /// Unpacks up to `target.len()` bytes. Returns zero only at the end of
    /// the payload.
    fn read_some(&mut self, target: &mut [u8]) -> Result<usize> {
        let count = loop {
            let result = match &mut self.source {
                Source::Plain(data) => data.read(target),
                Source::GZip(decoder) => decoder.0.read(target),
            };
            match result {
                Ok(count) => break count,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) if self.is_cancelled() => return Err(Error::Cancelled),
                Err(_) => return Err(Error::Damaged(Damage::Compression)),
            }
        };
        let total = self.unpacked.saturating_add(as_u64(count));
        check(LimitKind::Payload, total, self.maximum)?;
        self.unpacked = total;
        Ok(count)
    }

    /// Fills `target`. Returns `false` if the payload ends before that.
    pub(super) fn fill(&mut self, mut target: &mut [u8]) -> Result<bool> {
        while !target.is_empty() {
            let count = self.read_some(target)?;
            if count == 0 {
                return Ok(false);
            }
            target = target.get_mut(count..).unwrap_or_default();
        }
        Ok(true)
    }

    /// The next `len` bytes, or `None` if the payload ends before that. The
    /// length comes from the file: more than the limit allows is refused at
    /// once, and memory is requested only for what is really there.
    ///
    /// At first that is twice as much as the packed data still takes. An
    /// attachment is mostly a picture or a document that hardly packs, so its
    /// buffer has the right size at once. One that grows would need up to
    /// twice the memory while it moves to a larger place.
    pub(super) fn bytes(&mut self, len: usize) -> Result<Option<SecretBytes>> {
        let end = self.unpacked.saturating_add(as_u64(len));
        check(LimitKind::Payload, end, self.maximum)?;
        let likely = self.packed_left().saturating_mul(2).max(STEP);
        let mut out = SecretBytes::with_capacity(len.min(likely))?;
        self.append(&mut out, len)?;
        Ok((out.len() == len).then_some(out))
    }

    /// Whether the next bytes are these. Nothing of them stays in memory. If
    /// they are others, the reader stands somewhere among them.
    pub(super) fn is_next(&mut self, mut expected: &[u8]) -> Result<bool> {
        let mut buffer = SecretBytes::new();
        buffer.extend_with_zeros(expected.len().min(STEP))?;
        while !expected.is_empty() {
            let step = expected.len().min(buffer.len());
            let (now, later) = expected.split_at(step);
            let target = buffer.expose_mut().get_mut(..step).unwrap_or_default();
            if !self.fill(target)? || target != now {
                return Ok(false);
            }
            expected = later;
        }
        Ok(true)
    }

    /// Everything up to the end of the payload.
    pub(crate) fn rest(&mut self) -> Result<SecretBytes> {
        // The buffer doubles from here on. Starting with a power of two, it
        // meets a limit that is one as well and never goes beyond it.
        let mut out = SecretBytes::with_capacity(STEP)?;
        self.append(&mut out, usize::MAX)?;
        Ok(out)
    }

    /// Appends up to `len` bytes, fewer only at the end of the payload.
    ///
    /// Every step goes through a small buffer. `out` therefore grows only for
    /// bytes that are there and within the limit. If it made room first, a
    /// payload that ends exactly at its capacity, or one that is too large,
    /// would need twice the memory for nothing.
    fn append(&mut self, out: &mut SecretBytes, len: usize) -> Result<()> {
        let mut buffer = SecretBytes::new();
        buffer.extend_with_zeros(len.min(STEP))?;
        let mut open = len;
        while open > 0 {
            let step = open.min(buffer.len());
            let target = buffer.expose_mut().get_mut(..step).unwrap_or_default();
            let count = self.read_some(target)?;
            if count == 0 {
                break;
            }
            out.extend(buffer.expose().get(..count).unwrap_or_default())?;
            open = open.saturating_sub(count);
        }
        Ok(())
    }

    /// Number of bytes that are not unpacked yet.
    fn packed_left(&self) -> usize {
        match &self.source {
            Source::Plain(data) => data.len(),
            Source::GZip(decoder) => decoder.0.get_ref().data.len(),
        }
    }

    /// Whether there is packed data behind the end of the payload.
    pub(super) fn has_trailing_data(&self) -> bool {
        self.packed_left() > 0
    }
}

/// Packs the payload that is written into it piece by piece.
pub(super) struct PayloadWriter {
    target: Target,
    unpacked: u64,
}

enum Target {
    Plain(SecretBytes),
    GZip(Box<Packer>),
}

/// The start of a GZip file (RFC 1952, section 2.3): Deflate, no name, no
/// time, no particular system.
const GZIP_START: [u8; 10] = [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];

/// The compressor of the library, which this type puts into the frame of a
/// GZip file: a start of ten bytes, and checksum and length at the end.
///
/// The library has a writer that does the same. It keeps the last part of the
/// packed payload in a buffer that cannot be reached: for a small database
/// that is all of it, with the key of the protected values. The compressor
/// alone can be overwritten (KDBX-08).
struct Packer {
    state: Compress,
    checksum: Crc,
    /// What comes out of the compressor in one step.
    step: SecretBytes,
    out: SecretBytes,
}

impl Packer {
    fn new(out: SecretBytes) -> Self {
        Self {
            state: Compress::new(flate2::Compression::default(), false),
            checksum: Crc::new(),
            step: SecretBytes::new(),
            out,
        }
    }

    fn write(&mut self, mut data: &[u8]) -> Result<()> {
        if self.out.is_empty() {
            self.step.extend_with_zeros(STEP)?;
            self.out.extend(&GZIP_START)?;
        }
        self.checksum.update(data);
        while !data.is_empty() {
            let (taken, _) = self.step(data, FlushCompress::None)?;
            data = data.get(taken..).unwrap_or_default();
        }
        Ok(())
    }

    fn finish(mut self) -> Result<SecretBytes> {
        self.write(&[])?;
        while !self.step(&[], FlushCompress::Finish)?.1 {}
        self.out.extend(&self.checksum.sum().to_le_bytes())?;
        self.out.extend(&self.checksum.amount().to_le_bytes())?;
        Ok(core::mem::take(&mut self.out))
    }

    /// Packs as much of `data` as gives [`STEP`] bytes. Returns how much was
    /// taken and whether everything is written.
    fn step(&mut self, data: &[u8], flush: FlushCompress) -> Result<(usize, bool)> {
        let before = (self.state.total_in(), self.state.total_out());
        let target = self.step.expose_mut();
        let status = self.state.compress(data, target, flush);
        let taken = self.state.total_in().saturating_sub(before.0);
        let given = self.state.total_out().saturating_sub(before.1);
        let is_end = matches!(status, Ok(Status::StreamEnd));
        if status.is_err() || (taken == 0 && given == 0 && !is_end) {
            // The compressor takes any data. Without this it would never end.
            return Err(Error::Damaged(Damage::Compression));
        }
        let given = usize::try_from(given).unwrap_or(usize::MAX);
        let given = self.step.expose().get(..given).unwrap_or_default();
        self.out.extend(given)?;
        Ok((usize::try_from(taken).unwrap_or(usize::MAX), is_end))
    }
}

impl Drop for Packer {
    fn drop(&mut self) {
        // As for the decoder.
        self.state.reset();
        black_box(&self.state);
    }
}

impl PayloadWriter {
    /// A writer with room for `len` bytes of payload. More can be written;
    /// then the packed payload moves to a larger place, for which there has to
    /// be memory beside the old one.
    pub(super) fn new(compression: Compression, len: usize) -> Self {
        // What cannot be packed becomes longer by five bytes for every block
        // of at least 16 KiB, and the cipher fills up the last block.
        let room = len.saturating_add(len / 1024).saturating_add(STEP);
        // Without so much memory in one piece it has to grow.
        let out = SecretBytes::with_capacity(room).unwrap_or_default();
        let target = match compression {
            Compression::None => Target::Plain(out),
            Compression::GZip => Target::GZip(Box::new(Packer::new(out))),
        };
        Self {
            target,
            unpacked: 0,
        }
    }

    /// Bytes written so far, before they are packed.
    pub(super) fn unpacked(&self) -> u64 {
        self.unpacked
    }

    pub(super) fn write(&mut self, data: &[u8]) -> Result<()> {
        self.unpacked = self.unpacked.saturating_add(as_u64(data.len()));
        match &mut self.target {
            Target::Plain(out) => out.extend(data),
            Target::GZip(packer) => packer.write(data),
        }
    }

    pub(super) fn finish(self) -> Result<SecretBytes> {
        match self.target {
            Target::Plain(out) => Ok(out),
            Target::GZip(packer) => packer.finish(),
        }
    }
}

/// No platform of this program has addresses of more than 64 bits.
pub(super) fn as_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Compression; 2] = [Compression::None, Compression::GZip];

    fn pack(compression: Compression, data: &[u8]) -> SecretBytes {
        let mut writer = PayloadWriter::new(compression, 0);
        for part in data.chunks(1000) {
            writer.write(part).unwrap();
        }
        writer.finish().unwrap()
    }

    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * i / 7) as u8).collect()
    }

    #[test]
    fn packed_data_comes_back() {
        for compression in BOTH {
            assert_eq!(Compression::from_id(compression.id()), Ok(compression));
            for len in [0, 1, STEP - 1, STEP, 3 * STEP + 5] {
                let data = sample(len);
                let packed = pack(compression, &data);
                let mut reader = PayloadReader::new(compression, packed.expose(), as_u64(len));
                assert_eq!(reader.rest().unwrap().expose(), data);
                assert!(!reader.has_trailing_data());
            }
        }
        assert_eq!(Compression::from_id(2), Err(Error::UnknownCompression(2)));
    }

    /// The own writer gives the same bytes as the one of the library, whatever
    /// the size of the pieces.
    #[test]
    fn packs_like_the_library() {
        use std::io::Write;
        for len in [0, 1, 1000, 40_000, 5 * STEP + 3, 1_000_000] {
            let data: Vec<u8> = sample(len).iter().map(|byte| byte % 23).collect();
            for size in [1000, STEP, 700_000] {
                let mut writer = PayloadWriter::new(Compression::GZip, 0);
                let level = flate2::Compression::default();
                let mut expected = flate2::write::GzEncoder::new(Vec::new(), level);
                for part in data.chunks(size) {
                    writer.write(part).unwrap();
                    expected.write_all(part).unwrap();
                }
                let packed = writer.finish().unwrap();
                assert!(
                    packed.expose() == expected.finish().unwrap(),
                    "{len} {size}"
                );
            }
        }
    }

    #[test]
    fn reads_in_pieces() {
        let data = sample(200_000);
        for compression in BOTH {
            let packed = pack(compression, &data);
            let mut reader = PayloadReader::new(compression, packed.expose(), 1 << 20);
            let mut start = [0; 5];
            assert!(reader.fill(&mut start).unwrap());
            assert_eq!(start, data[..5]);
            let part = reader.bytes(150_000).unwrap().unwrap();
            assert_eq!(part.expose(), &data[5..150_005]);
            assert!(reader.bytes(0).unwrap().unwrap().is_empty());
            assert!(reader.bytes(50_000).unwrap().is_none());
            assert!(!reader.fill(&mut start).unwrap());
        }
    }

    #[test]
    fn stops_at_the_limit() {
        let exceeded = |value, maximum| {
            Some(Error::LimitExceeded {
                limit: LimitKind::Payload,
                value,
                maximum,
            })
        };
        // 64 MiB of zeros take 64 KiB.
        let bomb = pack(Compression::GZip, &vec![0; 64 << 20]);
        assert!(bomb.len() < 100_000);
        let mut reader = PayloadReader::new(Compression::GZip, bomb.expose(), 100_000);
        let error = reader.rest().err();
        assert!(
            matches!(error, Some(Error::LimitExceeded { value, .. })
                if value > 100_000 && value <= 100_000 + as_u64(STEP)),
            "{error:?}"
        );
        for compression in BOTH {
            let packed = pack(compression, &[1; 11]);
            let mut reader = PayloadReader::new(compression, packed.expose(), 10);
            assert_eq!(reader.rest().err(), exceeded(11, 10));
            // A length from the file is refused before anything is unpacked.
            let mut reader = PayloadReader::new(compression, packed.expose(), 10);
            assert_eq!(reader.bytes(11).err(), exceeded(11, 10));
            assert_eq!(
                reader.bytes(i32::MAX as usize).err(),
                exceeded(i32::MAX as u64, 10)
            );
        }
    }

    #[test]
    fn damaged_gzip_data() {
        let data = sample(5000);
        let packed = pack(Compression::GZip, &data);
        let read = |packed: &[u8]| {
            PayloadReader::new(Compression::GZip, packed, 1 << 20)
                .rest()
                .map(|out| out.len())
        };
        let damaged = Err(Error::Damaged(Damage::Compression));
        for len in 0..packed.len() {
            assert_eq!(read(&packed.expose()[..len]), damaged, "{len}");
        }
        // The checksum and the length at the end.
        for from_end in 1..=8 {
            let mut changed = packed.expose().to_vec();
            let index = changed.len() - from_end;
            changed[index] ^= 1;
            assert_eq!(read(&changed), damaged);
        }
    }

    #[test]
    fn notices_trailing_data() {
        let mut packed = pack(Compression::GZip, b"abc").expose().to_vec();
        packed.push(0);
        let mut reader = PayloadReader::new(Compression::GZip, &packed, 100);
        assert_eq!(reader.rest().unwrap().expose(), b"abc");
        assert!(reader.has_trailing_data());
    }
}
