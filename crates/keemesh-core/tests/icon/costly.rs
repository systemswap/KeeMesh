//! Pictures that attack memory or time.
//!
//! On demand every one is tried in a process of its own, with the operating
//! system watching over memory and time:
//!
//! ```text
//! cargo test -p keemesh-core --test icon -- --ignored --nocapture
//! ```

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use keemesh_core::{
    Error,
    icon::{IconProblem, MAX_FILE_SIZE},
};

use crate::{
    guard::{FILE_VARIABLE, attempt, report},
    hostile::attempt_both,
    jpeg::{Jpeg, Passes, section},
    png::{self, GREY, RGB, RGBA, chunk, header, plain},
};

/// A picture of zeros with these many bytes per line.
fn zeros(head: &[u8], between: &[u8], bytes: usize, lines: usize) -> Vec<u8> {
    let line = vec![0; bytes];
    png::file(head, between, &vec![&line[..]; lines])
}

/// A small file that unpacks to a lot.
fn bomb() -> Vec<u8> {
    let bomb = png::zlib(&vec![0; 900 << 20]);
    assert!(u64::try_from(bomb.len()).unwrap() < MAX_FILE_SIZE - 1000);
    bomb
}

/// A grey picture with the same pass again and again.
fn many_passes(side: u16, passes: usize) -> Vec<u8> {
    let jpeg = Jpeg {
        passes: Passes::Progressive,
        ..Jpeg::new(side, side, 1)
    };
    // The picture without its last pass, and that pass alone.
    let file = jpeg.file(|_, _, _| 100);
    let scans: Vec<usize> = (0..file.len() - 1)
        .filter(|at| file[*at..at + 2] == [0xFF, 0xDA])
        .collect();
    let squares = usize::from(side).div_ceil(8).pow(2);
    // A code for 32767 squares without anything new. Fifteen bits say how
    // many more than 16384 there are.
    let table = [&[0x10, 0, 1][..], &[0; 14], &[0xE0]].concat();
    let mut bits = Vec::new();
    for _ in 0..squares / 32767 + 1 {
        bits.extend([0, 0].into_iter().chain([1; 14]));
    }
    let data = bits.chunks(8).map(|bits| {
        bits.iter()
            .enumerate()
            .fold(0, |byte, (place, bit)| byte | bit << (7 - place))
    });
    let data = data.flat_map(|byte| {
        if byte == 0xFF {
            vec![0xFF, 0]
        } else {
            vec![byte]
        }
    });
    let pass = [section(0xDA, &[1, 1, 0, 1, 63, 0]), data.collect()].concat();
    let front = [&file[..scans[1]], &section(0xC4, &table)].concat();
    [front, pass.repeat(passes), vec![0xFF, 0xD9]].concat()
}

/// Pictures that attack memory or time, with what is expected of them.
fn costly() -> Vec<(&'static str, Vec<u8>, Result<(), IconProblem>)> {
    let bomb = bomb();
    let full = |kind, bits, bytes| zeros(&header(4096, 4096, bits, kind, false), &[], bytes, 4096);
    let photo = |passes, factors: &[(u8, u8)], side| {
        let factors = factors.to_vec();
        Jpeg {
            passes,
            factors,
            ..Jpeg::new(side, side, 3)
        }
        .file(|_, _, _| 128)
    };
    let row = plain(1, 1, &[7]);
    let (front, end) = row.split_at(row.len() - 12);
    let with = |name: &[u8; 4], content: &[u8]| {
        [&front[..33], &chunk(name, content), &front[33..], end].concat()
    };
    let named = |head: &[u8]| [head, &bomb].concat();
    let empty = chunk(b"IDAT", &[]).repeat(80_000);
    let too_large = Err(IconProblem::Dimensions);
    let too_much = Err(IconProblem::TooMuchMemory);
    let damaged = Err(IconProblem::Damaged);
    vec![
        ("the largest PNG", full(RGBA, 8, 4 * 4096), Ok(())),
        (
            "the largest PNG, interlaced",
            zeros(&header(4096, 4096, 8, RGB, true), &[], 3 * 4096, 4097),
            Ok(()),
        ),
        (
            "a PNG with 16 bits that is too large",
            full(RGBA, 16, 8 * 4096),
            too_much,
        ),
        (
            "a PNG with 16 bits in grey",
            full(GREY, 16, 2 * 4096),
            Ok(()),
        ),
        (
            "a PNG with huge dimensions",
            zeros(&header(65_535, 65_535, 1, GREY, false), &[], 1, 1),
            too_large,
        ),
        (
            "a PNG with the largest numbers",
            zeros(&header(u32::MAX, u32::MAX, 8, RGBA, false), &[], 1, 1),
            too_large,
        ),
        (
            "a PNG with more data than pixels",
            [
                png::SIGNATURE,
                &header(1, 1, 8, GREY, false)[..],
                &chunk(b"IDAT", &bomb),
                end,
            ]
            .concat(),
            Ok(()),
        ),
        (
            "a colour profile that unpacks to a lot",
            with(b"iCCP", &named(b"x\0\0")),
            Ok(()),
        ),
        (
            "a text that unpacks to a lot",
            with(b"zTXt", &named(b"x\0\0")),
            Ok(()),
        ),
        (
            "another text that unpacks to a lot",
            with(b"iTXt", &named(b"XML:com.adobe.xmp\0\x01\0\0\0")),
            Ok(()),
        ),
        (
            "many empty pieces of data",
            [&front[..33], &empty, &front[33..], end].concat(),
            Ok(()),
        ),
        (
            "many small texts",
            [
                &front[..33],
                &chunk(b"tEXt", b"a\0b").repeat(60_000),
                &front[33..],
                end,
            ]
            .concat(),
            Ok(()),
        ),
        (
            "the largest JPEG",
            photo(Passes::One, &[(2, 2), (1, 1), (1, 1)], 4096),
            Ok(()),
        ),
        (
            "a large JPEG in several passes",
            photo(Passes::Progressive, &[(2, 2), (1, 1), (1, 1)], 3200),
            Ok(()),
        ),
        (
            "a large JPEG, one colour after the other",
            photo(Passes::PerColour, &[(1, 1); 3], 2048),
            Ok(()),
        ),
        (
            "a JPEG, one colour after the other, that is too large",
            photo(Passes::PerColour, &[(1, 1); 3], 2700),
            too_much,
        ),
        (
            "a JPEG in several passes that is too large",
            photo(Passes::Progressive, &[(1, 1); 3], 3000),
            too_much,
        ),
        ("a JPEG with many passes", many_passes(4096, 90), Ok(())),
        (
            "a JPEG with too many passes",
            many_passes(4096, 5000),
            damaged,
        ),
    ]
}

#[test]
fn costly_pictures() {
    let try_one = |(name, file, expected): &(&str, Vec<u8>, Result<(), IconProblem>)| {
        assert!(
            u64::try_from(file.len()).unwrap() <= MAX_FILE_SIZE,
            "{name}: {}",
            file.len()
        );
        let start = Instant::now();
        let result = attempt_both(file);
        println!("{name}: {result:?}, {:?}", start.elapsed());
        assert_eq!(result.map(|_| ()), *expected, "{name}");
        // Far more than it takes; the computer may do other things too.
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{name}: {:?}",
            start.elapsed()
        );
    };
    // Four at a time, so that together they do not need much memory either.
    let costly = costly();
    std::thread::scope(|scope| {
        for first in 0..4 {
            let some = costly.iter().skip(first).step_by(4);
            scope.spawn(move || some.for_each(try_one));
        }
    });
}

/// Address space for a child process, half of which the program and its
/// libraries take without using it.
const ADDRESS_SPACE: u64 = 256 << 20;

/// Memory that a process may use, in MiB: the limit for decoding, the line of
/// tiles for scaling, the file, and the program itself.
const PEAK: u64 = 64 + 32;

/// The child process: tries one picture and says how it went.
#[test]
#[ignore = "started by another test"]
fn hostile_attempt() {
    let Ok(path) = std::env::var(FILE_VARIABLE) else {
        return;
    };
    let file = std::fs::read(path).unwrap();
    report(attempt_both(&file).map_or_else(|problem| Error::Icon(problem).code(), |_| "shown"));
}

#[test]
#[ignore = "takes a while; needs prlimit"]
fn costly_pictures_in_processes_of_their_own() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = folder.join(format!("icon-{}", std::process::id()));
    let mut bad = Vec::new();
    for (name, file, expected) in costly() {
        std::fs::write(&path, &file).unwrap();
        let attempt = attempt("costly::hostile_attempt", &path, ADDRESS_SPACE);
        println!(
            "{name}: {}, {} MiB, {:.2} s",
            attempt.code, attempt.peak, attempt.seconds
        );
        let expected = expected.map_or_else(|problem| Error::Icon(problem).code(), |()| "shown");
        if attempt.code != expected || attempt.peak > PEAK {
            bad.push(name);
        }
    }
    std::fs::remove_file(&path).unwrap();
    assert!(bad.is_empty(), "{bad:?}");
}
