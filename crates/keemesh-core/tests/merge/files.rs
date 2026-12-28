//! The settings of the two files (SYNC-20a), and the way of a merged database
//! into a file and back.

use keemesh_core::{
    Error,
    crypto::{Cipher, KdfParams, NoControl},
    file::{self, Opened},
    kdbx::{
        Compression, Confirmed, FormatVersion, Limits, LockedFile, TransformedKey,
        VariantDictionary, VariantValue,
    },
    merge::{FileSettings, MergedSettings, Side, merge, merge_settings},
};

use crate::{
    checks::assert_same,
    example::{as_saved, at},
    forge::{self, Forge},
    maker::Maker,
    support::{CLASSIC, PASSWORD, default_key},
    ties::settle,
};

fn open(data: &[u8]) -> (Opened, TransformedKey) {
    let locked = LockedFile::read(data, &Limits::DESKTOP).unwrap();
    let confirmed = Confirmed::nothing();
    let key = locked.derive_key(&default_key().composite(), &confirmed, &NoControl);
    let key = key.unwrap();
    (file::open(&locked, &key, &Limits::DESKTOP).unwrap(), key)
}

/// A file whose settings were changed at this time.
fn file(forge: &Forge, changed: i64) -> (Opened, TransformedKey) {
    let (mut opened, key) = open(&forge.file_with_header_hash(CLASSIC, PASSWORD));
    opened.database.meta.settings_changed = at(changed).into();
    (opened, key)
}

fn settings_of(file: &Opened) -> FileSettings<'_> {
    FileSettings {
        settings: &file.settings,
        meta: &file.database.meta,
    }
}

fn united(local: &Opened, remote: &Opened) -> MergedSettings {
    merge_settings(settings_of(local), settings_of(remote)).unwrap()
}

/// Which cipher, compression and number of rounds the settings have.
fn method(settings: &keemesh_core::kdbx::Settings) -> (Cipher, Compression, u64) {
    let KdfParams::Aes(kdf) = &settings.kdf else {
        panic!("AES-KDF expected");
    };
    (settings.cipher, settings.compression, kdf.rounds)
}

fn slow() -> Forge {
    Forge {
        cipher: forge::CHACHA20,
        compress: false,
        kdf: forge::kdf_aes(forge::KDF_AES, 20),
        ..Forge::default()
    }
}

/// Cipher, compression and key derivation come from the side whose settings
/// are newer, together with the key that was derived for them.
#[test]
fn the_newer_side_says_how_the_file_is_encrypted() {
    let (fast, fast_key) = file(&Forge::default(), 10);
    let (slow, slow_key) = file(&slow(), 20);
    let merged = united(&fast, &slow);
    assert_eq!(method(&merged.settings), method(&slow.settings));
    assert_eq!(merged.key_from, Side::Remote);
    assert!(merged.is_local_changed && !merged.is_remote_changed);
    assert!(merged.settings.is_own_key(&slow_key));
    assert!(!merged.settings.is_own_key(&fast_key));
    let data = file::save(
        &fast.database,
        &merged.settings,
        &slow_key,
        &Limits::DESKTOP,
    );
    assert_eq!(
        method(&open(&data.unwrap()).0.settings),
        method(&slow.settings)
    );

    let back = united(&slow, &fast);
    assert_eq!(method(&back.settings), method(&slow.settings));
    assert_eq!(back.key_from, Side::Local);
    assert!(!back.is_local_changed && back.is_remote_changed);
}

/// Each device keeps its own method then. Otherwise two devices would write
/// the file to and fro.
#[test]
fn files_with_settings_of_the_same_time() {
    let (fast, fast_key) = file(&Forge::default(), 10);
    let (slow, _) = file(&slow(), 10);
    let merged = united(&fast, &slow);
    assert_eq!(method(&merged.settings), method(&fast.settings));
    assert_eq!(merged.key_from, Side::Local);
    assert!(!merged.is_local_changed && !merged.is_remote_changed);
    assert!(merged.settings.is_own_key(&fast_key));
    let back = united(&slow, &fast);
    assert_eq!(method(&back.settings), method(&slow.settings));
}

/// Another salt is no other method. Whoever took it over would have to derive
/// the key again for nothing.
#[test]
fn another_salt_changes_nothing() {
    let (one, key) = file(&Forge::default(), 10);
    let (mut other, _) = file(&Forge::default(), 20);
    let new = other
        .settings
        .renew_key(&default_key().composite(), &NoControl);
    assert!(!other.settings.kdf.eq(&one.settings.kdf) && new.is_ok());
    let merged = united(&one, &other);
    assert_eq!(merged.settings.kdf, one.settings.kdf);
    assert!(merged.settings.is_own_key(&key));
    assert_eq!(merged.key_from, Side::Local);
    assert!(!merged.is_local_changed && !merged.is_remote_changed);
}

/// What another program has written into the headers is united like unknown
/// elements of the document. A program that does not know the fields leaves them
/// out, so the other file is not written because it lacks some of them.
#[test]
fn unknown_fields_of_the_headers_are_united() {
    let with = |outer: &[(u8, &str)], inner: &[(u8, &str)], changed| {
        let fields = |fields: &[(u8, &str)]| {
            let fields = fields.iter();
            fields
                .map(|(id, data)| (2, (*id, data.as_bytes().to_vec())))
                .collect()
        };
        let forge = Forge {
            extra_outer: fields(outer),
            extra_inner: fields(inner),
            ..Forge::default()
        };
        file(&forge, changed)
    };
    let (local, key) = with(&[(99, "a"), (98, "old")], &[(77, "x")], 10);
    let (remote, _) = with(&[(98, "new"), (97, "b")], &[(77, "x"), (77, "y")], 20);
    let merged = united(&local, &remote);
    assert!(merged.is_local_changed && !merged.is_remote_changed);
    let data = file::save(&local.database, &merged.settings, &key, &Limits::DESKTOP).unwrap();
    let container = forge::read(&data, PASSWORD);
    let unknown = |fields: &[forge::Field]| {
        let fields = fields.iter().filter(|(id, _)| (77..=99).contains(id));
        let mut fields: Vec<_> = fields
            .map(|(id, data)| (*id, String::from_utf8(data.clone()).unwrap()))
            .collect();
        fields.sort_unstable();
        fields
    };
    let text = |fields: &[(u8, &str)]| -> Vec<_> {
        let fields = fields.iter();
        fields.map(|(id, data)| (*id, (*data).to_owned())).collect()
    };
    assert_eq!(
        unknown(&container.outer),
        text(&[(97, "b"), (98, "new"), (99, "a")])
    );
    assert_eq!(unknown(&container.inner), text(&[(77, "x"), (77, "y")]));
    // Nothing more to be done the next time.
    let mut settled = local;
    settled.settings = merged.settings;
    let again = united(&settled, &remote);
    assert!(!again.is_local_changed && !again.is_remote_changed);
    // The older value of a field is a reason to write.
    assert!(united(&remote, &settled).is_local_changed);
    let (older, _) = with(&[(98, "old"), (97, "b")], &[], 5);
    assert!(united(&settled, &older).is_remote_changed);
}

#[test]
fn data_that_can_be_read_without_a_key_is_united() {
    let with = |items: &[(&str, u32)], changed| {
        let (mut opened, _) = file(&Forge::default(), changed);
        let mut data = VariantDictionary::new();
        for (name, value) in items {
            data.set(name, VariantValue::UInt32(*value));
        }
        opened.settings.public_custom_data = (!items.is_empty()).then_some(data);
        opened
    };
    let items = |settings: &MergedSettings| -> Vec<(String, VariantValue)> {
        let data = settings.settings.public_custom_data.iter();
        let mut items: Vec<_> = data
            .flat_map(VariantDictionary::iter)
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        items.sort_unstable();
        items
    };
    let expected = |items: &[(&str, u32)]| -> Vec<_> {
        let items = items.iter();
        items
            .map(|(name, value)| ((*name).to_owned(), VariantValue::UInt32(*value)))
            .collect()
    };
    let local = with(&[("a", 1), ("b", 1)], 10);
    let remote = with(&[("c", 3), ("b", 2)], 20);
    let merged = united(&local, &remote);
    assert_eq!(items(&merged), expected(&[("a", 1), ("b", 2), ("c", 3)]));
    assert!(merged.is_local_changed && merged.is_remote_changed);
    // Both are equally new: the value of the other file counts.
    let remote = with(&[("a", 1), ("b", 2)], 10);
    for (one, other) in [(&local, &remote), (&remote, &local)] {
        let merged = united(one, other);
        assert!(merged.settings.public_custom_data == other.settings.public_custom_data);
        assert!(merged.is_local_changed && !merged.is_remote_changed);
    }
    // In another order it is the same.
    let turned = with(&[("b", 1), ("a", 1)], 20);
    let merged = united(&local, &turned);
    assert!(!merged.is_local_changed && !merged.is_remote_changed);
    let none = with(&[], 20);
    assert!(!united(&local, &none).is_local_changed);
    assert!(united(&local, &none).is_remote_changed);
}

/// An old file and a new one: the merged one is as new as the newer one, but
/// that alone is no reason to write.
#[test]
fn files_of_different_versions() {
    let (old, old_key) = file(&Forge::version_3_1(), 10);
    let (new, _) = file(&Forge::default(), 10);
    for (local, remote) in [(&old, &new), (&new, &old)] {
        let merged = united(local, remote);
        assert_eq!(
            merged.settings.version,
            FormatVersion { major: 4, minor: 1 }
        );
        assert!(!merged.is_local_changed && !merged.is_remote_changed);
    }
    let merged = united(&old, &new).settings;
    let data = file::save(&old.database, &merged, &old_key, &Limits::DESKTOP).unwrap();
    assert_eq!(open(&data).0.database.root, as_saved(&old.database).root);
}

/// Without the proof nobody knows whether the protected values were decrypted
/// with the right algorithm. A merge would give wrong passwords to all devices.
#[test]
fn a_file_without_proof_for_its_header_is_not_merged() {
    let (good, _) = file(&Forge::version_3_1(), 10);
    let (odd, _) = open(&Forge::version_3_1().file(CLASSIC, PASSWORD));
    for (local, remote) in [(&good, &odd), (&odd, &good)] {
        let result = merge_settings(settings_of(local), settings_of(remote));
        assert_eq!(result.err(), Some(Error::HeaderNotProven));
    }
}

/// A merged database comes back from its file as it was, and the next merge
/// finds nothing to do.
#[test]
fn a_merged_database_in_a_file() {
    let (settings, key) = &*crate::doc::CHEAP;
    for seed in 0..60 {
        let mut maker = Maker::new(seed, seed % 2 == 1).readable();
        let old = maker.database(0);
        let mut sides = [old.clone(), old];
        for (number, side) in sides.iter_mut().enumerate() {
            for step in 0..8 {
                let time = i64::try_from(maker.below(300) + number * 100).unwrap();
                let _ = maker.step(side, at(time + step));
            }
        }
        let [local, remote] = &sides;
        let merged = merge(local, remote).unwrap().database;
        let data = file::save(&merged, settings, key, &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let again = file::open(&locked, key, &Limits::DESKTOP).unwrap().database;
        assert_same(&again, &as_saved(&merged), "after saving");
        let settled = settle(local, remote, &merged);
        let local = (!settled.has_moves).then_some(&settled.database);
        for side in local.into_iter().chain([remote]) {
            let next = merge(&again, side).unwrap();
            // Only the name of the program that has written the file is new.
            let mut expected = again.clone();
            expected.meta.generator = next.database.meta.generator.clone();
            assert_same(&next.database, &expected, "after reading");
            assert!(next.local.objects.is_empty(), "{seed}");
        }
    }
}
