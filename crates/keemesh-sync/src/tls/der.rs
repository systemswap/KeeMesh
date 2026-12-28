//! Reads the encoding of certificates (DER, ITU-T X.690), as far as it takes to
//! show one to the user. Whether a certificate is right is never decided here.

/// A value with its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Element<'a> {
    pub(super) tag: u8,
    pub(super) content: &'a [u8],
}

/// Kinds of values.
pub(super) mod tag {
    pub(crate) const OBJECT_IDENTIFIER: u8 = 0x06;
    pub(crate) const UTF8_STRING: u8 = 0x0C;
    pub(crate) const PRINTABLE_STRING: u8 = 0x13;
    pub(crate) const TELETEX_STRING: u8 = 0x14;
    pub(crate) const IA5_STRING: u8 = 0x16;
    pub(crate) const UTC_TIME: u8 = 0x17;
    pub(crate) const GENERALIZED_TIME: u8 = 0x18;
    pub(crate) const BMP_STRING: u8 = 0x1E;
    pub(crate) const SEQUENCE: u8 = 0x30;
    pub(crate) const SET: u8 = 0x31;
    /// The version of a certificate.
    pub(crate) const EXPLICIT_0: u8 = 0xA0;
}

/// The values that stand one after the other in some bytes. It ends early if they
/// make no sense.
#[derive(Debug, Clone, Copy)]
pub(super) struct Elements<'a>(&'a [u8]);

impl<'a> Elements<'a> {
    pub(super) fn of(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// The content of the next value if it is of this kind.
    pub(super) fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        let element = self.next()?;
        (element.tag == tag).then_some(element.content)
    }

    fn read(&self) -> Option<(Element<'a>, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (length, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            // The length itself takes several bytes. More than three would be
            // more than the largest certificate that a handshake can carry.
            let (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7F))?;
            if bytes.is_empty() || bytes.len() > 3 {
                return None;
            }
            let length = bytes
                .iter()
                .fold(0, |length, byte| (length << 8) | usize::from(*byte));
            (length, rest)
        };
        let (content, rest) = rest.split_at_checked(length)?;
        Some((Element { tag, content }, rest))
    }
}

impl<'a> Iterator for Elements<'a> {
    type Item = Element<'a>;

    fn next(&mut self) -> Option<Element<'a>> {
        let next = self.read();
        self.0 = next.map_or(&[], |(_, rest)| rest);
        next.map(|(element, _)| element)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        Elements::of(bytes)
            .map(|element| (element.tag, element.content.to_vec()))
            .collect()
    }

    #[test]
    fn values_one_after_the_other() {
        assert_eq!(all(&[]), []);
        assert_eq!(
            all(&[0x06, 1, 7, 0x0C, 0, 0x30, 2, 5, 0]),
            [(0x06, vec![7]), (0x0C, vec![]), (0x30, vec![5, 0])]
        );
    }

    #[test]
    fn long_values() {
        for (length, start) in [
            (0x7F, vec![0x0C, 0x7F]),
            (0x80, vec![0x0C, 0x81, 0x80]),
            (0x1234, vec![0x0C, 0x82, 0x12, 0x34]),
            (0x01_0203, vec![0x0C, 0x83, 1, 2, 3]),
        ] {
            let content = vec![b'x'; length];
            let bytes = [start, content.clone()].concat();
            assert_eq!(all(&bytes), [(0x0C, content)]);
            // One byte is missing.
            assert_eq!(all(&bytes[..bytes.len() - 1]), []);
        }
    }

    #[test]
    fn nonsense_ends_the_list() {
        for bytes in [
            &[0x0C][..],
            &[0x0C, 1],
            &[0x0C, 0x80, 0, 0],
            &[0x0C, 0x84, 0, 0, 0, 1, 7],
            &[0x0C, 0xFF, 1],
            &[0x0C, 0x82, 1],
        ] {
            assert_eq!(all(bytes), [], "{bytes:?}");
            let behind = [&[0x06, 1, 7], bytes].concat();
            assert_eq!(all(&behind), [(0x06, vec![7])], "{bytes:?}");
        }
    }

    #[test]
    fn a_value_of_another_kind_is_none() {
        let mut elements = Elements::of(&[0x06, 1, 7, 0x0C, 1, 8]);
        assert_eq!(elements.expect(tag::SEQUENCE), None);
        assert_eq!(elements.expect(tag::UTF8_STRING), Some(&[8][..]));
        assert_eq!(elements.expect(tag::UTF8_STRING), None);
    }
}
