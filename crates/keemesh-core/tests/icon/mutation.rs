//! Damages good pictures at random, a million times on demand:
//!
//! ```text
//! cargo test -p keemesh-core --test icon a_million -- --ignored --nocapture
//! ```

use std::{
    collections::BTreeMap,
    io::Read,
    time::{Duration, Instant},
};

use flate2::read::ZlibDecoder;

use crate::{
    hostile::{attempt_both, samples},
    jpeg::section,
    png::{self, chunk},
};

/// A small generator with a fixed start, so that every run sees the same
/// files.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from((self.0 >> 16) % u64::try_from(sides).unwrap()).unwrap()
    }

    fn byte(&mut self) -> u8 {
        u8::try_from(self.roll(256)).unwrap()
    }

    /// Changes a file in one to four places: a bit, a byte, a piece that is
    /// removed, repeated or filled.
    fn damage(&mut self, file: &mut Vec<u8>) {
        for _ in 0..=self.roll(4) {
            let at = self.roll(file.len());
            let end = file.len().min(at + 1 + self.roll(12));
            match self.roll(8) {
                0..=2 => file[at] ^= 1 << self.roll(8),
                3 | 4 => file[at] = self.byte(),
                5 => drop(file.drain(at..end)),
                6 => {
                    let piece = file[at..end].to_vec();
                    file.splice(at..at, piece);
                }
                _ => {
                    let value = [0, 0xFF, self.byte()][self.roll(3)];
                    file[at..end].fill(value);
                }
            }
            if file.is_empty() {
                file.push(0);
            }
        }
    }

    /// Changes up to two sections of a file and leaves everything around
    /// them in order: the content is damaged, or the section is missing, there
    /// twice or in another place. The lengths and checksums are right.
    fn damage_sections(&mut self, file: &mut Vec<u8>) {
        let (mut sections, rest) = sections(file);
        for _ in 0..self.roll(3) {
            let at = self.roll(sections.len());
            let (name, content) = &mut sections[at];
            match self.roll(8) {
                0 => drop(sections.remove(at)),
                1 => {
                    let copy = sections[at].clone();
                    sections.insert(self.roll(sections.len()), copy);
                }
                2 => {
                    let other = self.roll(sections.len());
                    sections.swap(at, other);
                }
                // The picture data itself, and not the packed form of it.
                3..=5 if name == b"IDAT" => {
                    let mut data = Vec::new();
                    let _ = ZlibDecoder::new(&content[..]).read_to_end(&mut data);
                    data.push(0);
                    self.damage(&mut data);
                    *content = png::zlib(&data);
                }
                _ => {
                    content.push(0);
                    self.damage(content);
                    content.pop();
                }
            }
        }
        *file = join(&sections, &rest);
    }
}

/// The name of a section, or its marker in a JPEG, and its content.
pub(crate) type Section = (Vec<u8>, Vec<u8>);

/// The sections of a file with their names, and what follows them: nothing in
/// a PNG, and the picture data in a JPEG.
pub(crate) fn sections(file: &[u8]) -> (Vec<Section>, Vec<u8>) {
    let mut sections = Vec::new();
    if let Some(mut rest) = file.strip_prefix(png::SIGNATURE) {
        while !rest.is_empty() {
            let length = u32::from_be_bytes(rest[..4].try_into().unwrap());
            let end = 8 + usize::try_from(length).unwrap();
            sections.push((rest[4..8].to_vec(), rest[8..end].to_vec()));
            rest = &rest[end + 4..];
        }
        return (sections, Vec::new());
    }
    let mut rest = file.strip_prefix(&[0xFF, 0xD8]).unwrap();
    loop {
        let end = 2 + usize::from(u16::from_be_bytes([rest[2], rest[3]]));
        sections.push((rest[..2].to_vec(), rest[4..end].to_vec()));
        let is_last = rest[1] == 0xDA;
        rest = &rest[end..];
        if is_last {
            return (sections, rest.to_vec());
        }
    }
}

/// The opposite of [`sections`].
pub(crate) fn join(sections: &[Section], rest: &[u8]) -> Vec<u8> {
    let is_png = sections.iter().all(|(name, _)| name.len() == 4);
    let start = if is_png {
        png::SIGNATURE
    } else {
        &[0xFF, 0xD8]
    };
    let sections = sections.iter().flat_map(|(name, content)| {
        if is_png {
            chunk(name[..].try_into().unwrap(), content)
        } else {
            section(name[1], content)
        }
    });
    start
        .iter()
        .copied()
        .chain(sections)
        .chain(rest.iter().copied())
        .collect()
}

/// Makes the checksums of a PNG right again. Otherwise nearly every change
/// would be found there, and nothing behind it would be tried.
fn repair(file: &mut [u8]) {
    let mut start = 8;
    while let Some(length) = file.get(start..start + 4) {
        let length = u32::from_be_bytes(length.try_into().unwrap());
        let content = start + 8;
        let end = content.saturating_add(usize::try_from(length).unwrap());
        if end + 4 > file.len() {
            return;
        }
        let name: [u8; 4] = file[start + 4..content].try_into().unwrap();
        let right = chunk(&name, &file[content..end]);
        file[end..end + 4].copy_from_slice(&right[right.len() - 4..]);
        start = end + 4;
    }
}

/// Tries this many damaged pictures and counts what comes out.
fn mutate(seed: u64, count: usize) -> BTreeMap<String, usize> {
    let samples = samples();
    let mut dice = Dice(seed);
    let mut results = BTreeMap::new();
    for round in 0..count {
        let (name, sample) = &samples[round % samples.len()];
        let mut file = sample.clone();
        dice.damage_sections(&mut file);
        if dice.roll(2) > 0 {
            dice.damage(&mut file);
        }
        if dice.roll(4) > 0 && !name.starts_with("JPEG") {
            repair(&mut file);
        }
        let start = Instant::now();
        let result = std::panic::catch_unwind(|| attempt_both(&file));
        let result = match result {
            Ok(result) => result.map_or_else(|problem| format!("{problem:?}"), |_| "shown".into()),
            Err(_) => {
                let digits: String = file.iter().map(|byte| format!("{byte:02x}")).collect();
                println!("PANIC, {name}, seed {seed}, round {round}: {digits}");
                "PANIC".into()
            }
        };
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "seed {seed}, round {round}"
        );
        *results.entry(result).or_default() += 1;
    }
    results
}

#[test]
fn damaged_pictures() {
    let results = mutate(0x0123_4567_89AB_CDEF, 5000);
    println!("{results:?}");
    assert!(!results.contains_key("PANIC"), "{results:?}");
    // They reach the decoders and not only the first checks.
    assert!(
        results["shown"] > 500 && results["Damaged"] > 500,
        "{results:?}"
    );
}

#[test]
#[ignore = "takes a while"]
fn a_million_damaged_pictures() {
    let start = |seed: u64| {
        let seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        std::thread::spawn(move || mutate(seed, 250_000))
    };
    let threads: Vec<_> = (1..=4).map(start).collect();
    let results: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    println!("{results:#?}");
    assert!(results.iter().all(|results| !results.contains_key("PANIC")));
}
