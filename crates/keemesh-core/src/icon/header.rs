//! What an image file says about itself, read before anything is decoded.
//!
//! The format is recognised by the first bytes and not by the name of the
//! file. All sizes are compared with the limits before memory is asked for.
//! JPEG has no size in a fixed place: the sections of the file are followed
//! up to the first one with picture data. They have to stand one behind the
//! other without anything between them, so that this reader and the decoder
//! cannot see different pictures in the same file.

use super::{IconProblem, MAX_MEMORY, MAX_SOURCE_DIMENSION};
use crate::error::{Error, Result};

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1A\n";

/// How the first section of every PNG file begins: its length and its name.
const PNG_HEADER: &[u8; 8] = b"\0\0\0\x0DIHDR";

const JPEG_SIGNATURE: &[u8; 2] = &[0xFF, 0xD8];

/// The marker of a section with picture data behind it.
const JPEG_SCAN: u8 = 0xDA;

/// Side of the squares into which JPEG divides a picture.
const JPEG_BLOCK: u64 = 8;

/// Memory for the values of such a square if the picture comes first rough and
/// then in detail: 64 numbers of two bytes, and one bit for each of them.
const JPEG_BLOCK_PROGRESSIVE: u64 = 64 * 2 + 8;

/// The same if one colour comes after the other. The decoder then keeps
/// numbers of four bytes.
const JPEG_BLOCK_PER_COLOUR: u64 = 64 * 4;

/// The formats that are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Png,
    Jpeg,
}

/// What stands at the beginning of an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Header {
    pub(super) format: Format,
    pub(super) width: u32,
    pub(super) height: u32,
    /// Memory that the decoder needs in addition to the picture itself.
    pub(super) memory: u64,
}

/// Reads the beginning of a file and compares it with the limits.
pub(super) fn read(data: &[u8]) -> Result<Header> {
    let header = if let Some(rest) = data.strip_prefix(PNG_SIGNATURE) {
        png(rest)
    } else if let Some(rest) = data.strip_prefix(JPEG_SIGNATURE) {
        jpeg(rest)
    } else {
        return Err(Error::Icon(IconProblem::UnknownFormat));
    };
    let header = header.ok_or(Error::Icon(IconProblem::Damaged))?;
    let range = 1..=MAX_SOURCE_DIMENSION;
    if !range.contains(&header.width) || !range.contains(&header.height) {
        return Err(Error::Icon(IconProblem::Dimensions));
    }
    if header.memory > MAX_MEMORY {
        return Err(Error::Icon(IconProblem::TooMuchMemory));
    }
    Ok(header)
}

fn png(sections: &[u8]) -> Option<Header> {
    let rest = sections.strip_prefix(PNG_HEADER)?;
    let (width, rest) = rest.split_first_chunk()?;
    let (height, _) = rest.split_first_chunk()?;
    if !has_whole_colours(sections) {
        return None;
    }
    Some(Header {
        format: Format::Png,
        width: u32::from_be_bytes(*width),
        height: u32::from_be_bytes(*height),
        memory: 0,
    })
}

/// Whether every table of colours in a PNG file has three bytes for each
/// colour, as the standard demands.
///
/// The decoder relies on that without looking: it panics at a table with one
/// or two bytes too many. All sections are looked at, and not only those in
/// front of the picture data, so that nothing depends on the order in which
/// the decoder takes them.
fn has_whole_colours(mut sections: &[u8]) -> bool {
    loop {
        // A length, a name, the content, and a checksum of four bytes. If the
        // file ends too early, the decoder does not get further either.
        let Some((length, rest)) = sections.split_first_chunk() else {
            return true;
        };
        let length = u32::from_be_bytes(*length);
        if rest.starts_with(b"PLTE") && !length.is_multiple_of(3) {
            return false;
        }
        let behind = usize::try_from(length)
            .ok()
            .and_then(|length| length.checked_add(4 + 4))
            .and_then(|length| rest.get(length..));
        match behind {
            Some(behind) => sections = behind,
            None => return true,
        }
    }
}

/// The section of a JPEG file that describes the picture.
struct Frame<'a> {
    width: u16,
    height: u16,
    is_progressive: bool,
    /// Three bytes for each colour. The second one holds how many squares of
    /// this colour stand side by side and one below the other in a unit.
    colours: &'a [[u8; 3]],
}

fn jpeg(mut rest: &[u8]) -> Option<Header> {
    let mut frame = None;
    loop {
        let (marker, body, behind) = section(rest)?;
        rest = behind;
        match marker {
            // One picture with one of the common methods.
            0xC0..=0xC2 if frame.is_none() => frame = Some(read_frame(marker, body)?),
            // A second one, or a method that browsers do not know either:
            // without loss, in several resolutions, with arithmetic coding.
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            // The picture data begins.
            JPEG_SCAN => {
                let frame = frame?;
                let in_scan = usize::from(*body.first()?);
                let is_kept = frame.is_progressive || in_scan != frame.colours.len();
                return Some(Header {
                    format: Format::Jpeg,
                    width: frame.width.into(),
                    height: frame.height.into(),
                    memory: if is_kept { frame.memory()? } else { 0 },
                });
            }
            _ => {}
        }
    }
}

/// Whether a file is a JPEG whose picture data does not reach its end.
///
/// Only an end behind the beginning of the picture data counts. The metadata
/// in front of it often has a small preview in it, which is a whole JPEG file
/// with an end of its own.
pub(super) fn is_cut_off_jpeg(file: &[u8]) -> bool {
    let Some(mut rest) = file.strip_prefix(JPEG_SIGNATURE) else {
        return false;
    };
    loop {
        let Some((marker, _, behind)) = section(rest) else {
            return true;
        };
        rest = behind;
        if marker == JPEG_SCAN {
            return !has_end(rest);
        }
    }
}

/// Whether there is an end in the picture data of a JPEG file.
///
/// In the data itself the byte `FF` has a zero behind it. With another byte
/// it is a marker: the end, a place from which a decoder can go on after an
/// error, or a further section, whose content does not count either.
fn has_end(mut data: &[u8]) -> bool {
    while let Some(start) = data.iter().position(|byte| *byte == 0xFF) {
        let (_, found) = data.split_at(start);
        // The standard allows to repeat this byte in front of a marker.
        let marker = found.iter().position(|byte| *byte != 0xFF);
        let marker = marker.and_then(|place| found.split_at_checked(place));
        let Some((_, [marker, behind @ ..])) = marker else {
            return false;
        };
        data = match *marker {
            0xD9 => return true,
            0xC0..=0xCF | 0xDA..=0xFE => match section(found) {
                Some((_, _, behind)) => behind,
                None => return false,
            },
            _ => behind,
        };
    }
    false
}

/// The next section: its marker, its content, and what follows.
fn section(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let mut rest = data.strip_prefix(&[0xFF])?;
    // The standard allows to repeat this byte.
    while let Some(behind) = rest.strip_prefix(&[0xFF]) {
        rest = behind;
    }
    let (marker, rest) = rest.split_first()?;
    // Markers without a length have no place before the picture data.
    if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9) {
        return None;
    }
    let (length, _) = rest.split_first_chunk()?;
    let (section, behind) = rest.split_at_checked(u16::from_be_bytes(*length).into())?;
    Some((*marker, section.get(2..)?, behind))
}

fn read_frame(marker: u8, body: &[u8]) -> Option<Frame<'_>> {
    let ([bits, h1, h2, w1, w2, count], colours) = body.split_first_chunk()?;
    let (colours, rest) = colours.as_chunks();
    let is_known = matches!(count, 1 | 3 | 4) && colours.len() == usize::from(*count);
    if *bits != 8 || !is_known || !rest.is_empty() {
        return None;
    }
    Some(Frame {
        width: u16::from_be_bytes([*w1, *w2]),
        height: u16::from_be_bytes([*h1, *h2]),
        is_progressive: marker == 0xC2,
        colours,
    })
}

impl Frame<'_> {
    /// Memory for the values of the whole picture. A decoder has to keep them
    /// if they come in several passes: first a rough picture and then the
    /// details, or one colour after the other.
    fn memory(&self) -> Option<u64> {
        let factors = self.colours.iter().map(|[_, factors, _]| {
            let (across, down) = (u64::from(factors >> 4), u64::from(factors & 15));
            ((1..=4).contains(&across) && (1..=4).contains(&down)).then_some((across, down))
        });
        let factors = factors.collect::<Option<Vec<_>>>()?;
        let most_across = factors.iter().map(|(across, _)| *across).max()?;
        let most_down = factors.iter().map(|(_, down)| *down).max()?;
        let units = |size: u16, most: u64| u64::from(size).div_ceil(JPEG_BLOCK * most);
        let units = units(self.width, most_across).checked_mul(units(self.height, most_down))?;
        let blocks = factors
            .iter()
            .map(|(across, down)| across * down)
            .sum::<u64>();
        let block = if self.is_progressive {
            JPEG_BLOCK_PROGRESSIVE
        } else {
            JPEG_BLOCK_PER_COLOUR
        };
        units.checked_mul(blocks)?.checked_mul(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_with(width: u32, height: u32) -> Vec<u8> {
        let size = [width.to_be_bytes(), height.to_be_bytes()].concat();
        [&PNG_SIGNATURE[..], PNG_HEADER, &size, &[8, 6, 0, 0, 0]].concat()
    }

    /// A frame with these factors and the beginning of a scan with so many
    /// colours.
    fn jpeg_with(marker: u8, [height, width]: [u16; 2], factors: &[u8], in_scan: u8) -> Vec<u8> {
        let mut frame = vec![
            0xFF,
            marker,
            0,
            u8::try_from(8 + 3 * factors.len()).unwrap(),
            8,
        ];
        frame.extend([height.to_be_bytes(), width.to_be_bytes()].concat());
        frame.push(u8::try_from(factors.len()).unwrap());
        frame.extend(factors.iter().flat_map(|factors| [1, *factors, 0]));
        [&[0xFF, 0xD8][..], &frame, &[0xFF, 0xDA, 0, 3, in_scan]].concat()
    }

    fn problem(data: &[u8]) -> IconProblem {
        match read(data) {
            Err(Error::Icon(problem)) => problem,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sizes_are_read_without_decoding() {
        let header = read(&png_with(4096, 1)).unwrap();
        assert_eq!((header.width, header.height), (4096, 1));
        assert_eq!((header.format, header.memory), (Format::Png, 0));
        let header = read(&jpeg_with(0xC0, [300, 4096], &[0x22, 0x11, 0x11], 3)).unwrap();
        assert_eq!((header.width, header.height), (4096, 300));
        assert_eq!((header.format, header.memory), (Format::Jpeg, 0));
        // Sections and repeated bytes in front of the frame.
        let plain = jpeg_with(0xC1, [2, 3], &[0x11], 1);
        let more = [
            &[0xFF, 0xD8, 0xFF, 0xFF, 0xFF, 0xE1, 0, 4, 7, 7][..],
            &plain[2..],
        ]
        .concat();
        assert_eq!(read(&more), read(&plain));
    }

    #[test]
    fn dimensions_have_a_limit() {
        for (width, height) in [(0, 1), (1, 0), (4097, 1), (1, 4097), (u32::MAX, u32::MAX)] {
            assert_eq!(problem(&png_with(width, height)), IconProblem::Dimensions);
        }
        for size in [[0, 1], [1, 0], [4097, 1], [1, 4097], [65535, 65535]] {
            let data = jpeg_with(0xC0, size, &[0x11], 1);
            assert_eq!(problem(&data), IconProblem::Dimensions);
        }
    }

    #[test]
    fn memory_for_pictures_in_several_passes() {
        let memory = |marker, size, factors: &[u8], in_scan| {
            read(&jpeg_with(marker, size, factors, in_scan))
                .unwrap()
                .memory
        };
        // 17 x 9 pixels are 3 x 2 squares, or 2 x 1 units of 16 x 16.
        assert_eq!(memory(0xC2, [9, 17], &[0x11], 1), 6 * 136);
        assert_eq!(memory(0xC2, [9, 17], &[0x22, 0x11, 0x11], 3), 2 * 6 * 136);
        assert_eq!(memory(0xC0, [9, 17], &[0x11, 0x11, 0x11], 1), 18 * 256);
        assert_eq!(memory(0xC0, [9, 17], &[0x11, 0x11, 0x11], 3), 0);
        let four = jpeg_with(0xC2, [4096, 4096], &[0x11; 4], 4);
        assert_eq!(problem(&four), IconProblem::TooMuchMemory);
    }

    /// The decoder panics at a table that breaks off within a colour.
    #[test]
    fn tables_of_colours_have_whole_colours() {
        let section = |name: &[u8; 4], length: usize| {
            let size = u32::try_from(length).unwrap().to_be_bytes();
            [&size[..], name, &vec![7; length], &[0; 4]].concat()
        };
        let start = [png_with(1, 1), vec![0; 4]].concat();
        for length in 0..=10 {
            for before in [vec![], section(b"tEXt", 1), section(b"IDAT", 2)] {
                let file = [&start[..], &before, &section(b"PLTE", length)].concat();
                // The table counts as soon as its name is there.
                for end in [file.len(), file.len() - length - 4] {
                    let result = read(&file[..end]);
                    assert_eq!(result.is_ok(), length % 3 == 0, "{length}");
                }
            }
        }
        // Other sections can have any length.
        assert!(read(&[start, section(b"tRNS", 4)].concat()).is_ok());
    }

    #[test]
    fn the_end_of_a_jpeg_stands_behind_its_picture_data() {
        // A section with an end in it, and the beginning of the data.
        let preview = [0xFF, 0xE1, 0, 6, 0xFF, 0xD9, 0xFF, 0xD9];
        let start = [&[0xFF, 0xD8][..], &preview, &[0xFF, 0xDA, 0, 3, 1]].concat();
        for (data, has_end) in [
            (&b""[..], false),
            (&[0xFF, 0xD9], true),
            (&[1, 2, 0xFF, 0xD9], true),
            // Behind the end anything can follow.
            (&[1, 0xFF, 0xD9, 0xFF, 0xE1], true),
            // The value `FF`, and a place to go on from.
            (&[1, 0xFF, 0, 0xD9], false),
            (&[1, 0xFF, 0, 0xFF, 0xD0, 2, 0xFF, 0xD7, 0xFF, 0xD9], true),
            // The byte can stand there several times.
            (&[1, 0xFF, 0xFF, 0xFF, 0xD9], true),
            (&[1, 0xFF, 0xFF, 0xFF], false),
            (&[1, 0xFF, 0xFF, 0, 0xD9], false),
            // Sections between two passes, and lengths that lead nowhere.
            (&[1, 0xFF, 0xC4, 0, 4, 0xFF, 0xD9], false),
            (&[1, 0xFF, 0xC4, 0, 4, 0xFF, 0xD9, 0xFF, 0xD9], true),
            (&[1, 0xFF, 0xDA, 0, 4, 0xFF, 0xD9, 5, 0xFF, 0xD9], true),
            (&[1, 0xFF, 0xFE, 0, 5, 0xFF, 0xD9], false),
            (&[1, 0xFF, 0xFE, 0xFF, 0xFF, 0xFF, 0xD9], false),
            (&[1, 0xFF, 0xFE, 0, 1, 0xFF, 0xD9], false),
            (&[1, 0xFF, 0xFE, 0, 0, 0xFF, 0xD9], false),
            (&[1, 0xFF, 0xFE, 0], false),
            (&[1, 0xFF, 0xFE], false),
        ] {
            let file = [&start[..], data].concat();
            assert_eq!(is_cut_off_jpeg(&file), !has_end, "{data:x?}");
        }
        for end in 2..start.len() {
            assert!(is_cut_off_jpeg(&start[..end]), "{end}");
        }
        assert!(!is_cut_off_jpeg(&png_with(1, 1)));
    }

    #[test]
    fn unknown_formats() {
        for data in [
            &b""[..],
            b"\xFF",
            b"GIF89a",
            b"BM",
            b"\0\0\x01\0\x01\0",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            b"RIFF\0\0\0\0WEBPVP8 ",
            b"\x89PNG\n\x1A\n",
        ] {
            assert_eq!(problem(data), IconProblem::UnknownFormat);
        }
    }

    #[test]
    fn what_is_no_proper_beginning_is_damaged() {
        let good = jpeg_with(0xC0, [8, 8], &[0x11, 0x11, 0x11], 3);
        assert!(read(&good).is_ok());
        for end in 2..good.len() {
            assert_eq!(problem(&good[..end]), IconProblem::Damaged, "{end}");
        }
        let changed = |place: usize, value: u8| {
            let mut data = good.clone();
            data[place] = value;
            problem(&data)
        };
        // Other methods: without loss, in several resolutions, arithmetic.
        for marker in [0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF] {
            assert_eq!(changed(3, marker), IconProblem::Damaged);
        }
        // Markers without a length, 12 bits, two colours, a wrong length.
        for (place, value) in [
            (3, 0xD0),
            (3, 0xD9),
            (3, 0x00),
            (6, 12),
            (11, 2),
            (5, 16),
            (5, 1),
        ] {
            assert_eq!(
                changed(place, value),
                IconProblem::Damaged,
                "{place} {value}"
            );
        }
        // Something between the sections, and two frames.
        let between = [&good[..2], &[0], &good[2..]].concat();
        assert_eq!(problem(&between), IconProblem::Damaged);
        let frame = &good[2..good.len() - 5];
        let two = [&good[..2], frame, &good[2..]].concat();
        assert_eq!(problem(&two), IconProblem::Damaged);
        // Factors that do not exist, where they matter.
        for factors in [0x01, 0x10, 0x15, 0x51] {
            let data = jpeg_with(0xC2, [8, 8], &[factors], 1);
            assert_eq!(problem(&data), IconProblem::Damaged);
        }
        // Pictures have one, three or four colours.
        for colours in [0, 2, 5] {
            let data = jpeg_with(0xC0, [8, 8], &vec![0x11; colours], 1);
            assert_eq!(problem(&data), IconProblem::Damaged);
        }
        let png = png_with(1, 1);
        for end in 8..24 {
            assert_eq!(problem(&png[..end]), IconProblem::Damaged);
        }
    }
}
