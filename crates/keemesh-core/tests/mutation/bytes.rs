//! Random changes of bytes.

use crate::maker::Maker;

/// Bytes that mean something in one of the formats, and the borders of the
/// numbers.
const PIECES: [&[u8]; 20] = [
    &[0],
    &[0xFF],
    &[0x7F, 0xFF, 0xFF, 0xFF],
    &[0xFF, 0xFF, 0xFF, 0x7F],
    &[0, 0, 0, 0x80],
    &[0xFF, 0xFF, 0xFF, 0xFF],
    &[0, 0, 0, 0],
    &[1, 0, 0, 0],
    &[0, 0, 0x10, 0],
    b"\r\n\r\n",
    b"<",
    b"&",
    b"<!--",
    b"<![CDATA[",
    b"</Entry>",
    b"<Entry>",
    b"&#0;",
    b" Protected=\"True\"",
    b"\xC3",
    b"\xED\xA0\x80",
];

/// Changes one to four places.
pub(crate) fn change(dice: &mut Maker, data: &mut Vec<u8>) {
    for _ in 0..=dice.below(4) {
        change_once(dice, data);
    }
}

/// Replaces up to three letters or digits between the tags by others. This
/// leaves the document well-formed, and the damage gets further.
pub(crate) fn change_letters(dice: &mut Maker, data: &mut [u8]) {
    let mut left = 1 + dice.below(3);
    for _ in 0..100 {
        let at = dice.below(data.len());
        let mut before = data[..at].iter().rev();
        let bracket = before.find(|byte| matches!(byte, b'<' | b'>'));
        if left > 0 && bracket == Some(&b'>') && data[at].is_ascii_alphanumeric() {
            data[at] = dice.one_of(b"0159AFafmzZ+/= ");
            left -= 1;
        }
    }
}

fn change_once(dice: &mut Maker, data: &mut Vec<u8>) {
    if data.is_empty() {
        data.push(0);
    }
    let at = dice.below(data.len());
    let len = match dice.below(4) {
        0 => 1,
        1 => dice.below(8),
        2 => dice.below(64),
        _ => dice.below(1024),
    };
    let end = (at + len).min(data.len());
    match dice.below(12) {
        0..3 => data[at] ^= 1 << dice.below(8),
        3 => data[at] = u8::try_from(dice.below(256)).unwrap(),
        4 => drop(data.drain(at..end)),
        5 => {
            let part = data[at..end].to_vec();
            let place = dice.below(data.len() + 1);
            data.splice(place..place, part);
        }
        6 | 7 => {
            let piece = dice.one_of(&PIECES);
            data.splice(at..at, piece.iter().copied());
        }
        8 | 9 => {
            let piece = dice.one_of(&PIECES);
            let end = (at + piece.len()).min(data.len());
            data[at..end].copy_from_slice(&piece[..end - at]);
        }
        10 => {
            // Two parts change places.
            let other = dice.below(data.len());
            let (first, second) = (at.min(other), at.max(other));
            let len = len.min(second - first).min(data.len() - second);
            for offset in 0..len {
                data.swap(first + offset, second + offset);
            }
        }
        _ => {
            if dice.once_in(3) {
                data.truncate(at);
            } else {
                let byte = data[at];
                data[at..end].fill(byte);
            }
        }
    }
}
