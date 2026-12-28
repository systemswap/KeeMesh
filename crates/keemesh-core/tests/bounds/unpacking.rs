//! Packed data that takes minutes and unpacks to little or nothing.
//!
//! The decoder makes its tables anew for every block, and a block can be ten
//! bits long. No limit for the size stops that, so it can be cancelled.

use std::cell::Cell;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    crypto::{Control, Progress},
    kdbx::{Confirmed, Limits, LockedFile},
    xml,
};

use crate::{
    Work, assert_says,
    doc::{unlocked, with_meta},
    forge::Forge,
    support::{CLASSIC, PASSWORD, default_key},
};

/// Cancels after being asked twenty times. The key derivation of the files
/// here asks less often.
#[derive(Default)]
struct SoonCancelled(Cell<usize>);

impl Control for SoonCancelled {
    fn is_cancelled(&self) -> bool {
        self.0.set(self.0.get() + 1);
        self.0.get() > 20
    }

    fn progress(&self, _: Progress) {}
}

const GZIP_HEAD: [u8; 10] = [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];

/// `front` in a block of its own, and then blocks for these many bytes, each
/// with the bits of `block`: not the last one, fixed codes, the content, the
/// end mark.
fn blocks(front: &[u8], block: &[u8], size: usize) -> Vec<u8> {
    let length = u16::try_from(front.len()).unwrap();
    let mut packed = GZIP_HEAD.to_vec();
    packed.push(0);
    packed.extend(length.to_le_bytes());
    packed.extend((!length).to_le_bytes());
    packed.extend(front);
    // Eight blocks end with a whole byte, whatever their length is.
    let bits = block.repeat(8);
    let bytes = bits.chunks(8).map(|bits| {
        let bits = bits.iter().enumerate();
        bits.fold(0, |byte, (place, bit)| byte | bit << place)
    });
    let bytes: Vec<u8> = bytes.collect();
    packed.extend(bytes.repeat(size / bytes.len()));
    packed
}

const EMPTY: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
const LETTER: &[u8] = &[0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];

fn payload_of(block: &'static [u8]) -> Work {
    let forge = Forge::default();
    let (inner, _) = forge.parts(CLASSIC);
    let packed = blocks(&forge.payload(&inner, b""), block, 16 << 20);
    let file = forge.file_from_payload(&inner, &packed, PASSWORD);
    Box::new(move || {
        let locked = LockedFile::read(&file, &Limits::DESKTOP).unwrap();
        let key = default_key().composite();
        let result = locked.unlock(&key, &Confirmed::nothing(), &SoonCancelled::default());
        result
            .map_or_else(|error| error.code(), |_| "opened")
            .into()
    })
}

#[test]
fn a_payload_of_empty_blocks_can_be_cancelled() {
    let test = "unpacking::a_payload_of_empty_blocks_can_be_cancelled";
    assert_says(test, || payload_of(EMPTY), "cancelled");
}

/// As much comes out of it as out of data that a program has packed badly.
#[test]
fn a_payload_with_a_block_for_every_letter_can_be_cancelled() {
    let test = "unpacking::a_payload_with_a_block_for_every_letter_can_be_cancelled";
    assert_says(test, || payload_of(LETTER), "cancelled");
}

/// The document is packed itself: these are 16 MiB in a file of a few KiB.
#[test]
fn an_attachment_of_empty_blocks_can_be_cancelled() {
    let prepare = || {
        let packed = STANDARD.encode(blocks(b"", EMPTY, 16 << 20));
        let list = format!("<Binary ID=\"0\" Compressed=\"True\">{packed}</Binary>");
        let file = unlocked(&with_meta(&format!("<Binaries>{list}</Binaries>")), &[]);
        Box::new(move || {
            let control = SoonCancelled::default();
            let result = xml::read_with(&file.payload, &Limits::DESKTOP, &control);
            result.map_or_else(|error| error.code(), |_| "read").into()
        }) as Work
    };
    let test = "unpacking::an_attachment_of_empty_blocks_can_be_cancelled";
    assert_says(test, prepare, "cancelled");
}
