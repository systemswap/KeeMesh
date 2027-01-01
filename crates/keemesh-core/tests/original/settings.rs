//! Random databases in every kind of file that this program can write: each
//! cipher, both compressions, every key derivation with unusual parameters,
//! every kind of key, public data of every type. The original and
//! `keepassxc-cli` read all of it (TEST-03, KDBX-02, KDBX-03).

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::{
    crypto::NoControl,
    edit::note_master_key_change,
    file,
    kdbx::{Limits, LockedFile, Settings, TransformedKey},
    model::Database,
};

use crate::{
    cli::Cli,
    compare, example,
    forge::{self, Forge, Item},
    judge::{As, Judge, compare_versions, document, exported, time},
    maker::Maker,
    random::{after_changes, from_model, without_limits},
    second,
    support::{CLASSIC, PASSWORD, TestKey, default_key, scratch_file, unlock},
    tool::{Original, each},
    xml::{self, Node},
};

/// A file to be written, and everything that was drawn for it.
struct Case {
    name: String,
    database: Database,
    settings: Settings,
    transformed: TransformedKey,
    key: TestKey,
    /// What it stands for, to count that everything occurs.
    marks: Vec<&'static str>,
}

/// A salt or another value with one of the sizes that are allowed.
fn bytes(maker: &mut Maker, sizes: &[usize]) -> Vec<u8> {
    let size = maker.one_of(sizes);
    (0..size).map(|_| maker.number().to_le_bytes()[0]).collect()
}

fn key_derivation(maker: &mut Maker, marks: &mut Vec<&'static str>) -> Vec<Item> {
    let salt = |kdf: &mut Vec<Item>, salt: Vec<u8>| {
        kdf.iter_mut().find(|(_, name, _)| name == "S").unwrap().2 = salt;
    };
    if maker.once_in(3) {
        let rounds = maker.one_of(&[1, 2, 3, 999, 6001]);
        let mut kdf = forge::kdf_aes(forge::KDF_AES, rounds);
        salt(&mut kdf, bytes(maker, &[32]));
        marks.push("AES-KDF");
        return kdf;
    }
    let (variant, mark) = maker.one_of(&[
        (forge::KDF_ARGON2D, "Argon2d"),
        (forge::KDF_ARGON2ID, "Argon2id"),
    ]);
    marks.push(mark);
    let (version, mark) = maker.one_of(&[(0x10, "Argon2 1.0"), (0x13, "Argon2 1.3")]);
    marks.push(mark);
    let lanes = maker.one_of(&[1, 2, 3, 5]);
    let more = maker.one_of(&[0, 1, 1023, 1024, 5000, 70_001]);
    if more % 1024 > 0 {
        marks.push("memory with a rest");
    }
    let iterations = maker.one_of(&[1, 2, 3, 7]);
    let memory = u64::from(lanes) * 8192 + more;
    let mut kdf = forge::kdf_argon2(variant, memory, iterations, lanes, version);
    let drawn = bytes(maker, &[8, 9, 16, 31, 32, 33, 64, 65, 200]);
    if drawn.len() > 32 {
        marks.push("long salt");
    }
    salt(&mut kdf, drawn);
    if maker.once_in(4) {
        kdf.push((0x42, "K".into(), bytes(maker, &[1, 8, 32, 33])));
        marks.push("K");
    }
    if maker.once_in(4) {
        kdf.push((0x42, "A".into(), bytes(maker, &[1, 12, 32])));
        marks.push("A");
    }
    kdf
}

fn public_data(maker: &mut Maker) -> Vec<Item> {
    let mut items: Vec<Item> = vec![
        (0x42, "Bytes".into(), bytes(maker, &[0, 1, 400])),
        (0x04, "UInt32".into(), bytes(maker, &[4])),
        (0x05, "UInt64".into(), bytes(maker, &[8])),
        (0x08, "Bool".into(), vec![maker.one_of(&[0, 1])]),
        (0x0C, "Int32".into(), bytes(maker, &[4])),
        (0x0D, "Int64".into(), bytes(maker, &[8])),
        (0x18, "String ä€😀".into(), maker.text().into_bytes()),
        (0x18, String::new(), b"no name".to_vec()),
    ];
    items.retain(|_| !maker.once_in(3));
    items
}

/// The forms of a key file, and contents that are none of them.
fn key_file(maker: &mut Maker) -> Vec<u8> {
    let raw = bytes(maker, &[32]);
    let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
    let forms = [
        raw,
        hex.into_bytes(),
        b"any other content\r\n".to_vec(),
        bytes(maker, &[31, 33, 63, 65, 5000]),
        b"<?xml version=\"1.0\" encoding=\"utf-8\"?><KeyFile><Meta><Version>1.00</Version>\
          </Meta><Key><Data>AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=</Data></Key></KeyFile>"
            .to_vec(),
    ];
    maker.one_of(&forms)
}

fn case(seed: u64) -> Case {
    let mut maker = Maker::new(seed, false);
    let mut marks = Vec::new();
    let (cipher, mark) = maker.one_of(&[
        (forge::AES256, "AES-256"),
        (forge::CHACHA20, "ChaCha20"),
        (forge::CHACHA20, "ChaCha20"),
        (forge::TWOFISH, "Twofish"),
    ]);
    marks.push(mark);
    let compress = maker.once_in(2);
    marks.push(if compress { "GZip" } else { "no compression" });
    let kdf = key_derivation(&mut maker, &mut marks);
    let mut forge = Forge {
        cipher,
        compress,
        kdf,
        ..Forge::default()
    };
    if maker.once_in(2) {
        let items = public_data(&mut maker);
        forge.extra_outer = vec![(1, (12, forge::write_dictionary(&items)))];
        marks.push("public data");
    }
    let start = forge.file(CLASSIC, PASSWORD);
    let (read, mut transformed) = unlock(&start, &default_key()).unwrap();
    let mut settings = read.settings;
    let mut key = default_key();
    if maker.once_in(2) {
        key.password = maker.one_of(&[
            None,
            Some("a".into()),
            Some(" \"quoted\" \\ and 'so' ".into()),
            Some("😀 𝄞 ß İ".repeat(30)),
        ]);
        if key.password.is_none() || maker.once_in(2) {
            key.key_file = Some(key_file(&mut maker));
        }
        // This draws a salt of the usual size.
        marks.retain(|mark| *mark != "long salt");
        transformed = settings.renew_key(&key.composite(), &NoControl).unwrap();
        marks.push(match &key {
            TestKey {
                password: None,
                key_file: Some(_),
            } => "only a key file",
            TestKey {
                key_file: Some(_), ..
            } => "password and key file",
            _ => "another password",
        });
    }
    let (content, database) = if maker.once_in(2) {
        from_model(seed)
    } else {
        if seed % 2 == 1 {
            marks.push("unknown content");
        }
        after_changes(seed)
    };
    Case {
        name: format!("{seed}: {content} {marks:?}"),
        database: without_limits(database),
        settings,
        transformed,
        key,
        marks,
    }
}

fn save(case: &Case, database: &Database) -> Vec<u8> {
    let Case {
        name,
        settings,
        transformed,
        ..
    } = case;
    let saved = file::save(database, settings, transformed, &Limits::DESKTOP);
    saved.unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// What the other program reads, and what it writes after it has added an
/// entry. It does not decrypt what it does not know, so that every protected
/// value behind that is wrong in it; such databases have tests of their own.
fn by_the_other_program(cli: &Cli, case: &Case, ours: &[u8], tree: &Node) {
    let Case {
        name, key, marks, ..
    } = case;
    let path = scratch_file("second.kdbx");
    std::fs::write(&path, ours).unwrap();
    let export = cli.export(&path, key);
    let export = export.unwrap_or_else(|error| panic!("{name}: {error}"));
    let added = cli.call(&["add", "-q"], &path, &["Added in this test"], key);
    added.unwrap_or_else(|error| panic!("{name}: {error}"));
    let changed = document(&std::fs::read(&path).unwrap(), key);
    if marks.contains(&"unknown content") {
        return;
    }
    let mut export = xml::parse(&export);
    compare::times_to_kdbx_4(&mut export);
    for theirs in [&export, &changed] {
        let mut lost = second::lost(tree, theirs);
        // The new entry touches the topmost group.
        let touched = "/KeePassFile/Root/Group/Times/Last";
        lost.retain(|what| theirs == &export || !what.starts_with(touched));
        assert!(lost.is_empty(), "{name}: {lost:#?}");
    }
}

fn check(original: &Original, cli: &Cli, case: &Case) {
    let Case {
        name,
        database,
        key,
        marks,
        ..
    } = case;
    let ours = save(case, database);
    let locked = LockedFile::read(&ours, &Limits::DESKTOP).unwrap();
    let again = file::open(&locked, &case.transformed, &Limits::DESKTOP).unwrap();
    assert_eq!(again.database, example::as_saved(database), "{name}");

    let tree = document(&ours, key);
    // It knows neither `K` nor `A`, and no salt of more than 32 bytes.
    let is_unknown = |mark: &&str| ["K", "A", "long salt"].contains(mark);
    if !marks.iter().any(is_unknown) {
        by_the_other_program(cli, case, &ours, &tree);
    }
    if marks.contains(&"Twofish") {
        return;
    }
    let export = original.export(&ours, key);
    let export = export.unwrap_or_else(|error| panic!("{name}: {error}"));
    let mut judge = Judge::default();
    judge.compare(
        name,
        &tree,
        (As::Export, &exported(&export.data)),
        export.span,
    );

    let password = "-newpw:another one";
    let back = original.change(&ours, key, "ChangeMasterKey", &[password]);
    let back = back.unwrap_or_else(|error| panic!("{name}: {error}"));
    let key = TestKey::password("another one");
    let theirs = document(&back.data, &key);
    let changed = theirs.child("Meta").unwrap().child_text("MasterKeyChanged");
    let changed = time(changed).expect("the time of the call");
    let mut database = database.clone();
    note_master_key_change(&mut database, changed);
    database.meta.master_key_changed = changed.into();
    let ours = save(case, &database);
    let tree = document(&ours, &case.key);
    judge.compare(name, &tree, (As::File, &theirs), back.span);
    compare_versions(name, &tree, &ours, &back.data);
    let (settings, back) = (&case.settings, unlock(&back.data, &key).unwrap().0.settings);
    assert_eq!(settings.cipher, back.cipher, "{name}");
    assert_eq!(settings.compression, back.compression, "{name}");
}

fn run(seeds: core::ops::Range<u64>) -> BTreeMap<&'static str, usize> {
    let (Some(original), Some(cli)) = (Original::find(), Cli::find()) else {
        return BTreeMap::new();
    };
    let seeds: Vec<u64> = seeds.collect();
    let mut count = BTreeMap::new();
    for seeds in seeds.chunks(24) {
        let marks = each(seeds, |seed| {
            let case = case(*seed);
            check(&original, &cli, &case);
            case.marks
        });
        for mark in marks.into_iter().flatten() {
            *count.entry(mark).or_default() += 1;
        }
    }
    count
}

/// Everything that a file can be.
const ALL: [&str; 19] = [
    "AES-256",
    "ChaCha20",
    "Twofish",
    "GZip",
    "no compression",
    "AES-KDF",
    "Argon2d",
    "Argon2id",
    "Argon2 1.0",
    "Argon2 1.3",
    "memory with a rest",
    "long salt",
    "K",
    "A",
    "public data",
    "only a key file",
    "password and key file",
    "another password",
    "unknown content",
];

#[test]
fn every_kind_of_file_is_read_by_the_others() {
    let count = run(7000..7048);
    if count.is_empty() {
        return;
    }
    let found: BTreeSet<&str> = count.keys().copied().collect();
    let missing: Vec<_> = ALL.iter().filter(|mark| !found.contains(*mark)).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
#[ignore = "takes minutes"]
fn many_files_of_every_kind_are_read_by_the_others() {
    println!("{:?}", run(20_000..20_600));
}
