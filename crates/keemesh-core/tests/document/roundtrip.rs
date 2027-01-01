//! Every file of the corpus is opened, saved and opened again. Nothing may
//! change on the way, and other programs have to agree.

use std::sync::LazyLock;

use keemesh_core::{
    Error,
    crypto::NoControl,
    file,
    kdbx::{FormatVersion, Limits, LockedFile, UnlockedFile},
    model::{Database, Entry, EntryVersion, Field, Group},
    xml,
};

use crate::{
    compare,
    doc::{CHEAP, reveal},
    forge::{self, Forge},
    others::{Reference, entries, entries_of_the_crate},
    samples::{self, CORPUS, Opened, RICH},
    support::{self, CLASSIC, PASSWORD, default_key, plain, scratch_file},
    xml::Node,
};

/// A file of the corpus after it was opened and saved.
pub(crate) struct Saved {
    pub(crate) original: &'static Opened,
    /// What was read in the original.
    pub(crate) opened: file::Opened,
    pub(crate) data: Vec<u8>,
    /// The saved file, opened up to the document.
    pub(crate) file: UnlockedFile,
}

pub(crate) static SAVED: LazyLock<Vec<Saved>> = LazyLock::new(|| {
    let saved = CORPUS.iter().map(|original| {
        let key = &original.transformed;
        let locked = LockedFile::read(&original.sample.data, &Limits::DESKTOP).unwrap();
        let opened = file::open(&locked, key, &Limits::DESKTOP)
            .unwrap_or_else(|error| panic!("{}: {error}", original.sample.name));
        let data = file::save(&opened.database, &opened.settings, key, &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let file = locked.open(key).unwrap();
        Saved {
            original,
            opened,
            data,
            file,
        }
    });
    saved.collect()
});

/// The document of a file as text with readable protected values.
fn text(file: &UnlockedFile) -> String {
    let document = str::from_utf8(file.payload.xml.expose()).unwrap();
    reveal(document, &mut file.payload.inner_key.stream().unwrap())
}

fn all_versions(group: &mut Group, change: &mut dyn FnMut(&mut EntryVersion)) {
    for Entry {
        current, history, ..
    } in &mut group.entries
    {
        change(current);
        for version in history.iter_mut().flat_map(|history| &mut history.versions) {
            change(version);
        }
    }
    for group in &mut group.groups {
        all_versions(group, change);
    }
}

/// A database as it is read again after it was saved: this program has
/// written it, and the marks are those that follow from the settings.
pub(crate) fn as_saved(database: &Database) -> Database {
    let mut out = database.clone();
    out.meta.generator = Some("KeeMesh".into());
    let effective = |field: &mut Field| field.protected = database.is_protected(field);
    all_versions(&mut out.root, &mut |version| {
        version.fields.iter_mut().for_each(effective);
    });
    out
}

/// Brings the document of a file into a form that says the same for the same
/// content. Unlike [`compare::normalise`] it leaves out nothing without a
/// reason, and it puts the contents of attachments where they belong.
fn canonical(file: &UnlockedFile) -> Node {
    let mut tree = support::decrypted(file);
    let attachments = support::take_attachments(file, &mut tree);
    compare::times_to_kdbx_4(&mut tree);
    let meta = tree.child("Meta").cloned().unwrap_or_default();
    let protection = meta.child("MemoryProtection").cloned().unwrap_or_default();
    tree.visit_mut(&mut |node| {
        match node.name.as_str() {
            // The program that has written the file, and what belongs to a
            // file and not to its content.
            "Meta" => {
                node.children.retain(|child| child.name != "HeaderHash");
                let generator = node.children.iter_mut().find(|c| c.name == "Generator");
                generator.expect("a generator").text = "KeeMesh".into();
            }
            // The other program spells them without a capital letter.
            "EnableAutoType" | "EnableSearching" => match node.text.as_str() {
                "null" => node.text = "Null".into(),
                "false" => node.text = "False".into(),
                "true" => node.text = "True".into(),
                _ => {}
            },
            // Says that there is none.
            "Group" | "Entry" => node.children.retain(|child| {
                child.name != "CustomIconUUID" || child.text != "AAAAAAAAAAAAAAAAAAAAAA=="
            }),
            // The settings decide about the standard fields.
            "String" => {
                let setting = format!("Protect{}", node.child_text("Key"));
                let by_setting = protection.child(&setting).is_some_and(|c| c.text == "True");
                let value = node.children.iter_mut().find(|c| c.name == "Value");
                let value = value.expect("a value");
                let protected = by_setting || value.flag("Protected");
                value.attrs.retain(|(name, _)| name != "Protected");
                if protected {
                    value.attrs.push(("Protected".into(), "True".into()));
                }
            }
            "Binary" => {
                let value = node.children.iter_mut().find(|c| c.name == "Value");
                let value = value.expect("a value");
                let (name, number) = value.attrs.pop().expect("a number");
                assert_eq!((name.as_str(), value.attrs.len()), ("Ref", 0));
                let (protected, data) = &attachments[number.parse::<usize>().unwrap()];
                value.text = format!("{protected} {}", compare::sha256_hex(data));
            }
            _ => {}
        }
        // The order of different elements means nothing, that of equal ones
        // stays.
        node.children.sort_by(|a, b| a.name.cmp(&b.name));
    });
    tree
}

#[test]
fn nothing_changes_when_a_file_is_saved() {
    for saved in SAVED.iter() {
        let name = &saved.original.sample.name;
        let remarks = saved.opened.remarks;
        assert_eq!(remarks, file::Remarks::default(), "{name}");
        // By a comparison of its own that does not know the model.
        let (before, after) = (canonical(&saved.original.file), canonical(&saved.file));
        compare::assert_same(name, &before, &after);
        // By the model.
        let locked = LockedFile::read(&saved.data, &Limits::DESKTOP).unwrap();
        let again = file::open(&locked, &saved.original.transformed, &Limits::DESKTOP).unwrap();
        assert_eq!(again.remarks, file::Remarks::default(), "{name}");
        assert_eq!(again.database, as_saved(&saved.opened.database), "{name}");
        let (old, new) = (&saved.opened.settings, &again.settings);
        assert_eq!(old.cipher, new.cipher, "{name}");
        assert_eq!(old.compression, new.compression, "{name}");
        assert_eq!(old.kdf, new.kdf, "{name}");
        assert_eq!(old.public_custom_data, new.public_custom_data, "{name}");
    }
}

/// The second save of an unchanged database is the same document, apart from
/// the encryption with a new key.
#[test]
fn the_same_database_is_the_same_document() {
    for saved in SAVED.iter() {
        let name = &saved.original.sample.name;
        let key = &saved.original.transformed;
        let locked = LockedFile::read(&saved.data, &Limits::DESKTOP).unwrap();
        let again = file::open(&locked, key, &Limits::DESKTOP).unwrap();
        for (database, settings) in [
            (&saved.opened.database, &saved.opened.settings),
            (&again.database, &again.settings),
        ] {
            let data = file::save(database, settings, key, &Limits::DESKTOP).unwrap();
            let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
            let second = locked.open(key).unwrap();
            assert!(text(&second) == text(&saved.file), "{name}");
            let (left, right) = (&second.payload, &saved.file.payload);
            assert_eq!(left.attachments, right.attachments, "{name}");
            assert_ne!(left.xml, right.xml, "{name}");
            assert_eq!(
                second.settings.version, saved.file.settings.version,
                "{name}"
            );
        }
    }
}

/// The version says what is inside, whatever the file had before.
#[test]
fn the_version_follows_the_content() {
    let rich = [
        "edited.kdbx",
        "kdbx41-both.kdbx",
        "kdbx41-keyfile-only.kdbx",
    ];
    for saved in SAVED.iter() {
        let name = saved.original.sample.name.as_str();
        let version = saved.file.settings.version;
        let document = text(&saved.file);
        // The same rule, read off the text. Custom data of groups and entries
        // can have times as well, but they come behind `Root`.
        let (meta, root) = document.split_once("<Root>").unwrap();
        let data = meta.split_once("<CustomData>").map_or("", |(_, rest)| rest);
        let icons = meta
            .split_once("<CustomIcons>")
            .map_or("", |(_, rest)| rest);
        let icons = icons
            .split_once("</CustomIcons>")
            .map_or("", |(icons, _)| icons);
        let of_groups = root.split("<Group>").skip(1);
        let mut of_groups =
            of_groups.map(|group| group.split_once("<Entry>").map_or(group, |p| p.0));
        let is_new = data.contains("<LastModificationTime>")
            || icons.contains("<LastModificationTime>")
            || icons.contains("<Name>")
            || root.contains("<QualityCheck>False</QualityCheck>")
            || of_groups.any(|group| group.contains("<Tags>") && !group.contains("<Tags></Tags>"));
        let expected = if is_new {
            FormatVersion::V4_1
        } else {
            FormatVersion::V4_0
        };
        assert_eq!(version, expected, "{name}");
        if rich.contains(&name) {
            assert_eq!(version, FormatVersion::V4_1, "{name}");
        }
        if name.starts_with("kdbx31") {
            assert_eq!(version, FormatVersion::V4_0, "{name}");
        }
    }
}

/// The name of the program that has written a file is the only thing that may
/// be another one.
fn without_generator(export: &[u8]) -> Vec<u8> {
    let export = str::from_utf8(export).unwrap();
    let (before, rest) = export.split_once("<Generator>").expect("a generator");
    let (_, after) = rest.split_once("</Generator>").unwrap();
    [before, after].concat().into_bytes()
}

/// The other program and the crate find the same in a saved file as in the
/// one before.
#[test]
fn others_read_the_same() {
    std::thread::scope(|scope| {
        for saved in SAVED.iter() {
            scope.spawn(move || {
                let sample = &saved.original.sample;
                let (name, data) = (&sample.name, &saved.data);
                let expected = entries(&saved.original.content);
                assert_eq!(entries_of_the_crate(data, &sample.key), expected, "{name}");
                assert_eq!(entries(&plain(&saved.file)), expected, "{name}");
                let Some(Reference { cli, export }) = Reference::new(&sample.data, &sample.key)
                else {
                    return;
                };
                let second = cli.export_data(data, &sample.key);
                let second = second.unwrap_or_else(|error| panic!("{name}: {error}"));
                let (first, second) = (without_generator(&export), without_generator(&second));
                compare::assert_same_exports(name, &first, &second);
                let file = scratch_file("attachments.kdbx");
                std::fs::write(&file, data).expect("a test file");
                let table = samples::table("attachments.tsv");
                for line in table.iter().filter(|line| line[0] == *name) {
                    let content = cli.attachment(&file, &line[1], &line[2], &sample.key);
                    let content = content.expect("the attachment");
                    assert_eq!(compare::sha256_hex(&content), line[3], "{line:?}");
                }
            });
        }
    });
}

pub(crate) fn open(
    data: &[u8],
) -> Result<(file::Opened, keemesh_core::kdbx::TransformedKey), Error> {
    let locked = LockedFile::read(data, &Limits::DESKTOP)?;
    let confirmed = keemesh_core::kdbx::Confirmed::nothing();
    let key = locked.derive_key(&default_key().composite(), &confirmed, &NoControl)?;
    Ok((file::open(&locked, &key, &Limits::DESKTOP)?, key))
}

/// Version 3.1 proves its header only by a hash in the document. Without it,
/// a damaged header gives wrong protected values and nobody notices. Such a
/// file can be read, but not saved in its place.
#[test]
fn an_old_file_without_proof_is_not_saved() {
    let forge = Forge {
        kdf: forge::kdf_aes(forge::KDF_AES, 100),
        ..Forge::version_3_1()
    };
    let (good, key) = open(&forge.file_with_header_hash(CLASSIC, PASSWORD)).unwrap();
    assert_eq!(good.remarks, file::Remarks::default());
    assert!(good.settings.is_header_proven());
    let data = file::save(&good.database, &good.settings, &key, &Limits::DESKTOP).unwrap();
    let (converted, _) = open(&data).unwrap();
    assert_eq!(converted.settings.version, FormatVersion::V4_0);
    assert_eq!(converted.database, as_saved(&good.database));

    let (odd, key) = open(&forge.file(CLASSIC, PASSWORD)).unwrap();
    assert!(odd.remarks.file.header_hash_missing);
    assert!(!odd.settings.is_header_proven());
    assert_eq!(odd.database, good.database);
    let error = file::save(&odd.database, &odd.settings, &key, &Limits::DESKTOP).err();
    assert_eq!(error, Some(Error::HeaderNotProven));
    // The settings of a copy have the same origin.
    let settings = odd.settings.clone();
    let error = file::save(&odd.database, &settings, &key, &Limits::DESKTOP).err();
    assert_eq!(error, Some(Error::HeaderNotProven));
    // No file of 3.0 has the hash.
    let oldest = Forge { minor: 0, ..forge };
    let (oldest, key) = open(&oldest.file(CLASSIC, PASSWORD)).unwrap();
    assert!(oldest.remarks.file.header_hash_missing);
    assert_eq!(oldest.database, good.database);
    let error = file::save(&oldest.database, &oldest.settings, &key, &Limits::DESKTOP).err();
    assert_eq!(error, Some(Error::HeaderNotProven));
    // As a new database it is the decision of the user.
    let (settings, key) = &*CHEAP;
    let data = file::save(&odd.database, settings, key, &Limits::DESKTOP).unwrap();
    assert_eq!(open(&data).unwrap().0.database, as_saved(&good.database));
}

/// Every single byte of the header that decides about the protected values:
/// a file with another one is refused and never opened with wrong passwords.
#[test]
fn a_changed_header_of_an_old_file_is_refused() {
    let forge = Forge {
        kdf: forge::kdf_aes(forge::KDF_AES, 1),
        ..Forge::version_3_1()
    };
    let good = forge.file_with_header_hash(CLASSIC, PASSWORD);
    let header = forge::read_header(&good);
    let key = header.outer_field(8).to_vec();
    let place = good
        .windows(key.len())
        .position(|part| part == key)
        .unwrap();
    for position in place..place + key.len() {
        let mut bad = good.clone();
        bad[position] ^= 1;
        assert!(open(&bad).is_err(), "{position}");
    }
}

/// A file of a version that does not exist yet: it can be read with a remark,
/// what is new in it stays, and the number is not lowered.
#[test]
fn a_newer_minor_version_is_kept() {
    let new = "<NewSetting ProtectInMemory=\"True\">secret</NewSetting><Generator>";
    let document = RICH.replacen("<Generator>", new, 1);
    assert_ne!(document, RICH);
    let forge = Forge {
        minor: 2,
        kdf: forge::kdf_aes(forge::KDF_AES, 100),
        ..Forge::default()
    };
    let (opened, key) = open(&forge.file(&document, PASSWORD)).unwrap();
    assert!(opened.remarks.file.newer_version);
    assert_eq!(opened.remarks.document.unknown_content, 1);
    let data = file::save(&opened.database, &opened.settings, &key, &Limits::DESKTOP).unwrap();
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let file = locked.open(&key).unwrap();
    assert_eq!(file.settings.version, FormatVersion { major: 4, minor: 2 });
    assert!(text(&file).contains("<NewSetting Protected=\"True\">[[secret]]</NewSetting></Meta>"));

    // The next major version can mean anything.
    let forge = Forge { major: 5, ..forge };
    let error = open(&forge.file(&document, PASSWORD)).err();
    assert!(
        matches!(error, Some(Error::UnsupportedVersion { .. })),
        "{error:?}"
    );
}

fn version_of(file: &[u8]) -> FormatVersion {
    let header = forge::read_header(file);
    FormatVersion {
        major: header.major.try_into().unwrap(),
        minor: header.minor.try_into().unwrap(),
    }
}

/// What makes the new version necessary, one by one, in a file that starts
/// with version 4.1 and does not need it.
#[test]
fn version_4_1_only_where_it_is_needed() {
    let database = crate::doc::read_plain(&crate::doc::with_entry(""));
    let (settings, key) = &*CHEAP;
    let version = |database: &Database| {
        let mut settings = settings.clone();
        settings.version = FormatVersion::V4_1;
        let data = file::save(database, &settings, key, &Limits::DESKTOP).unwrap();
        version_of(&data)
    };
    assert_eq!(version(&database), FormatVersion::V4_0);
    let mut tagged = database.clone();
    tagged.root.tags = Some("tag".into());
    assert_eq!(version(&tagged), FormatVersion::V4_1);
    let mut unchecked = database.clone();
    unchecked.root.entries[0].current.quality_check = false.into();
    assert_eq!(version(&unchecked), FormatVersion::V4_1);
    assert_eq!(
        xml::version_for(&unchecked, FormatVersion::V3_1),
        FormatVersion::V4_1
    );
}
