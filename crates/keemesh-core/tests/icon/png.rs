//! Builds PNG files part by part, so that every part can be wrong.

use std::io::Write;

use flate2::{Compression, Crc, write::ZlibEncoder};

pub(crate) const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1A\n";

/// The kinds of pixels, with their numbers in the file.
pub(crate) const GREY: u8 = 0;
pub(crate) const RGB: u8 = 2;
pub(crate) const PALETTE: u8 = 3;
pub(crate) const GREY_ALPHA: u8 = 4;
pub(crate) const RGBA: u8 = 6;

pub(crate) fn chunk(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut crc = Crc::new();
    crc.update(name);
    crc.update(content);
    let length = u32::try_from(content.len()).unwrap().to_be_bytes();
    [&length[..], name, content, &crc.sum().to_be_bytes()].concat()
}

pub(crate) fn header(width: u32, height: u32, bits: u8, kind: u8, interlaced: bool) -> Vec<u8> {
    let size = [width.to_be_bytes(), height.to_be_bytes()].concat();
    let rest = [bits, kind, 0, 0, u8::from(interlaced)];
    chunk(b"IHDR", &[&size[..], &rest].concat())
}

pub(crate) fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// A file with these chunks between the header and the picture data. `lines`
/// are the bytes of each line; every line gets the filter 0.
pub(crate) fn file(header: &[u8], between: &[u8], lines: &[&[u8]]) -> Vec<u8> {
    let data: Vec<u8> = lines
        .iter()
        .flat_map(|line| [&[0], *line].concat())
        .collect();
    let data = chunk(b"IDAT", &zlib(&data));
    [SIGNATURE, header, between, &data, &chunk(b"IEND", &[])].concat()
}

/// A file with pixels of 8 bits, all of them equal.
pub(crate) fn plain(width: u32, height: u32, pixel: &[u8]) -> Vec<u8> {
    let kind = [GREY, GREY_ALPHA, RGB, RGBA][pixel.len() - 1];
    let line = pixel.repeat(usize::try_from(width).unwrap());
    let lines = vec![&line[..]; usize::try_from(height).unwrap()];
    file(&header(width, height, 8, kind, false), &[], &lines)
}

/// The names of the chunks in a file, whose checksums must be right.
pub(crate) fn chunk_names(file: &[u8]) -> Vec<String> {
    let mut rest = file.strip_prefix(SIGNATURE).unwrap();
    let mut names = Vec::new();
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap());
        let length = usize::try_from(length).unwrap();
        let name: &[u8; 4] = rest[4..8].try_into().unwrap();
        assert_eq!(chunk(name, &rest[8..8 + length]), rest[..12 + length]);
        names.push(String::from_utf8(name.to_vec()).unwrap());
        rest = &rest[12 + length..];
    }
    names
}
