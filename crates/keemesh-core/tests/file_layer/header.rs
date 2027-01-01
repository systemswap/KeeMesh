//! The outer header: versions, unknown, missing and malformed fields.

use keemesh_core::{
    Error,
    error::{Damage, FieldProblem},
    kdbx::{
        Compression, FormatVersion, Limits, LockedFile, VariantDictionary, VariantValue,
        is_cut_off, mark_of_save,
    },
};

use crate::{
    cli::Cli,
    forge::{self, Field, Forge, Item},
    support::{CLASSIC, PASSWORD, default_key, plain, save_plain, unlock, writable},
};

fn header_error(data: &[u8]) -> Error {
    LockedFile::read(data, &Limits::DESKTOP).expect_err("an error")
}

fn damaged(problem: FieldProblem) -> Error {
    Error::Damaged(Damage::Header(problem))
}

/// A file whose outer header has exactly these fields. Its hashes fit.
fn with_fields(forge: &Forge, fields: &[Field]) -> Vec<u8> {
    let (inner, xml) = forge.parts(CLASSIC);
    let payload = forge::gzip(&forge.payload(&inner, &xml));
    forge.file_from_header(forge.header(fields), &payload, PASSWORD)
}

fn fields(forge: &Forge) -> Vec<Field> {
    forge.outer(&forge.parts(CLASSIC).0)
}

/// Both versions that are read.
fn both() -> [Forge; 2] {
    [Forge::default(), Forge::version_3_1()]
}

#[test]
fn the_header_is_read_without_a_key() {
    let forge = Forge {
        cipher: forge::TWOFISH,
        compress: false,
        ..Forge::default()
    };
    let data = forge.file(CLASSIC, PASSWORD);
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let header = locked.header();
    assert_eq!(header.version(), FormatVersion::V4_1);
    assert_eq!(header.cipher().id(), forge::TWOFISH);
    assert_eq!(header.compression(), Compression::None);
    assert_eq!(header.kdf().salt(), b"fixed seed of a test database...");
    assert_eq!(header.public_custom_data(), None);
    assert!(!header.has_unknown_parts());
}

/// The mark is there as soon as the header is, whatever follows, and it is another one
/// with every save.
#[test]
fn every_save_has_a_mark_of_its_own() {
    for forge in both() {
        let good = forge.file(CLASSIC, PASSWORD);
        let header = forge::read_header(&good).header_len;
        let mark = mark_of_save(&good).expect("a whole header");
        assert!(good[..header].windows(32).any(|bytes| bytes == mark));
        for len in 0..good.len() {
            let expected = (len >= header).then_some(mark);
            assert_eq!(mark_of_save(&good[..len]), expected, "{len}");
        }
    }
    assert_eq!(mark_of_save(b"PK\x03\x04 and more"), None);

    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let (content, settings) = (plain(&file), writable(&file.settings));
    let save = || mark_of_save(&save_plain(&content, &settings, &key).unwrap()).unwrap();
    let (one, other) = (save(), save());
    assert!(one != other && one != mark_of_save(&data).unwrap());
}

/// As of KDBX 4 the file itself tells whether all of it is there. In an older one
/// nobody can tell that without the key.
#[test]
fn a_file_that_is_cut_off_is_told_apart() {
    for forge in both() {
        let good = forge.file(CLASSIC, PASSWORD);
        let header = forge::read_header(&good);
        let end = match header.major {
            3 => header.header_len,
            _ => good.len(),
        };
        for len in 0..=good.len() {
            assert_eq!(is_cut_off(&good[..len]), len < end, "{len} of {end}");
        }
        // More than all of it, and something else.
        assert!(!is_cut_off(&[&good[..], b"and more"].concat()));
        let mut other = good.clone();
        other[0] ^= 1;
        assert!(!is_cut_off(&other) && !is_cut_off(&other[..20]));
        // Another version, and a size that is damaged.
        for (at, byte) in [(10, 5), (16, 0xFF)] {
            let mut other = good.clone();
            other[at] = byte;
            if header.major == 4 {
                assert!(!is_cut_off(&other), "{at}");
            }
        }
    }
    assert!(!is_cut_off(b"<html>"));
}

#[test]
fn files_that_are_something_else() {
    let good = Forge::default().file(CLASSIC, PASSWORD);
    assert_eq!(header_error(b"PK\x03\x04 and more"), Error::NotKdbx);
    assert_eq!(header_error(b"x"), Error::NotKdbx);
    let mut other = good.clone();
    other[4] = 0;
    assert_eq!(header_error(&other), Error::NotKdbx);
    let mut version_1 = good.clone();
    version_1[4] = 0x65;
    assert_eq!(header_error(&version_1), Error::KeePass1File);
    // What is left of a transfer that broke off, down to nothing.
    for len in 0..12 {
        assert_eq!(
            header_error(&good[..len]),
            damaged(FieldProblem::Truncated),
            "{len}"
        );
    }
}

#[test]
fn versions_that_are_read_and_those_that_are_not() {
    let with_version = |forge: Forge, major, minor| {
        Forge {
            major,
            minor,
            ..forge
        }
        .file(CLASSIC, PASSWORD)
    };
    for (major, minor) in [(4, 0), (4, 1), (4, 2), (4, 0xFFFF), (3, 0), (3, 1), (3, 2)] {
        let forge = if major == 3 {
            Forge::version_3_1()
        } else {
            Forge::default()
        };
        let data = with_version(forge, major, minor);
        let (file, _) = unlock(&data, &default_key()).unwrap();
        assert_eq!(file.settings.version, FormatVersion { major, minor });
        let newer = (major == 4 && minor > 1) || (major == 3 && minor > 1);
        assert_eq!(file.remarks.newer_version, newer, "{major}.{minor}");
    }
    for (major, minor) in [(5, 0), (0xFFFF, 1), (2, 4), (1, 1), (0, 0)] {
        let mut data = Forge::default().file(CLASSIC, PASSWORD);
        data[8..10].copy_from_slice(&u16::to_le_bytes(minor));
        data[10..12].copy_from_slice(&u16::to_le_bytes(major));
        assert_eq!(
            header_error(&data),
            Error::UnsupportedVersion { major, minor }
        );
    }
}

/// Numbers that this program does not know: a comment, numbers of the older
/// version and numbers of the future, also twice.
fn unknown_fields() -> Vec<(usize, Field)> {
    vec![
        (0, (1, b"a comment".to_vec())),
        (2, (99, vec![1; 300])),
        (2, (99, Vec::new())),
        (3, (0xFE, vec![0, 255])),
        (5, (13, b"last".to_vec())),
    ]
}

/// Nothing gets lost: unknown fields come back with their content and at
/// their place, save after save.
#[test]
fn unknown_fields_survive_saving() {
    let forge = Forge {
        minor: 2,
        extra_outer: unknown_fields(),
        ..Forge::default()
    };
    let data = forge.file(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    assert!(file.remarks.unknown_parts && file.remarks.newer_version);
    let content = plain(&file);
    let before = forge::read(&data, PASSWORD).outer;
    assert_eq!(forge::ids(&before), [1, 2, 3, 99, 99, 4, 0xFE, 7, 11, 13]);
    for _ in 0..2 {
        let data = save_plain(&content, &file.settings, &key).unwrap();
        let after = forge::read(&data, PASSWORD);
        assert_eq!((after.major, after.minor), (4, 2));
        assert_eq!(forge::ids(&after.outer), forge::ids(&before));
        for (before, after) in before.iter().zip(&after.outer) {
            // Seed and vector are new; the dictionary may have another order.
            if ![4, 7, 11].contains(&before.0) {
                assert_eq!(before, after);
            }
        }
        file = unlock(&data, &default_key()).unwrap().0;
        assert!(file.remarks.unknown_parts);
    }
}

/// The other program opens such files as well, so they are no invention of
/// this test.
#[test]
fn the_other_program_opens_files_with_unknown_fields() {
    let Some(cli) = Cli::find() else { return };
    let forge = Forge {
        extra_outer: unknown_fields(),
        ..Forge::default()
    };
    let data = forge.file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
    assert!(cli.export_data(&data, &default_key()).is_ok());
    assert!(cli.export_data(&saved, &default_key()).is_ok());
}

/// On the way from KDBX 3.1 to KDBX 4 unknown fields stay, except those whose
/// number means something in KDBX 4.
#[test]
fn unknown_fields_survive_the_change_from_version_3_1() {
    let mut extra = unknown_fields();
    extra.push((9, (11, b"no KDF parameters".to_vec())));
    extra.push((9, (12, b"no custom data".to_vec())));
    let forge = Forge {
        extra_outer: extra,
        ..Forge::version_3_1()
    };
    let data = forge.file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    assert!(file.remarks.unknown_parts);
    let saved = save_plain(&plain(&file), &writable(&file.settings), &key).unwrap();
    let after = forge::read(&saved, PASSWORD).outer;
    assert_eq!(forge::ids(&after), [1, 2, 3, 99, 99, 4, 0xFE, 11, 13, 7]);
    let unknown = |fields: &[Field]| {
        let unknown = fields
            .iter()
            .filter(|(id, _)| [1, 99, 0xFE, 13].contains(id));
        unknown.cloned().collect::<Vec<_>>()
    };
    assert_eq!(unknown(&after), unknown(&forge::read_header(&data).outer));
    let (again, _) = unlock(&saved, &default_key()).unwrap();
    assert_eq!(plain(&again), plain(&file));
}

/// One value of every type.
fn custom_data() -> Vec<Item> {
    vec![
        (0x42, "Example.Bytes".into(), vec![0, 1, 2, 255]),
        (0x04, "Example.UInt32".into(), 7u32.to_le_bytes().into()),
        (0x05, "Example.UInt64".into(), 8u64.to_le_bytes().into()),
        (0x08, "Example.Bool".into(), vec![1]),
        (0x0C, "Example.Int32".into(), (-9i32).to_le_bytes().into()),
        (0x0D, "Example.Int64".into(), (-10i64).to_le_bytes().into()),
        (0x18, "Example.String".into(), "Zeichen ä€".into()),
    ]
}

#[test]
fn public_custom_data_survives_byte_for_byte() {
    let mut later = custom_data();
    later.insert(3, (0x77, "Example.Later".into(), vec![9; 40]));
    for (items, unknown) in [(custom_data(), false), (later, true), (Vec::new(), false)] {
        let stored = forge::write_dictionary(&items);
        let forge = Forge {
            extra_outer: vec![(1, (12, stored.clone()))],
            ..Forge::default()
        };
        let data = forge.file(CLASSIC, PASSWORD);
        let (file, key) = unlock(&data, &default_key()).unwrap();
        assert_eq!(file.remarks.unknown_parts, unknown);
        let public = file.settings.public_custom_data.as_ref().unwrap();
        assert_eq!(public.iter().count(), items.len());
        let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
        let after = forge::read(&saved, PASSWORD);
        assert_eq!(after.outer_field(12), stored);
        assert_eq!(forge::ids(&after.outer), [2, 12, 3, 4, 7, 11]);
    }
}

#[test]
fn public_custom_data_can_be_added_and_removed() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    let mut public = VariantDictionary::new();
    public.set("Example", VariantValue::String("text".into()));
    file.settings.public_custom_data = Some(public.clone());
    let saved = save_plain(&content, &file.settings, &key).unwrap();
    let locked = LockedFile::read(&saved, &Limits::DESKTOP).unwrap();
    assert_eq!(locked.header().public_custom_data(), Some(&public));
    let mut file = locked.open(&key).unwrap();
    file.settings.public_custom_data = None;
    let saved = save_plain(&content, &file.settings, &key).unwrap();
    assert_eq!(
        forge::ids(&forge::read(&saved, PASSWORD).outer),
        [2, 3, 4, 7, 11]
    );
}

/// Public custom data that no program could read again is refused when it is
/// written. Otherwise the save would succeed and the file be lost.
#[test]
fn public_custom_data_that_cannot_be_read_again_is_not_written() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    let content = plain(&file);
    let unknown = |kind, data| VariantValue::Unknown { kind, data };
    let mut end = VariantDictionary::new();
    end.set("Example", unknown(0, vec![1]));
    let mut short_number = VariantDictionary::new();
    short_number.set("Example", unknown(0x04, vec![1]));
    let many = forge::write_dictionary(&vec![(0x18, String::new(), Vec::new()); 1 << 16]);
    let many = Forge {
        extra_outer: vec![(0, (12, many))],
        ..Forge::default()
    };
    let many = many.file(CLASSIC, PASSWORD);
    let many = LockedFile::read(&many, &Limits::DESKTOP).unwrap();
    let mut many = many.header().public_custom_data().unwrap().clone();
    many.set("One more", VariantValue::Bool(true));
    for public in [end, short_number, many] {
        file.settings.public_custom_data = Some(public);
        assert_eq!(
            save_plain(&content, &file.settings, &key).err(),
            Some(damaged(FieldProblem::Dictionary(12)))
        );
    }
}

/// All fields are mandatory except the public custom data.
#[test]
fn missing_and_repeated_fields() {
    for forge in both() {
        let good = fields(&forge);
        assert!(unlock(&with_fields(&forge, &good), &default_key()).is_ok());
        for index in 0..good.len() {
            let id = good[index].0;
            let mut missing = good.clone();
            missing.remove(index);
            assert_eq!(
                header_error(&with_fields(&forge, &missing)),
                damaged(FieldProblem::Missing(id))
            );
            let mut twice = good.clone();
            twice.push(good[index].clone());
            assert_eq!(
                header_error(&with_fields(&forge, &twice)),
                damaged(FieldProblem::Duplicate(id))
            );
        }
    }
    let public = (12, forge::write_dictionary(&custom_data()));
    let mut twice = fields(&Forge::default());
    twice.extend([public.clone(), public]);
    assert_eq!(
        header_error(&with_fields(&Forge::default(), &twice)),
        damaged(FieldProblem::Duplicate(12))
    );
}

/// Every field of a fixed size, and the vector whose size depends on the
/// cipher.
#[test]
fn fields_of_the_wrong_size() {
    for forge in both() {
        for (index, (id, value)) in fields(&forge).iter().enumerate() {
            if *id == 11 {
                continue;
            }
            for len in [0, 1, value.len().saturating_sub(1), value.len() + 1] {
                // The key of the protected values has any size but zero.
                if *id == 8 && len > 0 {
                    continue;
                }
                let mut changed = fields(&forge);
                changed[index].1 = vec![1; len];
                let error = header_error(&with_fields(&forge, &changed));
                assert_eq!(error, damaged(FieldProblem::WrongSize(*id)), "{len}");
            }
        }
    }
    for (cipher, len) in [(forge::CHACHA20, 16), (forge::AES256, 12)] {
        for forge in both() {
            let forge = Forge {
                cipher,
                claimed: vec![(7, vec![1; len])],
                ..forge
            };
            assert_eq!(
                header_error(&forge.file(CLASSIC, PASSWORD)),
                damaged(FieldProblem::WrongSize(7))
            );
        }
    }
}

#[test]
fn unknown_algorithms_are_named() {
    for forge in both() {
        let claim = |id, value: &[u8]| {
            let claimed = vec![(id, value.to_vec())];
            let forge = Forge {
                claimed,
                ..forge.clone()
            };
            header_error(&forge.file(CLASSIC, PASSWORD))
        };
        assert_eq!(claim(2, &[7; 16]), Error::UnknownCipher([7; 16]));
        for id in [2, 0x0100_0000, u32::MAX] {
            let error = claim(3, &id.to_le_bytes());
            assert_eq!(error, Error::UnknownCompression(id));
        }
        if forge.major == 3 {
            for id in [0, 1, 4, u32::MAX] {
                let error = claim(10, &id.to_le_bytes());
                assert_eq!(error, Error::UnknownInnerStream(id));
            }
        }
    }
}

/// Forms of a dictionary that no known program writes. Each could be read in
/// more than one way, so each is refused and not guessed.
#[test]
fn malformed_dictionaries_are_refused() {
    let good = forge::kdf_aes(forge::KDF_AES, 10);
    let written = forge::write_dictionary(&good);
    let mut rest = written.clone();
    rest.push(0);
    let mut not_utf_8 = written.clone();
    // The name "S" stands in front of its size and the 32 bytes of the salt.
    let name = written.len() - 1 - 32 - 4 - 1;
    assert_eq!(not_utf_8[name], b'S');
    not_utf_8[name] = 0xFF;
    let mut with_bool = good.clone();
    with_bool.push((0x08, "X".into(), vec![2]));
    let mut version = written.clone();
    version[1] = 2;
    let cases = [
        ("data behind the closing byte", rest),
        ("a name that is not UTF-8", not_utf_8),
        (
            "a Bool that is neither 0 nor 1",
            forge::write_dictionary(&with_bool),
        ),
        ("another major version", version),
        ("cut off", written[..written.len() - 1].to_vec()),
    ];
    for (what, dictionary) in cases {
        let kdf = Forge {
            claimed: vec![(11, dictionary.clone())],
            ..Forge::default()
        };
        assert_eq!(
            header_error(&kdf.file(CLASSIC, PASSWORD)),
            damaged(FieldProblem::Dictionary(11)),
            "{what}"
        );
        let public = Forge {
            extra_outer: vec![(0, (12, dictionary))],
            ..Forge::default()
        };
        assert_eq!(
            header_error(&public.file(CLASSIC, PASSWORD)),
            damaged(FieldProblem::Dictionary(12)),
            "{what}"
        );
    }
}

/// Without its closing field, the header runs into what follows.
#[test]
fn a_header_without_its_end() {
    for forge in both() {
        let header = forge.header(&fields(&forge));
        let closing = if forge.major == 3 { 7 } else { 9 };
        let open = &header[..header.len() - closing];
        assert_eq!(header_error(open), damaged(FieldProblem::Truncated));
        for len in 12..header.len() {
            let error = header_error(&header[..len]);
            assert!(
                matches!(
                    error,
                    Error::Damaged(Damage::Header(
                        FieldProblem::Truncated | FieldProblem::SizeOutOfRange(_)
                    ))
                ),
                "{len}: {error}"
            );
        }
    }
}

/// The content of the closing field means nothing. Some programs may leave
/// it empty.
#[test]
fn the_closing_field_can_have_any_content() {
    let forge = Forge::default();
    let mut header = forge.header(&fields(&forge));
    header.truncate(header.len() - 8);
    header.extend([0; 4]);
    let (inner, xml) = forge.parts(CLASSIC);
    let payload = forge::gzip(&forge.payload(&inner, &xml));
    let data = forge.file_from_header(header, &payload, PASSWORD);
    assert!(unlock(&data, &default_key()).is_ok());
}

/// Accidental damage of the header is told apart from a wrong password, and
/// before the user is asked for one.
#[test]
fn a_changed_byte_in_the_header_of_version_4_is_damage() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let len = forge::read_header(&data).header_len;
    for index in 12..len + 32 {
        let mut changed = data.clone();
        changed[index] ^= 0x10;
        assert!(
            matches!(header_error(&changed), Error::Damaged(_)),
            "{index}"
        );
        // With a plain hash that fits, only the HMAC is left to notice it.
        if index < len {
            forge::fix_header_hash(&mut changed, len);
            assert!(unlock(&changed, &default_key()).is_err(), "{index}");
        }
    }
    let mut changed = data.clone();
    changed[len + 32] ^= 1;
    assert_eq!(
        unlock(&changed, &default_key()).err(),
        Some(Error::WrongKey)
    );
}

#[test]
fn too_many_fields_are_refused() {
    for forge in both() {
        let mut many = fields(&forge);
        many.extend(vec![(99, Vec::new()); 70_000]);
        let error = header_error(&with_fields(&forge, &many));
        assert_eq!(error.code(), "limit-exceeded");
    }
}

#[test]
fn a_file_that_is_too_large_is_not_even_looked_at() {
    let limits = Limits {
        file_size: 1000,
        ..Limits::DESKTOP
    };
    let error = LockedFile::read(&[0; 1001], &limits).err().unwrap();
    assert_eq!(error.code(), "limit-exceeded");
    let error = LockedFile::read(&[0; 1000], &limits).err().unwrap();
    assert_eq!(error, Error::NotKdbx);
}
