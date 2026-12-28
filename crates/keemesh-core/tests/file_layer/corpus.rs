//! Files that another program has written, see `tests/corpus/README.md`.

use std::path::Path;

use keemesh_core::{
    crypto::{Argon2Variant, Argon2Version, Cipher, KdfParams},
    kdbx::{Compression, FormatVersion, Remarks, UnlockedFile},
};

use crate::{
    cli::Cli,
    compare::{self, Binary},
    samples::{CORPUS, Opened, RICH, folder, samples, table},
    support::{CLASSIC, Plain, TestKey, unlock},
    xml,
};

/// Too large for an export next to it.
const WITHOUT_EXPORT: &str = "long-fields.kdbx";

const MIB: u64 = 1 << 20;

fn find(name: &str) -> &'static Opened {
    let found = CORPUS.iter().find(|opened| opened.sample.name == name);
    found.expect("the file")
}

/// The name of a file says how it is locked. This keeps the corpus honest: a
/// tool that quietly chose something else would leave a gap.
fn assert_name_is_true(name: &str, file: &UnlockedFile) {
    let settings = &file.settings;
    let argon2 =
        |variant| matches!(&settings.kdf, KdfParams::Argon2(params) if params.variant == variant);
    for part in name.trim_end_matches(".kdbx").split('-') {
        let holds = match part {
            "kdbx31" => settings.version == FormatVersion::V3_1,
            "kdbx40" => settings.version == FormatVersion::V4_0,
            "kdbx41" => settings.version == FormatVersion::V4_1,
            "aes256" => settings.cipher == Cipher::Aes256,
            "chacha20" => settings.cipher == Cipher::ChaCha20,
            "twofish" => settings.cipher == Cipher::Twofish,
            "aeskdf" => matches!(settings.kdf, KdfParams::Aes(_)),
            "argon2d" => argon2(Argon2Variant::D),
            "argon2id" => argon2(Argon2Variant::Id),
            "v10" => matches!(&settings.kdf, KdfParams::Argon2(params)
                if params.version == Argon2Version::V10),
            "uncompressed" => settings.compression == Compression::None,
            "realistic" => match &settings.kdf {
                KdfParams::Argon2(params) => params.memory >= 64 * MIB,
                KdfParams::Aes(params) => params.rounds >= 1_000_000,
                _ => false,
            },
            _ => true,
        };
        assert!(holds, "{name} is not {part}: {settings:?}");
    }
    let uncompressed = name.contains("uncompressed");
    assert_eq!(settings.compression == Compression::None, uncompressed);
}

#[test]
fn every_file_opens_with_the_content_the_other_program_exports() {
    assert!(CORPUS.len() > 25);
    for opened in CORPUS.iter() {
        let sample = &opened.sample;
        assert_eq!(opened.file.remarks, Remarks::default(), "{}", sample.name);
        assert_name_is_true(&sample.name, &opened.file);
        // The target `original` compares the files of the original.
        if sample.name == WITHOUT_EXPORT || sample.is_from_the_original() {
            continue;
        }
        let export = Path::new("exports").join(&sample.name);
        let export = std::fs::read(folder().join(export.with_extension("xml"))).expect("export");
        compare::assert_same_as_export(&sample.name, &opened.content.document, &export);
    }
}

/// The same with the program itself, which also proves that the exports in
/// the corpus are the ones of these files.
#[test]
fn the_other_program_reads_the_same() {
    let Some(cli) = Cli::find() else { return };
    for Opened {
        sample, content, ..
    } in CORPUS.iter()
    {
        let export = cli.export(&sample.path, &sample.key).expect("an export");
        // It drops or replaces some things that only the original writes.
        if sample.is_from_the_original() {
            continue;
        }
        compare::assert_same_as_export(&sample.name, &content.document, &export);
    }
}

#[test]
fn long_fields_are_complete() {
    let mut entries = Vec::new();
    let content = &find(WITHOUT_EXPORT).content;
    content.document.all("Entry", &mut entries);
    assert_eq!(entries[0].field("Notes"), "x".repeat(1 << 20));
    assert_eq!(entries[0].field("Long secret"), "x".repeat(100 << 10));
}

/// Finds an entry by a path such as `/Group/Title` and returns the content of
/// one of its attachments.
fn attachment<'a>(content: &'a Plain, entry: &str, name: &str) -> &'a Binary {
    let root = content.document.child("Root");
    let mut group = root.and_then(|root| root.child("Group"));
    let mut names: Vec<&str> = entry.trim_start_matches('/').split('/').collect();
    let title = names.pop().unwrap();
    for name in names {
        let children = group.expect("the group").children.iter();
        group = children
            .filter(|child| child.name == "Group")
            .find(|child| child.child_text("Name") == name);
    }
    let children = &group.expect("the group").children;
    let entry = children
        .iter()
        .find(|node| node.name == "Entry" && node.field("Title") == title)
        .expect("the entry");
    let binary = entry
        .children
        .iter()
        .find(|child| child.name == "Binary" && child.child_text("Key") == name);
    let value = binary.and_then(|binary| binary.child("Value")).unwrap();
    let index: usize = value.attr("Ref").unwrap().parse().unwrap();
    &content.attachments[index]
}

#[test]
fn attachments_are_the_same_byte_for_byte() {
    let cli = Cli::find();
    let table = table("attachments.tsv");
    assert!(table.len() > 5);
    for line in &table {
        let [file, entry, name, hash] = &line[..] else {
            panic!("{line:?}");
        };
        let Opened {
            sample, content, ..
        } = find(file);
        let (_, data) = attachment(content, entry, name);
        assert_eq!(compare::sha256_hex(data), *hash, "{line:?}");
        if let Some(cli) = &cli {
            let exported = cli.attachment(&sample.path, entry, name, &sample.key);
            assert_eq!(exported.as_ref(), Ok(data), "{line:?}");
        }
    }
}

/// Attachments that only the history refers to are there as well.
#[test]
fn attachments_are_those_of_the_source() {
    // The other program does not keep the flag for protection in every case,
    // so only the contents are compared.
    let contents = |list: Vec<Binary>| {
        let mut out: Vec<Vec<u8>> = list.into_iter().map(|(_, data)| data).collect();
        out.sort();
        out
    };
    for (name, source) in [
        ("kdbx31-password.kdbx", CLASSIC),
        ("kdbx41-password.kdbx", RICH),
    ] {
        let expected = compare::take_binaries(&mut xml::parse(source.as_bytes()));
        let found = find(name).content.attachments.clone();
        assert_eq!(contents(found), contents(expected), "{name}");
    }
}

#[test]
fn a_wrong_or_incomplete_key_is_reported_as_such() {
    let other_file = b"another key file".to_vec();
    let quick = |name: &str| name.ends_with("-both.kdbx") || name.contains("-argon2");
    for sample in samples().iter().filter(|sample| quick(&sample.name)) {
        let mut keys = vec![TestKey::password("wrong")];
        keys.push(TestKey {
            password: sample.key.password.clone(),
            key_file: Some(other_file.clone()),
        });
        if sample.key.password.is_some() && sample.key.key_file.is_some() {
            keys.push(TestKey {
                key_file: None,
                ..sample.key.clone()
            });
            keys.push(TestKey {
                password: None,
                ..sample.key.clone()
            });
        }
        for key in keys {
            let error = unlock(&sample.data, &key).err();
            assert_eq!(
                error,
                Some(keemesh_core::Error::WrongKey),
                "{}",
                sample.name
            );
        }
    }
}
