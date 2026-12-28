//! Reads numbers and byte sequences from data that may end anywhere.

/// A position in a byte sequence. Everything that goes beyond the end gives
/// `None` and moves nothing.
#[derive(Debug, Clone, Copy)]
pub(super) struct ByteReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> ByteReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    /// Number of bytes read so far.
    pub(super) fn position(&self) -> usize {
        self.position
    }

    /// Everything behind the position.
    pub(super) fn rest(&self) -> &'a [u8] {
        self.data.get(self.position..).unwrap_or_default()
    }

    pub(super) fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(len)?;
        let part = self.data.get(self.position..end)?;
        self.position = end;
        Some(part)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }

    pub(super) fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    /// The bytes behind a size of 32 bits. The format stores sizes as signed
    /// numbers; a negative size gives `None` like one that is too large.
    pub(super) fn sized_bytes(&mut self) -> Option<&'a [u8]> {
        let size = self.array().map(i32::from_le_bytes)?;
        self.bytes(usize::try_from(size).ok()?)
    }
}

/// The size of `data` as the format stores it, or `None` if it is larger than
/// a signed number of 32 bits can say.
pub(super) fn stored_size(data: &[u8]) -> Option<[u8; 4]> {
    i32::try_from(data.len()).ok().map(i32::to_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_and_stops_at_the_end() {
        let data = [1, 2, 0, 3, 0, 0, 0, 2, 0, 0, 0, 8, 9, 7];
        let mut reader = ByteReader::new(&data);
        assert_eq!(reader.u8(), Some(1));
        assert_eq!(reader.u16(), Some(2));
        assert_eq!(reader.u32(), Some(3));
        assert_eq!(reader.sized_bytes(), Some(&[8, 9][..]));
        assert_eq!(reader.position(), 13);
        assert_eq!(reader.rest(), [7]);
        assert_eq!(reader.u16(), None);
        assert_eq!(reader.bytes(usize::MAX), None);
        assert_eq!(reader.position(), 13);
        assert_eq!(reader.u8(), Some(7));
        assert_eq!(reader.rest(), [0; 0]);
        assert_eq!(reader.bytes(0), Some(&[][..]));
        assert_eq!(reader.u8(), None);
    }

    #[test]
    fn negative_and_huge_sizes_give_nothing() {
        for size in [-1, i32::MIN, i32::MAX, 5] {
            let mut data = i32::to_le_bytes(size).to_vec();
            data.extend([1, 2, 3, 4]);
            assert_eq!(ByteReader::new(&data).sized_bytes(), None, "{size}");
        }
    }
}
