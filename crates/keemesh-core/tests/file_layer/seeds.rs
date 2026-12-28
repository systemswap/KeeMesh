//! First versions of files for the corpus. The other programs keep the cipher
//! and the key derivation of a file but have no option to choose them, so
//! they open one of these and write the whole file anew.

use std::path::PathBuf;

use crate::{
    forge::{self, Forge, Item},
    samples::RICH,
    support::CLASSIC,
};

const MIB: u64 = 1 << 20;

fn argon2(identifier: [u8; 16], version: u32) -> Vec<Item> {
    forge::kdf_argon2(identifier, MIB, 2, 2, version)
}

/// The names and settings of the files for `make-corpus.sh`.
fn seeds() -> Vec<(String, Forge)> {
    let kdfs: [(&str, Vec<Item>); 3] = [
        ("aeskdf", forge::kdf_aes(forge::KDF_AES, 6000)),
        ("argon2d", argon2(forge::KDF_ARGON2D, 0x13)),
        ("argon2id", argon2(forge::KDF_ARGON2ID, 0x13)),
    ];
    let ciphers = [
        ("aes256", forge::AES256),
        ("chacha20", forge::CHACHA20),
        ("twofish", forge::TWOFISH),
    ];
    let mut out = Vec::new();
    for (cipher_name, cipher) in ciphers {
        for (kdf_name, kdf) in &kdfs {
            let forge = Forge {
                minor: 0,
                cipher,
                kdf: kdf.clone(),
                ..Forge::default()
            };
            out.push((format!("kdbx40-{cipher_name}-{kdf_name}"), forge));
        }
        let old = Forge {
            cipher,
            kdf: forge::kdf_aes(forge::KDF_AES, 6000),
            ..Forge::version_3_1()
        };
        out.push((format!("kdbx31-{cipher_name}-aeskdf"), old.clone()));
        let uncompressed = Forge {
            compress: false,
            ..old
        };
        let name = format!("kdbx31-{cipher_name}-aeskdf-uncompressed");
        out.push((name, uncompressed));
        let uncompressed = Forge {
            minor: 0,
            cipher,
            compress: false,
            kdf: argon2(forge::KDF_ARGON2ID, 0x13),
            ..Forge::default()
        };
        let name = format!("kdbx40-{cipher_name}-argon2id-uncompressed");
        out.push((name, uncompressed));
    }
    let special = [
        (
            "kdbx40-aes256-argon2d-v10",
            argon2(forge::KDF_ARGON2D, 0x10),
        ),
        (
            "kdbx40-aes256-argon2id-realistic",
            forge::kdf_argon2(forge::KDF_ARGON2ID, 64 * MIB, 2, 2, 0x13),
        ),
        (
            "kdbx40-aes256-aeskdf-realistic",
            forge::kdf_aes(forge::KDF_AES, 1_000_000),
        ),
    ];
    for (name, kdf) in special {
        let forge = Forge {
            minor: 0,
            kdf,
            ..Forge::default()
        };
        out.push((name.to_owned(), forge));
    }
    out
}

/// The names, contents and settings of the files for `make-corpus-original.sh`.
fn seeds_for_the_original() -> Vec<(&'static str, &'static str, Forge)> {
    let forge = |cipher, kdf| Forge {
        minor: 0,
        cipher,
        kdf,
        ..Forge::default()
    };
    let (aes, chacha) = (forge::AES256, forge::CHACHA20);
    let aes_kdf = forge::kdf_aes(forge::KDF_AES, 6000);
    let argon2d = argon2(forge::KDF_ARGON2D, 0x13);
    let argon2id = argon2(forge::KDF_ARGON2ID, 0x13);
    let uncompressed = Forge {
        compress: false,
        ..forge(chacha, aes_kdf.clone())
    };
    vec![
        ("kdbx40-aes256-aeskdf", CLASSIC, forge(aes, aes_kdf.clone())),
        (
            "kdbx40-aes256-argon2d",
            CLASSIC,
            forge(aes, argon2d.clone()),
        ),
        (
            "kdbx40-chacha20-argon2id",
            CLASSIC,
            forge(chacha, argon2id.clone()),
        ),
        ("kdbx40-chacha20-aeskdf-uncompressed", CLASSIC, uncompressed),
        ("kdbx41-aes256-argon2id", RICH, forge(aes, argon2id)),
        ("kdbx41-chacha20-argon2d-both", RICH, forge(chacha, argon2d)),
        (
            "kdbx41-aes256-aeskdf-keyfile-only",
            RICH,
            forge(aes, aes_kdf),
        ),
    ]
}

/// The folder and the password for the files.
fn target() -> (PathBuf, String) {
    let folder = std::env::var_os("KEEMESH_SEED_FOLDER").expect("a folder");
    let password = std::env::var("KEEMESH_SEED_PASSWORD").expect("a password");
    (PathBuf::from(folder), password)
}

/// Writes the files and a list of their names.
fn write(files: Vec<(String, Vec<u8>)>) {
    let (folder, _) = target();
    let mut names = String::new();
    for (name, file) in files {
        std::fs::write(folder.join(format!("{name}.kdbx")), file).expect("a new file");
        names.push_str(&format!("{name}\n"));
    }
    std::fs::write(folder.join("seeds.txt"), names).expect("a list of the files");
}

#[test]
#[ignore = "only for make-corpus.sh"]
fn write_seed_files() {
    let (_, password) = target();
    let files = seeds().into_iter().map(|(name, forge)| {
        let file = if forge.major == 3 {
            forge.file_with_header_hash(CLASSIC, &password)
        } else {
            forge.file(CLASSIC, &password)
        };
        (name, file)
    });
    write(files.collect());
}

#[test]
#[ignore = "only for make-corpus-original.sh"]
fn write_seed_files_for_the_original() {
    let (_, password) = target();
    let files = seeds_for_the_original().into_iter();
    let files =
        files.map(|(name, xml, forge)| (format!("original-{name}"), forge.file(xml, &password)));
    write(files.collect());
}
