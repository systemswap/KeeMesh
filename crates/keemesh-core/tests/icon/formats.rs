//! What becomes of a picture.

use std::sync::Arc;

use keemesh_core::{
    Error,
    icon::{self, IconProblem, Imported, Picture, find_same, import},
    model::{CustomIcon, CustomIcons, Uuid, Value},
    secret::SecretBytes,
};

use crate::{
    jpeg::{Jpeg, Passes, adobe, orientation, section},
    png::{self, GREY, GREY_ALPHA, PALETTE, RGB, RGBA, chunk, chunk_names, header, plain},
};

fn size(picture: &Picture) -> (u32, u32) {
    (picture.width(), picture.height())
}

fn pixel(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let index = usize::try_from(y * picture.width() + x).unwrap();
    picture.rgba()[index * 4..][..4].try_into().unwrap()
}

fn pixels(picture: &Picture) -> Vec<[u8; 4]> {
    picture.rgba().as_chunks().0.to_vec()
}

/// Imports a file and checks what holds for every import.
fn accepted(file: &[u8]) -> Picture {
    let Imported {
        picture,
        file: stored,
    } = import(file).unwrap();
    let stored = stored.expose();
    assert!((1..=128).contains(&picture.width()) && (1..=128).contains(&picture.height()));
    // Nothing but the pixels is stored, and they are the ones that are shown.
    let mut names = chunk_names(stored);
    names.dedup();
    assert_eq!(names, ["IHDR", "IDAT", "IEND"]);
    assert_eq!(Picture::decode(stored).unwrap(), picture);
    // Importing the result again changes nothing.
    assert_eq!(import(stored).unwrap().file.expose(), stored);
    picture
}

fn close(one: [u8; 4], another: [u8; 4], distance: u8) -> bool {
    one.iter()
        .zip(another)
        .all(|(one, another)| one.abs_diff(another) <= distance)
}

#[test]
fn every_kind_of_png() {
    let two = |bits, kind, between: &[u8], lines: [&[u8]; 2]| {
        let file = png::file(&header(2, 2, bits, kind, false), between, &lines);
        pixels(&accepted(&file))
    };
    let grey = |value: u8| [value, value, value, 255];
    let shades = [0, 85, 170, 255].map(grey);
    assert_eq!(two(8, GREY, &[], [&[0, 85], &[170, 255]]), shades);
    assert_eq!(two(4, GREY, &[], [&[0x05], &[0xAF]]), shades);
    assert_eq!(two(2, GREY, &[], [&[0b0001_0000], &[0b1011_0000]]), shades);
    assert_eq!(
        two(1, GREY, &[], [&[0b0100_0000], &[0b1000_0000]]),
        [0, 255, 255, 0].map(grey)
    );
    assert_eq!(
        two(8, GREY_ALPHA, &[], [&[1, 2, 3, 4], &[5, 6, 7, 8]]),
        [[1, 1, 1, 2], [3, 3, 3, 4], [5, 5, 5, 6], [7, 7, 7, 8]]
    );
    assert_eq!(
        two(8, RGB, &[], [&[1, 2, 3, 4, 5, 6], &[7, 8, 9, 10, 11, 12]]),
        [
            [1, 2, 3, 255],
            [4, 5, 6, 255],
            [7, 8, 9, 255],
            [10, 11, 12, 255]
        ]
    );
    let colours = [
        [1, 2, 3, 4],
        [5, 6, 7, 8],
        [9, 10, 11, 0],
        [13, 14, 15, 255],
    ];
    assert_eq!(
        two(
            8,
            RGBA,
            &[],
            [&colours[..2].concat(), &colours[2..].concat()]
        ),
        colours
    );

    // A palette of three colours, the first one half transparent.
    let palette = [
        chunk(b"PLTE", &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        chunk(b"tRNS", &[128]),
    ]
    .concat();
    let expected = [
        [1, 2, 3, 128],
        [4, 5, 6, 255],
        [7, 8, 9, 255],
        [1, 2, 3, 128],
    ];
    assert_eq!(two(8, PALETTE, &palette, [&[0, 1], &[2, 0]]), expected);
    assert_eq!(
        two(2, PALETTE, &palette, [&[0b0001_0000], &[0b1000_0000]]),
        expected
    );
    // One colour that means transparent.
    let transparent = chunk(b"tRNS", &[0, 85]);
    let shown = two(8, GREY, &transparent, [&[0, 85], &[170, 255]]);
    assert_eq!(shown, [grey(0), [85, 85, 85, 0], grey(170), grey(255)]);

    // 16 bits are rounded to 8.
    let wide = |values: &[u16]| {
        values
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect::<Vec<u8>>()
    };
    assert_eq!(
        two(16, GREY, &[], [&wide(&[0, 127]), &wide(&[129, 65535])]),
        [0, 0, 1, 255].map(grey)
    );
    let line = wide(&[257, 514, 65535, 32896, 0, 1, 2, 0]);
    let shown = two(16, RGBA, &[], [&line, &line]);
    assert_eq!(shown[..2], [[1, 2, 255, 128], [0, 0, 0, 0]]);
}

/// The lines of an interlaced picture come in seven passes.
#[test]
fn interlaced_png() {
    let value = |x: usize, y: usize| u8::try_from(y * 8 + x).unwrap();
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for (x, y, dx, dy) in [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ] {
        for y in (y..8).step_by(dy) {
            lines.push((x..8).step_by(dx).map(|x| value(x, y)).collect());
        }
    }
    let lines: Vec<&[u8]> = lines.iter().map(|line| &line[..]).collect();
    let picture = accepted(&png::file(&header(8, 8, 8, GREY, true), &[], &lines));
    let red: Vec<u8> = pixels(&picture).iter().map(|pixel| pixel[0]).collect();
    assert_eq!(red, (0..64).collect::<Vec<u8>>());
}

/// Programs that know no animations show the picture in the ordinary chunk.
#[test]
fn animated_png() {
    let control = |sequence: u32| {
        let numbers = [sequence, 1, 1, 0, 0].map(u32::to_be_bytes).concat();
        chunk(b"fcTL", &[&numbers[..], &[0, 1, 0, 1, 0, 0]].concat())
    };
    let animation = chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    let frame = |sequence: u8, value: u8| {
        chunk(
            b"fdAT",
            &[&[0, 0, 0, sequence][..], &png::zlib(&[0, value])].concat(),
        )
    };
    let plain = png::file(&header(1, 1, 8, GREY, false), &[], &[&[100]]);
    let (front, end) = plain.split_at(plain.len() - 12);
    let (front, data) = front.split_at(8 + 25);
    // The ordinary picture is the first of the animation, or not part of it.
    let first = [
        front,
        &animation,
        &control(0),
        data,
        &control(1),
        &frame(2, 200),
        end,
    ]
    .concat();
    let outside = [
        front,
        &animation,
        data,
        &control(0),
        &frame(1, 150),
        &control(2),
        &frame(3, 200),
        end,
    ];
    for file in [first, outside.concat()] {
        assert_eq!(pixels(&accepted(&file)), [[100, 100, 100, 255]]);
    }
}

#[test]
fn nothing_but_pixels_is_kept() {
    let secret = b"position of the photographer";
    let text = [
        chunk(b"tEXt", &[b"Comment\0", &secret[..]].concat()),
        chunk(b"eXIf", &orientation(6, true)[10..]),
        chunk(b"gAMA", &[0, 0, 0x27, 0x10]),
        chunk(b"prVt", secret),
    ];
    let lines: [&[u8]; 1] = [&[10, 200]];
    let mut file = png::file(&header(2, 1, 8, GREY, false), &text.concat(), &lines);
    file.extend(secret);
    let stored = import(&file).unwrap();
    assert!(!stored.file.expose().windows(4).any(|part| part == b"posi"));
    // The orientation counts for JPEG only.
    assert_eq!(
        pixels(&accepted(&file)),
        [[10, 10, 10, 255], [200, 200, 200, 255]]
    );

    let mut photo = Jpeg::new(8, 8, 1);
    photo.sections = [section(0xE1, secret), section(0xFE, secret)].concat();
    let mut file = photo.file(|_, _, _| 100);
    file.extend(secret);
    assert!(
        !import(&file)
            .unwrap()
            .file
            .expose()
            .windows(4)
            .any(|part| part == b"posi")
    );
    assert_eq!(pixel(&accepted(&file), 0, 0), [100, 100, 100, 255]);
}

#[test]
fn every_kind_of_jpeg() {
    // Brightness and the two differences of colour for red.
    let red = [76, 85, 255];
    for passes in [Passes::One, Passes::PerColour, Passes::Progressive] {
        for factors in [
            vec![(1, 1)],
            vec![(1, 1); 3],
            vec![(2, 1), (1, 1), (1, 1)],
            vec![(1, 2), (1, 1), (1, 1)],
            vec![(2, 2), (1, 1), (1, 1)],
        ] {
            let is_grey = factors.len() == 1;
            let jpeg = Jpeg {
                factors,
                passes,
                ..Jpeg::new(40, 24, 3)
            };
            let picture = accepted(&jpeg.file(|colour, _, _| red[colour]));
            assert_eq!(size(&picture), (40, 24));
            let expected = if is_grey {
                [76, 76, 76, 255]
            } else {
                [254, 0, 0, 255]
            };
            for shown in pixels(&picture) {
                assert!(close(shown, expected, 2), "{jpeg:?} {shown:?}");
            }
        }
    }
}

/// Pictures for printing have four colours. Programs store the values upside
/// down: 255 means no ink.
#[test]
fn jpeg_with_four_colours() {
    for passes in [Passes::One, Passes::Progressive] {
        let mut jpeg = Jpeg {
            passes,
            ..Jpeg::new(8, 8, 4)
        };
        jpeg.sections = adobe(0);
        let picture = accepted(&jpeg.file(|colour, _, _| [255, 0, 0, 255][colour]));
        assert!(
            close(pixel(&picture, 4, 4), [255, 0, 0, 255], 2),
            "{:?}",
            pixel(&picture, 4, 4)
        );
        // The same as brightness and differences of colour. They describe the
        // ink and not the light, so they stand for the opposite of red.
        jpeg.sections = adobe(2);
        let picture = accepted(&jpeg.file(|colour, _, _| [179, 171, 0, 255][colour]));
        let shown = pixel(&picture, 4, 4);
        assert!(close(shown, [255, 0, 0, 255], 2), "{shown:?}");
    }
}

/// A photo that lies on its side is turned.
#[test]
fn the_orientation_of_a_jpeg_is_applied() {
    // Four squares in two lines, wider than high.
    let shades = |_: usize, x: usize, y: usize| [[10, 80], [150, 220]][y][x / 2];
    let turned = |orientation: &[u8]| {
        let jpeg = Jpeg {
            sections: orientation.to_vec(),
            ..Jpeg::new(32, 16, 1)
        };
        let picture = accepted(&jpeg.file(shades));
        let (width, height) = size(&picture);
        let corners = [
            (1, 1),
            (width - 2, 1),
            (1, height - 2),
            (width - 2, height - 2),
        ];
        (
            width > height,
            corners.map(|(x, y)| pixel(&picture, x, y)[0]),
        )
    };
    let (a, b, c, d) = (10, 80, 150, 220);
    for (value, wide, corners) in [
        (1, true, [a, b, c, d]),
        (2, true, [b, a, d, c]),
        (3, true, [d, c, b, a]),
        (4, true, [c, d, a, b]),
        (5, false, [a, c, b, d]),
        (6, false, [c, a, d, b]),
        (7, false, [d, b, c, a]),
        (8, false, [b, d, a, c]),
        // Values that do not exist.
        (0, true, [a, b, c, d]),
        (9, true, [a, b, c, d]),
    ] {
        for big_endian in [false, true] {
            let result = turned(&orientation(value, big_endian));
            assert_eq!(result, (wide, corners), "{value}");
        }
    }
    // Metadata that is cut off or leads nowhere is no reason to refuse it.
    let whole = orientation(6, true);
    for end in 10..whole.len() {
        let (is_wide, _) = turned(&section(0xE1, &whole[4..end]));
        assert!(is_wide || end >= whole.len() - 6, "{end}");
    }
    let mut lost = whole.clone();
    lost[14..18].copy_from_slice(&[0xFF; 4]);
    assert!(turned(&lost).0);
}

/// The orientation also counts for a picture that has to be made smaller.
#[test]
fn a_large_photo_on_its_side() {
    let jpeg = Jpeg {
        sections: orientation(6, false),
        ..Jpeg::new(640, 320, 1)
    };
    let picture = accepted(&jpeg.file(|_, x, _| if x < 40 { 20 } else { 230 }));
    assert_eq!(size(&picture), (64, 128));
    assert!(pixel(&picture, 32, 10)[0] < 25 && pixel(&picture, 32, 117)[0] > 225);
}

#[test]
fn a_picture_is_made_smaller_but_never_larger() {
    for (source, expected) in [
        ((1, 1), (1, 1)),
        ((16, 32), (16, 32)),
        ((128, 128), (128, 128)),
        ((129, 128), (128, 127)),
        ((256, 100), (128, 50)),
        ((2000, 1), (128, 1)),
        ((1, 2000), (1, 128)),
        ((4096, 4096), (128, 128)),
    ] {
        let colour = [200, 100, 50, 255];
        let picture = accepted(&plain(source.0, source.1, &colour));
        assert_eq!(size(&picture), expected, "{source:?}");
        assert!(
            pixels(&picture)
                .iter()
                .all(|shown| close(*shown, colour, 1))
        );
    }
}

/// Transparent pixels are mostly black inside. That black must not appear
/// when a picture is made smaller.
#[test]
fn edges_keep_their_colour() {
    // Transparent pixels are mostly black, but they can hide any colour.
    for hidden in [[0, 0, 0, 0], [0, 90, 255, 0]] {
        let line: Vec<u8> = (0..512)
            .flat_map(|x| if x < 261 { [250, 200, 30, 255] } else { hidden })
            .collect();
        let file = png::file(
            &header(512, 512, 8, RGBA, false),
            &[],
            &vec![&line[..]; 512],
        );
        let picture = accepted(&file);
        let mut between = 0;
        for [red, green, blue, opacity] in pixels(&picture) {
            if opacity > 8 {
                let seen = [red, green, blue, 255];
                assert!(close(seen, [250, 200, 30, 255], 6), "{seen:?} {opacity}");
            }
            between += usize::from((9..=246).contains(&opacity));
        }
        assert!(between >= 128, "{between}");
        assert_eq!(pixel(&picture, 100, 64)[3], 0);
    }
}

/// Stripes of one pixel become an even grey and no pattern.
#[test]
fn fine_patterns_are_mixed() {
    let line: Vec<u8> = (0..1024)
        .map(|x| if x % 2 == 0 { 255 } else { 0 })
        .collect();
    let file = png::file(
        &header(1024, 1024, 8, GREY, false),
        &[],
        &vec![&line[..]; 1024],
    );
    let picture = accepted(&file);
    for x in 2..126 {
        assert!(close(pixel(&picture, x, 64), [128, 128, 128, 255], 3));
    }
}

#[test]
fn the_same_picture_is_recognised_in_another_file() {
    let colours: Vec<[u8; 4]> = (0..=255)
        .map(|n: u8| [n, 255 - n, n.wrapping_mul(7), n.wrapping_mul(3)])
        .collect();
    let line = colours[..100].concat();
    let ours = import(&png::file(&header(100, 1, 8, RGBA, false), &[], &[&line])).unwrap();
    let wanted = ours.picture.fingerprint();

    // Another program: no colour where nothing is seen, the colours multiplied
    // with the opacity and divided again, other chunks, another filter.
    let changed: Vec<u8> = colours[..100]
        .iter()
        .flat_map(|[red, green, blue, opacity]| {
            let there_and_back = |colour: &u8| {
                let (colour, opacity) = (u32::from(*colour), u32::from(*opacity));
                let seen = (colour * opacity + 127) / 255;
                let back = (seen * 255 + opacity / 2).checked_div(opacity).unwrap_or(0);
                u8::try_from(back.min(255)).unwrap()
            };
            [
                there_and_back(red),
                there_and_back(green),
                there_and_back(blue),
                *opacity,
            ]
        })
        .collect();
    assert_ne!(changed, line);
    let mut filtered = vec![1];
    filtered
        .extend((0..400).map(|n| changed[n].wrapping_sub(if n < 4 { 0 } else { changed[n - 4] })));
    let theirs = [
        png::SIGNATURE,
        &header(100, 1, 8, RGBA, false),
        &chunk(b"tEXt", b"Software\0Example"),
        &chunk(b"IDAT", &png::zlib(&filtered)),
        &chunk(b"IEND", &[]),
    ]
    .concat();
    assert_eq!(Picture::decode(&theirs).unwrap().fingerprint(), wanted);

    // The same picture larger is made as small as ours first.
    let large = plain(300, 200, &[9, 8, 7]);
    let small = import(&large).unwrap();
    assert_eq!(
        Picture::decode(&large).unwrap().fingerprint(),
        small.picture.fingerprint()
    );

    // One value more or less, or the same pixels in another shape.
    let mut other = line.clone();
    other[80 * 4 + 1] ^= 0x10;
    let other = png::file(&header(100, 1, 8, RGBA, false), &[], &[&other]);
    assert_ne!(Picture::decode(&other).unwrap().fingerprint(), wanted);
    let shape = |width, height| Picture::decode(&plain(width, height, &[5])).unwrap();
    assert_ne!(shape(2, 3).fingerprint(), shape(3, 2).fingerprint());

    let icon = |number: u8, data: Option<Vec<u8>>| CustomIcon {
        uuid: Some(Uuid::from_bytes([number; 16])),
        data: data.map_or(Value::Absent, |data| {
            Arc::new(SecretBytes::from(data)).into()
        }),
        ..CustomIcon::default()
    };
    let mut icons = CustomIcons {
        icons: vec![
            icon(1, None),
            icon(2, Some(b"broken".to_vec())),
            icon(3, Some(large)),
        ],
        ..CustomIcons::default()
    };
    assert_eq!(find_same(&icons, &wanted), None);
    icons.icons.push(icon(4, Some(theirs)));
    let found = find_same(&icons, &wanted).unwrap();
    assert_eq!(found.uuid, Some(Uuid::from_bytes([4; 16])));
}

#[test]
fn the_size_of_the_file_is_checked_first() {
    assert!(icon::check_file_size(0).is_ok());
    assert!(icon::check_file_size(1 << 20).is_ok());
    assert_eq!(
        icon::check_file_size((1 << 20) + 1).unwrap_err().code(),
        "icon-file-too-large"
    );
    // A file that would be fine, with something behind it.
    let mut file = plain(1, 1, &[1]);
    file.resize(1 << 20, 0);
    assert!(import(&file).is_ok());
    file.push(0);
    assert_eq!(import(&file).unwrap_err().code(), "icon-file-too-large");
    assert_eq!(
        Picture::decode(&file).unwrap_err().code(),
        "icon-file-too-large"
    );
}

#[test]
fn a_picture_is_not_in_the_debug_output() {
    let output = format!("{:?}", import(&plain(2, 1, &[123])).unwrap());
    assert!(
        output.contains("2 x 1") && !output.contains("123"),
        "{output}"
    );
}

/// The codes choose the text that the user sees.
#[test]
fn problems_have_their_codes() {
    for (problem, code) in [
        (IconProblem::FileTooLarge, "icon-file-too-large"),
        (IconProblem::UnknownFormat, "icon-unknown-format"),
        (IconProblem::Dimensions, "icon-dimensions"),
        (IconProblem::TooMuchMemory, "icon-too-much-memory"),
        (IconProblem::Damaged, "icon-damaged"),
    ] {
        assert_eq!(Error::Icon(problem).code(), code);
    }
}
