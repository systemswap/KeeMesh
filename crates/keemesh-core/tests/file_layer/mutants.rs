//! Damaged and hostile files (TEST-31).
//!
//! A file can come from anybody. The first families need no password: they
//! change what everybody can change. The others are correctly encrypted and
//! hostile inside, like a file from somebody who shares the password.

use std::io::Read;

use crate::{
    forge::{self, Field, Forge, Item},
    support::{CLASSIC, PASSWORD},
};

pub(crate) struct Mutant {
    pub(crate) family: &'static str,
    pub(crate) name: String,
    pub(crate) data: Vec<u8>,
}

/// Sizes that a field or a block can claim: nothing, a little, more than
/// there is, and the values around the change of the sign.
const SIZES: [u32; 7] = [0, 1, 3, 100_000, 0x7FFF_FFFF, 0x8000_0000, u32::MAX];

fn wrong_sizes(right: u32) -> impl Iterator<Item = u32> {
    let near = [right.wrapping_sub(1), right + 1];
    let sizes = SIZES.into_iter().chain(near);
    sizes.filter(move |size| *size != right)
}

/// A small generator with a fixed start, so that every run sees the same
/// files.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % sides as u64) as usize
    }

    /// Changes one to three different bytes, each in one bit or in several.
    fn damage(&mut self, data: &mut [u8]) -> String {
        let mut places = Vec::new();
        let mut used = Vec::new();
        for _ in 0..=self.roll(3) {
            let at = self.roll(data.len());
            // The same byte twice could be the one from before again.
            if used.contains(&at) {
                continue;
            }
            used.push(at);
            let mask = if self.roll(2) == 0 {
                1 << self.roll(8)
            } else {
                1 + self.roll(255)
            };
            data[at] ^= mask as u8;
            places.push(format!("{at} xor {mask:#04x}"));
        }
        places.join(", ")
    }
}

struct Collection {
    dice: Dice,
    mutants: Vec<Mutant>,
}

impl Collection {
    fn push(&mut self, family: &'static str, name: String, data: Vec<u8>) {
        self.mutants.push(Mutant { family, name, data });
    }

    /// Changes at random places of `data`, each turned into a file.
    fn damage(
        &mut self,
        family: &'static str,
        version: &str,
        count: usize,
        data: &[u8],
        to_file: impl Fn(&[u8]) -> Vec<u8>,
    ) {
        for _ in 0..count {
            let mut changed = data.to_vec();
            let places = self.dice.damage(&mut changed);
            self.push(family, format!("{version}, {places}"), to_file(&changed));
        }
    }
}

/// All mutants of small files. Large ones come from [`bombs`].
pub(crate) fn all() -> Vec<Mutant> {
    let mut out = Collection {
        dice: Dice(0x0123_4567_89AB_CDEF),
        mutants: Vec::new(),
    };
    let new = Forge {
        kdf: forge::kdf_argon2(forge::KDF_ARGON2ID, 1 << 20, 1, 1, 0x13),
        block_size: 1000,
        ..Forge::default()
    };
    let old = Forge {
        block_size: 1000,
        ..Forge::version_3_1()
    };
    for (version, forge) in [("4.1", &new), ("3.1", &old)] {
        without_password(&mut out, version, forge);
        header_fields(&mut out, version, forge);
        with_password(&mut out, version, forge);
    }
    key_derivations(&mut out);
    blocks_of_version_4(&mut out, &new);
    blocks_of_version_3_1(&mut out, &old);
    inner_headers(&mut out);
    documents(&mut out);
    out.mutants
}

fn without_password(out: &mut Collection, version: &str, forge: &Forge) {
    let file = forge.file_with_header_hash(CLASSIC, PASSWORD);
    out.push("untouched", version.into(), file.clone());
    for len in 0..file.len() {
        let name = format!("{version}, {len} bytes left");
        out.push("truncated", name, file[..len].to_vec());
    }
    out.damage("changed", version, 1500, &file, <[u8]>::to_vec);
    if forge.major == 4 {
        // The plain hash of the header is no obstacle for an attacker.
        let len = forge::read_header(&file).header_len;
        out.damage("changed header", version, 1000, &file[..len], |header| {
            let mut data = [header, &file[len..]].concat();
            forge::fix_header_hash(&mut data, len);
            data
        });
    }
}

/// Wrong sizes of every field of the outer header, in two ways: the size
/// lies about the content, or the content really has that size.
fn header_fields(out: &mut Collection, version: &str, forge: &Forge) {
    let (inner, xml) = forge.parts(CLASSIC);
    let payload = forge::gzip(&forge.payload(&inner, &xml));
    let fields = forge.outer(&inner);
    let width = if forge.major == 3 { 2 } else { 4 };
    let mut at = 12;
    for (id, value) in &fields {
        for size in SIZES {
            let mut header = forge.header(&fields);
            header[at + 1..at + 1 + width].copy_from_slice(&size.to_le_bytes()[..width]);
            let name = format!("{version}, field {id}, size {size}");
            let file = forge.file_from_header(header, &payload, PASSWORD);
            out.push("wrong size of a header field", name, file);
        }
        for size in [0, 1, 3, 4, 7, 15, 31, 33, 60_000] {
            let forge = Forge {
                claimed: vec![(*id, vec![1; size])],
                ..forge.clone()
            };
            let name = format!("{version}, field {id} with {size} bytes");
            let file = forge.file(CLASSIC, PASSWORD);
            out.push("header field of another size", name, file);
        }
        at += 1 + width + value.len();
    }
    let mut many = fields.clone();
    many.extend(vec![(99, Vec::new()); 1_000_000]);
    let file = forge.file_from_header(forge.header(&many), &payload, PASSWORD);
    let name = format!("{version}, a million empty fields");
    out.push("many header fields", name, file);
}

fn with_password(out: &mut Collection, version: &str, forge: &Forge) {
    let (inner, xml) = forge.parts(CLASSIC);
    let plain = forge.payload(&inner, &xml);
    let packed = forge::gzip(&plain);
    let to_file = |payload: &[u8]| forge.file_from_payload(&inner, payload, PASSWORD);
    out.damage("changed content", version, 500, &plain, |plain| {
        to_file(&forge::gzip(plain))
    });
    out.damage("changed compressed content", version, 500, &packed, to_file);
    for len in (0..200).chain((200..plain.len()).step_by(17)) {
        let name = format!("{version}, {len} bytes left");
        let file = to_file(&forge::gzip(&plain[..len]));
        out.push("truncated content", name, file);
    }
    for len in 0..packed.len() {
        let name = format!("{version}, {len} bytes left");
        out.push(
            "truncated compressed content",
            name,
            to_file(&packed[..len]),
        );
    }
}

/// Costs and forms of the key derivation, only claimed in the header.
fn key_derivations(out: &mut Collection) {
    let argon2 = |memory: u64, iterations: u64, lanes: u32, version: u32| {
        forge::kdf_argon2(forge::KDF_ARGON2ID, memory, iterations, lanes, version)
    };
    let mut kdfs: Vec<(String, Vec<Item>)> = Vec::new();
    for shift in [0, 10, 12, 13, 30, 31, 32, 40, 42, 63] {
        for memory in [(1 << shift) - 1, 1 << shift, (1 << shift) + (1 << 20)] {
            kdfs.push((format!("memory {memory}"), argon2(memory, 1, 1, 0x13)));
        }
    }
    for iterations in [0, 1 << 20, 1 << 32, (1 << 32) + 1, u64::MAX] {
        let kdf = argon2(1 << 20, iterations, 1, 0x13);
        kdfs.push((format!("{iterations} iterations"), kdf));
    }
    for lanes in [0, 3, 129, 255, 1 << 16, 1 << 24, u32::MAX] {
        for memory in [1 << 20, 1 << 30] {
            let kdf = argon2(memory, 1, lanes, 0x13);
            kdfs.push((format!("{lanes} lanes, memory {memory}"), kdf));
        }
    }
    for version in [0, 0x11, u32::MAX] {
        kdfs.push((format!("version {version}"), argon2(1 << 20, 1, 1, version)));
    }
    for rounds in [0, 1 << 32, u64::MAX] {
        let kdf = forge::kdf_aes(forge::KDF_AES, rounds);
        kdfs.push((format!("{rounds} rounds of AES"), kdf));
    }
    let good = argon2(1 << 20, 1, 1, 0x13);
    for (position, (_, name, _)) in good.iter().enumerate() {
        let mut missing = good.clone();
        missing.remove(position);
        kdfs.push((format!("without {name}"), missing));
        for size in [0, 1, 3, 100_000] {
            let mut other = good.clone();
            other[position].2 = vec![1; size];
            kdfs.push((format!("{name} with {size} bytes"), other));
        }
        for kind in [0x04, 0x05, 0x08, 0x18, 0x42, 0x77] {
            let mut other = good.clone();
            other[position].0 = kind;
            kdfs.push((format!("{name} with type {kind:#04x}"), other));
        }
    }
    let mut dictionaries: Vec<(String, Vec<u8>)> = kdfs
        .into_iter()
        .map(|(name, kdf)| (name, forge::write_dictionary(&kdf)))
        .collect();
    let written = forge::write_dictionary(&good);
    for len in 0..written.len() {
        dictionaries.push((format!("{len} bytes left"), written[..len].to_vec()));
    }
    let mut at = 2;
    for (_, name, value) in &good {
        for place in [at + 1, at + 5 + name.len()] {
            for size in SIZES {
                let mut wrong = written.clone();
                wrong[place..place + 4].copy_from_slice(&size.to_le_bytes());
                dictionaries.push((format!("size {size} at {place}"), wrong));
            }
        }
        at += 9 + name.len() + value.len();
    }
    let item = (0x42, String::new(), Vec::new());
    let many = forge::write_dictionary(&vec![item; 1_000_000]);
    dictionaries.push(("a million items".into(), many));
    for (name, dictionary) in dictionaries {
        let forge = Forge {
            claimed: vec![(11, dictionary)],
            ..Forge::default()
        };
        let file = forge.file(CLASSIC, PASSWORD);
        out.push("key derivation", format!("4.1, {name}"), file);
    }
    for rounds in [0, 1 << 32, u64::MAX] {
        let forge = Forge {
            claimed: vec![(6, rounds.to_le_bytes().to_vec())],
            ..Forge::version_3_1()
        };
        let file = forge.file(CLASSIC, PASSWORD);
        out.push("key derivation", format!("3.1, {rounds} rounds"), file);
    }
}

/// Sizes of the HMAC blocks, and blocks that are missing, repeated or
/// exchanged.
fn blocks_of_version_4(out: &mut Collection, forge: &Forge) {
    let family = "blocks of version 4";
    let file = forge.file(CLASSIC, PASSWORD);
    let start = forge::read_header(&file).header_len + 64;
    let mut blocks = Vec::new();
    let mut at = start;
    while at < file.len() {
        let size = u32::from_le_bytes(file[at + 32..at + 36].try_into().unwrap());
        for wrong in wrong_sizes(size) {
            let mut changed = file.clone();
            changed[at + 32..at + 36].copy_from_slice(&wrong.to_le_bytes());
            let name = format!("size {wrong} instead of {size}");
            out.push(family, name, changed);
        }
        let end = at + 36 + size as usize;
        blocks.push(&file[at..end]);
        at = end;
    }
    assert!(blocks.len() > 2);
    let head = &file[..start];
    let mut push = |name: &str, blocks: &[&[u8]]| {
        out.push(family, name.into(), [head, &blocks.concat()].concat());
    };
    push("no block at all", &[]);
    push("only the closing block", &blocks[blocks.len() - 1..]);
    push("without the closing block", &blocks[..blocks.len() - 1]);
    push("without the first block", &blocks[1..]);
    let mut changed = blocks.clone();
    changed.swap(0, 1);
    push("two blocks exchanged", &changed);
    let mut changed = blocks.clone();
    changed.insert(1, blocks[0]);
    push("the first block twice", &changed);
}

/// The same for the hashed blocks, whose hashes everybody with the password
/// can make fit.
fn blocks_of_version_3_1(out: &mut Collection, forge: &Forge) {
    let family = "blocks of version 3.1";
    let (inner, xml) = forge.parts(CLASSIC);
    let header = forge.header(&forge.outer(&inner));
    let blocks = forge.hashed_blocks(&forge::gzip(&xml));
    let mut push = |name: String, blocks: &[u8]| {
        let file = forge.file_from_blocks(header.clone(), blocks, PASSWORD);
        out.push(family, name, file);
    };
    let mut at = 32;
    while at < blocks.len() {
        let size = u32::from_le_bytes(blocks[at + 36..at + 40].try_into().unwrap());
        for wrong in wrong_sizes(size) {
            let mut changed = blocks.clone();
            changed[at + 36..at + 40].copy_from_slice(&wrong.to_le_bytes());
            push(format!("size {wrong} instead of {size}"), &changed);
        }
        for number in [1, 2, u32::MAX] {
            let mut changed = blocks.clone();
            let place = &mut changed[at..at + 4];
            let old = u32::from_le_bytes(place.try_into().unwrap());
            place.copy_from_slice(&old.wrapping_add(number).to_le_bytes());
            push(format!("block {old} moved by {number}"), &changed);
        }
        let mut changed = blocks.clone();
        changed[at + 4] ^= 1;
        push(format!("another hash at {at}"), &changed);
        at += 40 + size as usize;
    }
    for len in 0..blocks.len() {
        push(format!("{len} bytes left"), &blocks[..len]);
    }
}

fn inner_headers(out: &mut Collection) {
    let forge = Forge::default();
    let (inner, xml) = forge.parts(CLASSIC);
    let mut at = 0;
    let payload = forge.payload(&inner, &xml);
    for (position, (id, value)) in inner.iter().enumerate() {
        for size in SIZES {
            let mut wrong = payload.clone();
            wrong[at + 1..at + 5].copy_from_slice(&size.to_le_bytes());
            let file = forge.file_from_payload(&inner, &forge::gzip(&wrong), PASSWORD);
            out.push("inner header", format!("field {id}, size {size}"), file);
        }
        for size in [0, 1, 3, 5] {
            let mut other = inner.clone();
            other[position].1 = vec![1; size];
            let file = forge.file_from_parts(&other, &xml, PASSWORD);
            out.push("inner header", format!("field {id}, {size} bytes"), file);
        }
        at += 5 + value.len();
    }
    let many: Vec<Field> = [&inner[..], &vec![(3, Vec::new()); 1_000_000]].concat();
    let file = forge.file_from_parts(&many, &xml, PASSWORD);
    out.push("inner header", "a million empty attachments".into(), file);
    let many: Vec<Field> = [&inner[..], &vec![(3, vec![0]); 1_000_000]].concat();
    let file = forge.file_from_parts(&many, &xml, PASSWORD);
    out.push("inner header", "a million small attachments".into(), file);
}

/// Documents that are not what they should be. Both versions get them, as
/// KDBX 3.1 has to look for the hash of its header.
fn documents(out: &mut Collection) {
    let entities: String = (1..10)
        .map(|i| {
            let inner = format!("&e{};", i - 1).repeat(10);
            format!("<!ENTITY e{i} \"{inner}\">")
        })
        .collect();
    let deep = |name: &str, depth: usize| {
        let (open, close) = (format!("<{name}>"), format!("</{name}>"));
        format!("<Meta>{}{}</Meta>", open.repeat(depth), close.repeat(depth))
    };
    let documents = [
        ("nothing", String::new()),
        ("only spaces", " ".repeat(1000)),
        ("not text", "\0\u{1}\u{2}".repeat(100)),
        ("never closed", "<KeePassFile>".repeat(1000)),
        ("closed only", "</KeePassFile>".repeat(1000)),
        ("a tag without end", format!("<{}", "a".repeat(1 << 20))),
        ("a comment without end", "<!-- <Meta>".repeat(1000)),
        (
            "many attributes",
            format!("<a {}/>", "b=\"c\" ".repeat(100_000)),
        ),
        ("elements", format!("<a>{}</a>", "<b/>".repeat(500_000))),
        ("a long text", format!("<a>{}</a>", "b".repeat(4 << 20))),
        ("nested groups", deep("Group", 200_000)),
        ("nested hashes", deep("HeaderHash", 200_000)),
        (
            "nested entities",
            format!(
                "<!DOCTYPE KeePassFile [<!ENTITY e0 \"0123456789\">{entities}]>\
                 <KeePassFile><Meta><HeaderHash>&e9;</HeaderHash></Meta></KeePassFile>"
            ),
        ),
        (
            "an entity from a file",
            "<!DOCTYPE KeePassFile [<!ENTITY e SYSTEM \"file:///etc/hostname\">]>\
             <KeePassFile><Meta><HeaderHash>&e;</HeaderHash></Meta></KeePassFile>"
                .into(),
        ),
        (
            "two hashes",
            "<KeePassFile><Meta><HeaderHash>AA==</HeaderHash>\
             <HeaderHash>AA==</HeaderHash></Meta></KeePassFile>"
                .into(),
        ),
        (
            "a long hash",
            format!(
                "<KeePassFile><Meta><HeaderHash>{}</HeaderHash></Meta></KeePassFile>",
                "AAAA".repeat(1 << 20)
            ),
        ),
    ];
    for (version, forge) in [("4.1", Forge::default()), ("3.1", Forge::version_3_1())] {
        for (name, document) in &documents {
            let (inner, _) = forge.parts(CLASSIC);
            let file = forge.file_from_parts(&inner, document.as_bytes(), PASSWORD);
            out.push("document", format!("{version}, {name}"), file);
        }
    }
}

/// A file whose key derivation takes this many bytes.
pub(crate) fn expensive(memory: u64) -> Mutant {
    let kdf = forge::kdf_argon2(forge::KDF_ARGON2ID, memory, 1, 1, 0x13);
    let forge = Forge {
        claimed: vec![(11, forge::write_dictionary(&kdf))],
        ..Forge::default()
    };
    Mutant {
        family: "key derivation",
        name: format!("4.1, memory {memory}"),
        data: forge.file(CLASSIC, PASSWORD),
    }
}

/// Small files that unpack to this many MiB of zeros, once as the document
/// and once as an attachment.
pub(crate) fn bombs(mib: &[u64]) -> Vec<Mutant> {
    let mut out = Vec::new();
    for mib in mib {
        for (version, forge) in [("4.1", Forge::default()), ("3.1", Forge::version_3_1())] {
            let (inner, _) = forge.parts(CLASSIC);
            let start = forge.payload(&inner, b"");
            let mut starts = vec![("document", start.clone())];
            if forge.major == 4 {
                let mut start = start[..start.len() - 5].to_vec();
                start.push(3);
                start.extend(0x7FFF_FFFFu32.to_le_bytes());
                starts.push(("attachment", start));
            }
            for (place, start) in starts {
                let zeros = std::io::repeat(0).take(mib << 20);
                let mut encoder =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                std::io::copy(&mut start.chain(zeros), &mut encoder).unwrap();
                let payload = encoder.finish().unwrap();
                out.push(Mutant {
                    family: "decompression bomb",
                    name: format!("{version}, {mib} MiB as {place}"),
                    data: forge.file_from_payload(&inner, &payload, PASSWORD),
                });
            }
        }
    }
    out
}
