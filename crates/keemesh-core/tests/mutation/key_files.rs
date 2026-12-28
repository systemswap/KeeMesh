//! Damaged key files. A key file with a hash never gives another key without
//! a word: it is an error, or the content is no XML key file any more.

use std::collections::BTreeMap;

use keemesh_core::{
    Error,
    key::{CompositeKey, FileContext, KeyFile},
};
use sha2::{Digest, Sha256};

use crate::{bytes, maker::Maker, samples};

/// The key that a key file alone gives.
fn key_of(content: &[u8]) -> Result<Vec<u8>, Error> {
    let file = KeyFile::parse(content)?;
    let key = CompositeKey::new(vec![Box::new(file)])?;
    Ok(key.combine(&FileContext::new(&[0; 32]))?.expose().to_vec())
}

/// The key of a content that has none of the known forms.
fn key_of_any_file(content: &[u8]) -> Vec<u8> {
    Sha256::digest(Sha256::digest(content)).to_vec()
}

const FILES: [&str; 5] = [
    "xml-v2.keyfile",
    "xml-v1.keyfile",
    "hex64.keyfile",
    "raw32.keyfile",
    "any-file.keyfile",
];

/// Damages one of the key files and returns what became of it.
pub(crate) fn go(dice: &mut Maker) -> &'static str {
    let name = dice.one_of(&FILES);
    let good = samples::key_file(name);
    let mut content = good.clone();
    if name.starts_with("xml") && dice.once_in(5) {
        content = in_utf_16(&content, dice.once_in(2));
    }
    bytes::change(dice, &mut content);
    let key = match key_of(&content) {
        Ok(key) => key,
        Err(error) => {
            assert!(name.starts_with("xml"), "{name}: {error}");
            return error.code();
        }
    };
    if content == good || key == key_of(&good).unwrap() {
        return "the same key";
    }
    if key == key_of_any_file(&content) {
        return "any other file";
    }
    // Any 32 bytes are a key themselves, also a piece of an XML key file.
    let is_raw = content.len() == 32 && key == Sha256::digest(&content).to_vec();
    if name == "xml-v2.keyfile" && !is_raw {
        assert!(!has_hash(&content), "another key in spite of the hash");
    }
    "another key"
}

/// Whether the tag of the key has an attribute with exactly this name. An
/// empty hash is none.
fn has_hash(content: &[u8]) -> bool {
    let is_utf_16 = content.starts_with(&[0xFF, 0xFE]) || content.starts_with(&[0xFE, 0xFF]);
    let bytes = content.iter().copied();
    let text: Vec<u8> = bytes.filter(|byte| *byte != 0 || !is_utf_16).collect();
    let text = String::from_utf8_lossy(&text);
    let tags = text.split("<Data").skip(1);
    let tags = tags.filter_map(|rest| rest.split('>').next());
    let mut attributes = tags.flat_map(str::split_ascii_whitespace);
    attributes.any(|part| part.starts_with("Hash=\"") && !part.starts_with("Hash=\"\""))
}

fn in_utf_16(text: &[u8], is_little: bool) -> Vec<u8> {
    let text = str::from_utf8(text).unwrap();
    let units = core::iter::once(0xFEFF).chain(text.encode_utf16());
    let bytes = |unit: u16| match is_little {
        true => unit.to_le_bytes(),
        false => unit.to_be_bytes(),
    };
    units.flat_map(bytes).collect()
}

#[test]
fn damaged_key_files_are_an_error_or_no_key_files() {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 0..5000 {
        *seen.entry(go(&mut Maker::new(seed, false))).or_default() += 1;
    }
    for outcome in ["the same key", "any other file", "another key"] {
        assert!(seen.contains_key(outcome), "{seen:?}");
    }
    assert!(seen.keys().any(|code| code.starts_with("key-file")));
}
