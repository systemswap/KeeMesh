//! What is written, and whether others can read it.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Error,
    crypto::{
        AesKdf, Argon2, Argon2Variant, Argon2Version, Cipher, Control, KdfParams, NewInnerKey,
        NoControl, Progress,
    },
    kdbx::{
        Attachment, Compression, Content, CostKind, FormatVersion, LimitKind, Limits, LockedFile,
        Settings, Threshold, TransformedKey, UnlockedFile, save,
    },
    secret::SecretBytes,
};

use crate::{
    cli::Cli,
    compare::{self, Binary},
    corpus::{self, CORPUS, RICH},
    forge::{self, Forge},
    support::{
        CLASSIC, PASSWORD, Plain, TestKey, default_key, plain, save_plain, scratch_file, unlock,
        writable,
    },
    xml::{self, Node},
};

/// Fields and attachments of an entry.
type Entry = (BTreeMap<String, String>, BTreeMap<String, Vec<u8>>);

/// All entries outside of a history by their UUID.
fn entries(content: &Plain) -> BTreeMap<Vec<u8>, Entry> {
    fn walk(node: &Node, attachments: &[Binary], out: &mut BTreeMap<Vec<u8>, Entry>) {
        for child in &node.children {
            if child.name == "Group" || child.name == "Root" {
                walk(child, attachments, out);
            }
            if child.name != "Entry" {
                continue;
            }
            let mut entry = Entry::default();
            for part in &child.children {
                let (key, value) = (part.child_text("Key"), part.child("Value"));
                if part.name == "String" {
                    entry.0.insert(key.into(), value.unwrap().text.clone());
                } else if part.name == "Binary" {
                    let index = value.and_then(|value| value.attr("Ref")).unwrap();
                    let index: usize = index.parse().unwrap();
                    entry.1.insert(key.into(), attachments[index].1.clone());
                }
            }
            let id = STANDARD.decode(child.child_text("UUID")).unwrap();
            assert!(out.insert(id, entry).is_none(), "every UUID is there once");
        }
    }
    let mut out = BTreeMap::new();
    walk(&content.document, &content.attachments, &mut out);
    out
}

/// What the crate `keepass` finds in a file.
fn entries_of_the_crate(data: &[u8], key: &TestKey) -> BTreeMap<Vec<u8>, Entry> {
    fn walk(group: &keepass::db::GroupRef<'_>, out: &mut BTreeMap<Vec<u8>, Entry>) {
        for entry in group.entries() {
            let fields = entry.fields.iter();
            let fields = fields.map(|(key, value)| (key.clone(), value.get().clone()));
            let attachments = entry.attachments_named();
            let attachments =
                attachments.map(|(name, file)| (name.to_owned(), file.data.get().clone()));
            let found = (fields.collect(), attachments.collect());
            out.insert(entry.id().uuid().as_bytes().to_vec(), found);
        }
        for group in group.groups() {
            walk(&group, out);
        }
    }
    let mut database_key = keepass::DatabaseKey::new();
    if let Some(password) = &key.password {
        database_key = database_key.with_password(password);
    }
    if let Some(mut content) = key.key_file.as_deref() {
        database_key = database_key.with_keyfile(&mut content).expect("a key file");
    }
    let database = keepass::Database::parse(data, database_key).expect("the crate opens it");
    let mut out = BTreeMap::new();
    walk(&database.root(), &mut out);
    out
}

/// The other program and what it reads in the file that was there before.
/// Its export has an order of its own, so only two exports can be compared.
struct Reference {
    cli: Cli,
    export: Vec<u8>,
}

impl Reference {
    fn new(original: &[u8], key: &TestKey) -> Option<Self> {
        let cli = Cli::find()?;
        let export = cli.export_data(original, key).expect("an export");
        Some(Reference { cli, export })
    }
}

/// Opens a saved file with everything at hand and compares the content.
fn assert_everybody_reads(
    what: &str,
    data: &[u8],
    expected: &Plain,
    key: &TestKey,
    transformed: &TransformedKey,
    reference: Option<&Reference>,
) -> UnlockedFile {
    let locked = LockedFile::read(data, &Limits::DESKTOP).expect("a good header");
    let file = locked.open(transformed).expect("a good file");
    assert_eq!(plain(&file), *expected, "{what}");
    assert_eq!(entries_of_the_crate(data, key), entries(expected), "{what}");
    if let Some(Reference { cli, export }) = reference {
        let saved = cli.export_data(data, key).expect("the tool opens it");
        compare::assert_same_exports(what, export, &saved);
    }
    file
}

/// Files with everything that is in the corpus, saved again with the settings
/// they had: this program, the other program and the crate read the same.
#[test]
fn every_file_of_the_corpus_is_saved_and_read_by_everybody() {
    std::thread::scope(|scope| {
        for opened in CORPUS.iter() {
            scope.spawn(move || {
                let name = &opened.sample.name;
                let settings = writable(&opened.file.settings);
                let key = &opened.transformed;
                let data = save_plain(&opened.content, &settings, key).expect("saving");
                let sample = &opened.sample;
                let reference = Reference::new(&sample.data, &sample.key);
                let reference = reference.as_ref();
                let content = &opened.content;
                let saved =
                    assert_everybody_reads(name, &data, content, &sample.key, key, reference);
                let saved = saved.settings;
                assert_eq!(saved.version, settings.version, "{name}");
                assert_eq!(saved.cipher, settings.cipher, "{name}");
                assert_eq!(saved.compression, settings.compression, "{name}");
                assert_eq!(saved.kdf, settings.kdf, "{name}");
                if let Some(Reference { cli, .. }) = reference {
                    assert_attachments(cli, name, &data, &sample.key);
                }
            });
        }
    });
}

/// The tool finds the attachments of a file of the corpus in the saved one.
fn assert_attachments(cli: &Cli, name: &str, data: &[u8], key: &TestKey) {
    let file = scratch_file("attachments.kdbx");
    std::fs::write(&file, data).expect("a test file");
    let table = corpus::table("attachments.tsv");
    for line in table.iter().filter(|line| line[0] == name) {
        let content = cli.attachment(&file, &line[1], &line[2], key);
        let content = content.expect("the attachment");
        assert_eq!(compare::sha256_hex(&content), line[3], "{line:?}");
    }
}

fn small_argon2(variant: Argon2Variant) -> KdfParams {
    KdfParams::Argon2(Argon2 {
        variant,
        version: Argon2Version::V13,
        salt: Vec::new(),
        memory: 1 << 20,
        iterations: 1,
        parallelism: 2,
        secret_key: None,
        associated_data: None,
    })
}

/// Cipher, compression and key derivation can be changed before saving.
#[test]
fn every_combination_of_settings_can_be_written() {
    let data = Forge::default().file(RICH, PASSWORD);
    let reference = Reference::new(&data, &default_key());
    let (file, _) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    let kdfs = [
        KdfParams::Aes(AesKdf {
            salt: [0; 32],
            rounds: 100,
        }),
        small_argon2(Argon2Variant::D),
        small_argon2(Argon2Variant::Id),
    ];
    for cipher in Cipher::ALL {
        for compression in [Compression::None, Compression::GZip] {
            for kdf in &kdfs {
                let mut settings = file.settings.clone();
                settings.cipher = cipher;
                settings.compression = compression;
                settings.kdf = kdf.clone();
                let key = settings.renew_key(&default_key().composite(), &NoControl);
                let key = key.expect("a new key");
                let data = save_plain(&content, &settings, &key).expect("saving");
                let what = format!("{settings:?}");
                let reference = reference.as_ref();
                assert_everybody_reads(&what, &data, &content, &default_key(), &key, reference);
                let again = unlock(&data, &default_key()).expect("the same password");
                assert_eq!(again.0.settings.kdf, settings.kdf);
                assert_eq!(again.0.settings.cipher, cipher);
                assert_eq!(again.0.settings.compression, compression);
                let second = forge::read(&data, PASSWORD);
                assert_eq!(second.outer_field(3), compression.id().to_le_bytes());
            }
        }
    }
}

/// The version comes from the settings. Only the major version 4 is written.
#[test]
fn the_version_of_the_settings_is_written() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let reference = Reference::new(&data, &default_key());
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    for version in [
        FormatVersion::V4_0,
        FormatVersion::V4_1,
        FormatVersion { major: 4, minor: 2 },
        FormatVersion {
            major: 4,
            minor: u16::MAX,
        },
    ] {
        file.settings.version = version;
        let data = save_plain(&content, &file.settings, &key).unwrap();
        let second = forge::read_header(&data);
        assert_eq!(second.major, usize::from(version.major));
        assert_eq!(second.minor, usize::from(version.minor));
        // The others are not asked about versions that do not exist yet.
        let known = !version.is_newer();
        if known {
            let what = format!("{version:?}");
            let reference = reference.as_ref();
            assert_everybody_reads(&what, &data, &content, &default_key(), &key, reference);
        }
        let (again, _) = unlock(&data, &default_key()).unwrap();
        assert_eq!(again.settings.version, version);
        assert_eq!(again.remarks.newer_version, !known);
    }
    for (major, minor) in [(3, 1), (3, 0), (5, 0), (0, 0)] {
        file.settings.version = FormatVersion { major, minor };
        assert_eq!(
            save_plain(&content, &file.settings, &key).err(),
            Some(Error::VersionNotWritable { major, minor })
        );
    }
}

/// A file of version 3.1 cannot be saved by accident: the caller has to name
/// the new version first.
#[test]
fn version_3_1_needs_a_new_version_first() {
    let data = Forge::version_3_1().file_with_header_hash(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    assert_eq!(file.settings.version, FormatVersion::V3_1);
    let content = plain(&file);
    assert_eq!(
        save_plain(&content, &file.settings, &key).err(),
        Some(Error::VersionNotWritable { major: 3, minor: 1 })
    );
    let mut settings = file.settings.clone();
    settings.version = FormatVersion::V4_0;
    let data = save_plain(&content, &settings, &key).unwrap();
    let (again, _) = unlock(&data, &default_key()).unwrap();
    assert_eq!(again.settings.version, FormatVersion::V4_0);
    assert_eq!(plain(&again), content);
}

/// Whatever the file used before, protected values are written with ChaCha20
/// and a key of 64 bytes, and they keep their content.
#[test]
fn protected_values_are_always_written_with_chacha20() {
    let version_4 = Forge {
        stream: forge::SALSA20,
        ..Forge::default()
    };
    for (file, id) in [
        (version_4.file(CLASSIC, PASSWORD), forge::SALSA20),
        (
            Forge::version_3_1().file_with_header_hash(CLASSIC, PASSWORD),
            forge::SALSA20,
        ),
        (
            Forge::default().file(CLASSIC, PASSWORD),
            forge::STREAM_CHACHA20,
        ),
    ] {
        let (file, key) = unlock(&file, &default_key()).unwrap();
        assert_eq!(file.payload.inner_key.algorithm().id(), id);
        let data = save_plain(&plain(&file), &writable(&file.settings), &key).unwrap();
        let second = forge::read(&data, PASSWORD);
        assert_eq!(second.inner_field(1), 3i32.to_le_bytes());
        assert_eq!(second.inner_field(2).len(), 64);
        assert_eq!(
            second.protected_values(),
            ["Classic-Pässword-2", "1234", "Classic-Password-1"]
        );
    }
}

/// An ordinary save keeps the salt and uses the key at hand. Everything that
/// has to be new on every save is new all the same.
#[test]
fn an_ordinary_save_keeps_the_salt_and_renews_everything_else() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    let mut files = vec![forge::read(&data, PASSWORD)];
    for _ in 0..3 {
        let data = save_plain(&content, &file.settings, &key).unwrap();
        // The key at hand opens the new file without a derivation.
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        assert_eq!(plain(&locked.open(&key).unwrap()), content);
        files.push(forge::read(&data, PASSWORD));
    }
    for (index, file) in files.iter().enumerate() {
        assert_eq!(file.outer_field(11).len(), files[0].outer_field(11).len());
        assert_eq!(salt(file), salt(&files[0]), "the salt stays");
        for other in &files[..index] {
            assert_ne!(file.outer_field(4), other.outer_field(4), "master seed");
            assert_ne!(file.outer_field(7), other.outer_field(7), "vector");
            assert_ne!(file.inner_field(2), other.inner_field(2), "inner key");
        }
    }
}

fn salt(file: &forge::Container) -> Vec<u8> {
    let items = forge::read_dictionary(file.outer_field(11));
    let salt = items.into_iter().find(|(_, name, _)| name == "S");
    salt.expect("a salt").2
}

/// When the master key or the cost changes, the salt is new and the key is
/// derived again. The old key opens and saves nothing any more.
#[test]
fn a_new_master_key_or_cost_comes_with_a_new_salt() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (file, old) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    let mut settings = file.settings.clone();
    settings.kdf = small_argon2(Argon2Variant::Id);
    let other_key = TestKey::password("another invented passphrase");
    let new = settings
        .renew_key(&other_key.composite(), &NoControl)
        .unwrap();
    assert!(new.fits(&settings.kdf));
    assert_eq!(settings.kdf.salt().len(), 32);
    assert_ne!(settings.kdf.salt(), file.settings.kdf.salt());
    assert_eq!(
        save_plain(&content, &settings, &old).err(),
        Some(Error::KeyDoesNotFit)
    );
    let data = save_plain(&content, &settings, &new).unwrap();
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    assert_eq!(locked.open(&old).err(), Some(Error::KeyDoesNotFit));
    assert_eq!(plain(&locked.open(&new).unwrap()), content);
    assert_eq!(plain(&unlock(&data, &other_key).unwrap().0), content);
    assert_eq!(unlock(&data, &default_key()).err(), Some(Error::WrongKey));

    // The same password again: still a new salt every time.
    let before = settings.kdf.clone();
    let again = settings
        .renew_key(&other_key.composite(), &NoControl)
        .unwrap();
    assert!(!new.fits(&settings.kdf) && again.fits(&settings.kdf));
    assert_ne!(settings.kdf, before);
}

/// The settings still belong to the key at hand if the user cancels.
#[test]
fn a_cancelled_derivation_changes_no_settings() {
    struct Cancelled;
    impl Control for Cancelled {
        fn is_cancelled(&self) -> bool {
            true
        }
        fn progress(&self, _: Progress) {}
    }
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    let result = file
        .settings
        .renew_key(&default_key().composite(), &Cancelled);
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert!(key.fits(&file.settings.kdf));
    assert!(save_plain(&plain(&file), &file.settings, &key).is_ok());
}

/// Bytes that no compression makes smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x0123_4567_89AB_CDEF_u64;
    let next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    core::iter::repeat_with(next).take(len).collect()
}

#[test]
fn large_content_is_written_in_blocks_of_one_mebibyte() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let reference = Reference::new(&data, &default_key());
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let mut content = plain(&file);
    content.attachments[0].1 = noise(5 << 19);
    let data = save_plain(&content, &file.settings, &key).unwrap();
    let blocks = forge::read(&data, PASSWORD).blocks;
    assert_eq!(blocks[..2], [1 << 20; 2]);
    assert!(blocks.len() == 3 && blocks[2] > 1 << 19 && blocks[2] < 1 << 20);
    assert_everybody_reads(
        "large",
        &data,
        &content,
        &default_key(),
        &key,
        reference.as_ref(),
    );
}

#[test]
fn a_new_database_is_read_by_everybody() {
    let mut settings = Settings::for_new_database().unwrap();
    assert_eq!(settings.version, FormatVersion::V4_0);
    assert_eq!(settings.cipher, Cipher::Aes256);
    assert_eq!(settings.compression, Compression::GZip);
    let KdfParams::Argon2(params) = settings.kdf.clone() else {
        panic!("{settings:?}");
    };
    assert_eq!(params.variant, Argon2Variant::Id);
    assert_eq!(params.version, Argon2Version::V13);
    assert_eq!(
        (params.memory, params.iterations, params.parallelism),
        (64 << 20, 2, 2)
    );
    assert_eq!(params.salt.len(), 32);
    assert_eq!(
        Limits::MOBILE.check_kdf(&settings.kdf, &Default::default()),
        Ok(())
    );
    let mut document = xml::parse(CLASSIC.as_bytes());
    let attachments = compare::take_binaries(&mut document);
    let content = Plain {
        document: compare::normalise(document),
        attachments,
    };
    let key = settings
        .renew_key(&default_key().composite(), &NoControl)
        .unwrap();
    let data = save_plain(&content, &settings, &key).unwrap();
    let original = Forge::default().file(CLASSIC, PASSWORD);
    let reference = Reference::new(&original, &default_key());
    let file = assert_everybody_reads(
        "new",
        &data,
        &content,
        &default_key(),
        &key,
        reference.as_ref(),
    );
    assert!(!file.remarks.unknown_parts);
    assert_eq!(
        forge::ids(&forge::read(&data, PASSWORD).outer),
        [2, 3, 4, 7, 11]
    );
}

/// A file that this program could not open again is not written.
#[test]
fn nothing_is_written_beyond_the_limits() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let attachments = [Attachment::new(SecretBytes::from(noise(1000)), true)];
    let try_save = |limits: &Limits| {
        let content = Content {
            xml: b"<KeePassFile/>",
            attachments: &attachments,
            inner_key: NewInnerKey::generate().unwrap(),
        };
        save(content, &file.settings, &key, limits)
    };
    let limits = Limits::DESKTOP;
    let written = try_save(&limits).unwrap().len() as u64;
    let exact = Limits {
        file_size: written,
        ..limits
    };
    assert!(try_save(&exact).is_ok());
    let limit_of = |limits: Limits| match try_save(&limits) {
        Err(Error::LimitExceeded { limit, .. }) => limit,
        other => panic!("{other:?}"),
    };
    let file_size = written - 1;
    assert_eq!(
        limit_of(Limits {
            file_size,
            ..limits
        }),
        LimitKind::FileSize
    );
    assert_eq!(
        limit_of(Limits {
            payload: 1000,
            ..limits
        }),
        LimitKind::Payload
    );
    let rounds = |confirm_from, maximum| Limits {
        aes_kdf_rounds: Threshold {
            confirm_from,
            maximum,
        },
        ..limits
    };
    // The user has chosen the cost. Only the hard limit counts.
    assert!(try_save(&rounds(1, 10)).is_ok());
    assert_eq!(
        limit_of(rounds(1, 9)),
        LimitKind::Kdf(CostKind::AesKdfRounds)
    );
}
