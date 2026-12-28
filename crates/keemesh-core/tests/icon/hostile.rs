//! Every hostile picture gives an error or an icon. It never ends the
//! program, never takes long and never needs much memory (ICON-11, ICON-14).

use keemesh_core::{
    Error,
    icon::{IconProblem, Imported, Picture, import},
};

use crate::{
    jpeg::{Jpeg, Passes, adobe, orientation, section},
    mutation::{join, sections},
    png::{self, GREY, PALETTE, RGB, RGBA, chunk, header},
};

/// Imports a picture and decodes it to show it. The only errors are the ones
/// that say what is wrong with the picture.
pub(crate) fn attempt_both(file: &[u8]) -> Result<Picture, IconProblem> {
    let problem = |error| match error {
        Error::Icon(problem) => problem,
        other => panic!("{other:?}"),
    };
    let shown = Picture::decode(file).map_err(problem);
    match (import(file).map_err(problem), shown) {
        (Ok(Imported { picture, .. }), Ok(shown)) => {
            assert_eq!(picture, shown);
            Ok(picture)
        }
        // Only a JPEG without an end is shown but not imported.
        (Err(IconProblem::Damaged), Ok(_)) => {
            assert_eq!(file[..2], [0xFF, 0xD8]);
            Err(IconProblem::Damaged)
        }
        (Err(problem), Err(same)) => {
            assert_eq!(problem, same);
            Err(problem)
        }
        (imported, shown) => panic!("{imported:?}, but {shown:?}"),
    }
}

/// Small pictures of every variant, which are damaged in the other tests.
pub(crate) fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let lines: Vec<Vec<u8>> = (0..9_u8)
        .map(|y| {
            (0..36_u8)
                .map(|x| x.wrapping_mul(7) ^ y.wrapping_mul(31))
                .collect()
        })
        .collect();
    let part = |bytes: usize, count: usize| {
        lines[..count]
            .iter()
            .map(|line| &line[..bytes])
            .collect::<Vec<&[u8]>>()
    };
    let palette = [chunk(b"PLTE", &lines[1][..12]), chunk(b"tRNS", &[1, 2])].concat();
    let extras = [
        chunk(b"gAMA", &[0, 0, 0xB1, 0x8F]),
        chunk(b"iCCP", &[&b"x\0\0"[..], &png::zlib(&lines[2])].concat()),
        chunk(b"tEXt", b"key\0value"),
        chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]),
        chunk(
            b"fcTL",
            &[
                [0, 9, 9, 0, 0].map(u32::to_be_bytes).concat(),
                vec![0, 1, 0, 1, 0, 0],
            ]
            .concat(),
        ),
    ]
    .concat();
    let jpeg = |passes, factors: &[(u8, u8)], sections: Vec<u8>| {
        let factors = factors.to_vec();
        let jpeg = Jpeg {
            width: 37,
            height: 21,
            passes,
            factors,
            sections,
        };
        jpeg.file(|colour, x, y| lines[colour + y][x % 36])
    };
    vec![
        (
            "RGBA",
            png::file(&header(9, 9, 8, RGBA, false), &extras, &part(36, 9)),
        ),
        (
            "16 bits",
            png::file(&header(6, 9, 16, RGB, false), &[], &part(36, 9)),
        ),
        (
            "palette",
            png::file(&header(16, 9, 2, PALETTE, false), &palette, &part(4, 9)),
        ),
        (
            "interlaced",
            png::file(
                &header(4, 4, 8, RGBA, true),
                &[],
                &[
                    &lines[0][..4],
                    &lines[1][..4],
                    &lines[2][..8],
                    &lines[3][..8],
                    &lines[4][..8],
                    &lines[5][..16],
                    &lines[6][..16],
                ],
            ),
        ),
        (
            "JPEG",
            jpeg(Passes::One, &[(2, 2), (1, 1), (1, 1)], orientation(6, true)),
        ),
        (
            "JPEG per colour",
            jpeg(Passes::PerColour, &[(1, 1); 3], orientation(3, false)),
        ),
        (
            "JPEG in passes",
            jpeg(Passes::Progressive, &[(2, 1), (1, 1), (1, 1)], Vec::new()),
        ),
        ("JPEG in grey", jpeg(Passes::One, &[(1, 1)], Vec::new())),
        (
            "JPEG for printing",
            jpeg(Passes::One, &[(1, 1); 4], adobe(2)),
        ),
    ]
}

#[test]
fn every_sample_is_a_picture() {
    for (name, file) in samples() {
        assert!(attempt_both(&file).is_ok(), "{name}");
    }
}

#[test]
fn sections_are_put_together_again() {
    for (name, file) in samples() {
        let (sections, rest) = sections(&file);
        assert!(sections.len() > 2, "{name}");
        assert_eq!(join(&sections, &rest), file, "{name}");
    }
}

/// The decoder for PNG panics at a table of colours that breaks off within a
/// colour, so such a file must not get to it.
#[test]
fn a_palette_that_breaks_off() {
    let pixels = chunk(b"IDAT", &png::zlib(&[0, 0, 1, 0, 1, 0]));
    let head = header(2, 2, 8, PALETTE, false);
    for length in 3..=768 {
        let palette = chunk(b"PLTE", &vec![9; length]);
        let end = chunk(b"IEND", &[]);
        let file = [png::SIGNATURE, &head, &palette, &pixels, &end].concat();
        let expected = (length % 3 != 0).then_some(IconProblem::Damaged);
        assert_eq!(attempt_both(&file).err(), expected, "{length}");
    }
}

#[test]
fn files_that_are_cut_off() {
    for (name, file) in samples() {
        let is_jpeg = name.starts_with("JPEG");
        // Behind the picture data only the end is missing.
        let data = file.len() - if is_jpeg { 0 } else { 12 + 4 + 4 };
        for end in 0..file.len() {
            let result = attempt_both(&file[..end]);
            assert!(
                end >= data || result.is_err(),
                "{name}, {end} of {}",
                file.len()
            );
        }
    }
}

/// Cameras put a whole small JPEG file into the metadata. Its end is not the
/// one of the picture. A decoder would fill the part that is missing with
/// grey.
#[test]
fn the_end_of_a_preview_is_not_the_end_of_the_picture() {
    let preview = Jpeg::new(16, 16, 3).file(|_, _, _| 200);
    let in_metadata = section(0xE1, &[b"Exif\0\0", &preview[..]].concat());
    let is_scan = |bytes: &[u8]| bytes == [0xFF, 0xDA];
    for passes in [Passes::One, Passes::PerColour, Passes::Progressive] {
        let jpeg = Jpeg {
            passes,
            sections: in_metadata.clone(),
            ..Jpeg::new(64, 64, 3)
        };
        let mut file = jpeg.file(|colour, x, y| u8::try_from(40 * colour + 7 * x + y).unwrap());
        // The same between two passes.
        let last = file.windows(2).rposition(is_scan).unwrap();
        if passes != Passes::One {
            file.splice(last..last, section(0xFE, &preview));
        }
        assert!(attempt_both(&file).is_ok(), "{passes:?}");
        let start = 2 + in_metadata.len();
        assert!(file[..start].windows(2).any(|bytes| bytes == [0xFF, 0xD9]));
        for end in start..file.len() {
            let result = attempt_both(&file[..end]);
            assert_eq!(result.err(), Some(IconProblem::Damaged), "{passes:?} {end}");
        }
    }
}

#[test]
fn checksums_of_a_png_are_compared() {
    let (_, file) = samples().swap_remove(2);
    let mut start = 8;
    while start < file.len() {
        let length = u32::from_be_bytes(file[start..start + 4].try_into().unwrap());
        let name = &file[start + 4..start + 8];
        start += usize::try_from(length).unwrap() + 12;
        // The two that no picture can do without.
        if name == b"IHDR" || name == b"IDAT" {
            let mut wrong = file.clone();
            wrong[start - 1] ^= 1;
            assert_eq!(attempt_both(&wrong), Err(IconProblem::Damaged));
        }
    }
}

#[test]
fn parts_that_contradict_each_other() {
    let end = chunk(b"IEND", &[]);
    let data = |bytes: &[u8]| chunk(b"IDAT", &png::zlib(bytes));
    let grey = header(2, 2, 8, GREY, false);
    let palette = header(2, 2, 8, PALETTE, false);
    let pixels = data(&[0, 1, 2, 0, 3, 4]);
    let build = |parts: &[&[u8]]| [&[png::SIGNATURE], parts].concat().concat();
    for (name, file) in [
        ("no data", build(&[&grey, &end])),
        ("no header", build(&[&pixels, &end])),
        ("too little data", build(&[&grey, &data(&[0, 1, 2]), &end])),
        (
            "no filter that exists",
            build(&[&grey, &data(&[9, 1, 2, 0, 3, 4]), &end]),
        ),
        ("a palette is missing", build(&[&palette, &pixels, &end])),
        (
            "no kind that exists",
            build(&[&header(2, 2, 8, 5, false), &pixels, &end]),
        ),
        (
            "no depth that exists",
            build(&[&header(2, 2, 3, GREY, false), &pixels, &end]),
        ),
        (
            "no width",
            build(&[&header(0, 2, 8, GREY, false), &pixels, &end]),
        ),
        (
            "a length up to the limit",
            build(&[&grey, &[0x7F, 0xFF, 0xFF, 0xFF], b"IDAT", &end]),
        ),
        (
            "a length beyond it",
            build(&[&grey, &[0xFF; 4], b"IDAT", &end]),
        ),
    ] {
        assert!(attempt_both(&file).is_err(), "{name}");
    }
    // A number that the palette does not have. Every program shows something
    // else for it; this must only not end badly.
    let small = chunk(b"PLTE", &[1, 2, 3]);
    let _ = attempt_both(&build(&[&palette, &small, &pixels, &end]));

    let jpeg = Jpeg::new(16, 8, 3);
    let good = jpeg.file(|_, _, _| 100);
    let without = |marker: u8| {
        let at = good
            .windows(2)
            .position(|bytes| bytes == [0xFF, marker])
            .unwrap();
        let length = usize::from(u16::from_be_bytes([good[at + 2], good[at + 3]]));
        [&good[..at], &good[at + 2 + length..]].concat()
    };
    for marker in [0xC0, 0xDA] {
        assert!(attempt_both(&without(marker)).is_err(), "{marker:x}");
    }
    // Decoders may use the usual tables if a file has none.
    for marker in [0xC4, 0xDB] {
        let _ = attempt_both(&without(marker));
    }
    for (from, to) in [(8, 0), (8, 4097)] {
        let wrong = Jpeg {
            height: to,
            ..jpeg.clone()
        }
        .frame(0xC0);
        let right = Jpeg {
            height: from,
            ..jpeg.clone()
        }
        .frame(0xC0);
        let at = good
            .windows(right.len())
            .position(|part| part == right)
            .unwrap();
        let mut file = good.clone();
        file[at..at + right.len()].copy_from_slice(&wrong);
        assert_eq!(attempt_both(&file), Err(IconProblem::Dimensions));
    }
}
