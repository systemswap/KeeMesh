//! Files that another program has written, see `tests/corpus/README.md`.

use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

use keemesh_core::{
    crypto::{Argon2Variant, Argon2Version, Cipher, KdfParams},
    kdbx::{Compression, FormatVersion, Remarks, TransformedKey, UnlockedFile},
};

use crate::{
    cli::Cli,
    compare::{self, Binary},
    forge::{self, Forge, Item},
    support::{CLASSIC, Plain, TestKey, plain, unlock},
    xml,
};

/// A document with everything that KDBX 4.1 knows.
pub(crate) const RICH: &str = include_str!("../../../../tests/corpus/source/rich.xml");

/// Too large for an export next to it.
const WITHOUT_EXPORT: &str = "long-fields.kdbx";

const MIB: u64 = 1 << 20;

/// A file of the corpus.
pub(crate) struct Sample {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) data: Vec<u8>,
    pub(crate) key: TestKey,
}

/// A file of the corpus with what is inside.
pub(crate) struct Opened {
    pub(crate) sample: Sample,
    pub(crate) file: UnlockedFile,
    pub(crate) transformed: TransformedKey,
    pub(crate) content: Plain,
}

/// Every file of the corpus. The key derivations take most of the time of
/// these tests, so they run once and side by side.
pub(crate) static CORPUS: LazyLock<Vec<Opened>> = LazyLock::new(|| {
    std::thread::scope(|scope| {
        let threads: Vec<_> = samples()
            .into_iter()
            .map(|sample| scope.spawn(|| open(sample)))
            .collect();
        let results = threads.into_iter().map(|thread| thread.join().unwrap());
        results.collect()
    })
});

fn open(sample: Sample) -> Opened {
    let (file, transformed) = unlock(&sample.data, &sample.key)
        .unwrap_or_else(|error| panic!("{}: {error}", sample.name));
    let content = plain(&file);
    Opened {
        sample,
        file,
        transformed,
        content,
    }
}

fn find(name: &str) -> &'static Opened {
    let found = CORPUS.iter().find(|opened| opened.sample.name == name);
    found.expect("the file")
}

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files")
}

/// The lines of a table without its heading.
pub(crate) fn table(name: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(folder().join(name)).expect("a table of the corpus");
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

pub(crate) fn key_file(name: &str) -> Vec<u8> {
    std::fs::read(folder().join("keys").join(name)).expect("a key file of the corpus")
}

fn samples() -> Vec<Sample> {
    let some = |text: &String| Some(text.clone()).filter(|text| text != "-");
    let samples: Vec<Sample> = table("passwords.tsv")
        .iter()
        .map(|line| {
            let path = folder().join(&line[0]);
            Sample {
                name: line[0].clone(),
                data: std::fs::read(&path).expect("a file of the corpus"),
                path,
                key: TestKey {
                    password: some(&line[1]),
                    key_file: some(&line[2]).map(|name| key_file(&name)),
                },
            }
        })
        .collect();
    let files = std::fs::read_dir(folder()).expect("the corpus");
    let files = files.filter(|file| {
        let name = file.as_ref().expect("a file").file_name();
        name.to_string_lossy().ends_with(".kdbx")
    });
    assert_eq!(files.count(), samples.len(), "every file has its key");
    samples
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
        if sample.name == WITHOUT_EXPORT {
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

/// The names and settings of the files that the tool cannot make itself.
fn seeds() -> Vec<(String, Forge)> {
    let argon2 = |identifier, version| forge::kdf_argon2(identifier, MIB, 2, 2, version);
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

/// Part of `make-corpus.sh`: writes the first version of the files whose
/// cipher or key derivation the other program keeps but cannot choose.
#[test]
#[ignore = "only for make-corpus.sh"]
fn write_seed_files() {
    let folder = PathBuf::from(std::env::var_os("KEEMESH_SEED_FOLDER").expect("a folder"));
    let password = std::env::var("KEEMESH_SEED_PASSWORD").expect("a password");
    let mut names = String::new();
    for (name, forge) in seeds() {
        let file = if forge.major == 3 {
            forge.file_with_header_hash(CLASSIC, &password)
        } else {
            forge.file(CLASSIC, &password)
        };
        std::fs::write(folder.join(format!("{name}.kdbx")), file).expect("a new file");
        names.push_str(&format!("{name}\n"));
    }
    std::fs::write(folder.join("seeds.txt"), names).expect("a list of the files");
}
