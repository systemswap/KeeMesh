//! The hash of the header in the document of KDBX 3.1.

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    crypto::NoControl,
    kdbx::{Confirmed, Limits, LockedFile},
};
use sha2::{Digest, Sha256};

use crate::{
    Work, assert_says, code,
    forge::Forge,
    support::{PASSWORD, default_key},
};

fn unlock(file: Vec<u8>) -> Work {
    Box::new(move || {
        let locked = LockedFile::read(&file, &Limits::DESKTOP).unwrap();
        let key = default_key().composite();
        code(locked.unlock(&key, &Confirmed::nothing(), &NoControl)).into()
    })
}

/// A text that is much longer than a hash. There is memory for the document,
/// but not for a second copy of the text.
#[test]
fn a_hash_of_many_megabytes() {
    let prepare = || {
        let hash = "A".repeat(48 << 20);
        let document =
            format!("<KeePassFile><Meta><HeaderHash>{hash}</HeaderHash></Meta></KeePassFile>");
        let forge = Forge::version_3_1();
        let (inner, _) = forge.parts("<KeePassFile/>");
        let file = forge.file_from_parts(&inner, document.as_bytes(), PASSWORD);
        unlock(file)
    };
    let test = "header_hash::a_hash_of_many_megabytes";
    assert_says(test, prepare, "damaged-header-hash");
}

/// The hash is right each time, and there is much to read for it.
#[test]
fn thousands_of_hashes_of_a_large_header() {
    let prepare = || {
        let mut forge = Forge::version_3_1();
        // No program knows these fields.
        forge.extra_outer = (0..64).map(|_| (0, (200, vec![0; 65_535]))).collect();
        let (inner, _) = forge.parts("<KeePassFile/>");
        let header = forge.header(&forge.outer(&inner));
        let hash = STANDARD.encode(Sha256::digest(header));
        let elements = format!("<HeaderHash>{hash}</HeaderHash>").repeat(5000);
        let document = format!("<KeePassFile><Meta>{elements}</Meta></KeePassFile>");
        unlock(forge.file_from_parts(&inner, document.as_bytes(), PASSWORD))
    };
    let test = "header_hash::thousands_of_hashes_of_a_large_header";
    assert_says(test, prepare, "done");
}
