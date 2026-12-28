//! What lies behind the header: blocks, inner header, document, and the hash
//! of the header in KDBX 3.1.

use keemesh_core::{
    Error,
    crypto::{NewInnerKey, NoControl},
    error::{Damage, FieldProblem},
    kdbx::{Confirmed, Content, FormatVersion, Limits, LockedFile, UnlockedFile, save},
};

use crate::{
    forge::{self, Field, Forge},
    support::{CLASSIC, PASSWORD, default_key, plain, save_plain, unlock},
};

fn open(data: &[u8]) -> Result<UnlockedFile, Error> {
    unlock(data, &default_key()).map(|(file, _)| file)
}

fn inner_error(inner: &[Field]) -> Option<Error> {
    let forge = Forge::default();
    let (_, xml) = forge.parts(CLASSIC);
    open(&forge.file_from_parts(inner, &xml, PASSWORD)).err()
}

fn damaged(problem: FieldProblem) -> Option<Error> {
    Some(Error::Damaged(Damage::InnerHeader(problem)))
}

/// Unknown fields of the inner header keep their content and their place, and
/// attachments keep all bits of their flags.
#[test]
fn unknown_inner_fields_and_flags_survive_saving() {
    let forge = Forge {
        extra_inner: vec![
            (0, (77, b"first".to_vec())),
            (3, (77, Vec::new())),
            (3, (3, vec![0x82, b'f', b'l', b'a', b'g'])),
            (4, (200, vec![0, 255])),
        ],
        ..Forge::default()
    };
    let data = forge.file(CLASSIC, PASSWORD);
    let before = forge::read(&data, PASSWORD).inner;
    assert_eq!(forge::ids(&before), [77, 1, 2, 3, 77, 3, 3, 200]);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    assert!(file.remarks.unknown_parts);
    let attachments = &file.payload.attachments;
    assert_eq!(attachments.len(), 3);
    assert!(!attachments[1].is_protected());

    // Saved with the attachments as they were read, flags included.
    let save = |attachments| {
        let content = Content {
            xml: b"<KeePassFile/>",
            attachments,
            inner_key: NewInnerKey::generate().unwrap(),
        };
        let data = save(content, &file.settings, &key, &Limits::DESKTOP).unwrap();
        forge::read(&data, PASSWORD).inner
    };
    let after = save(&attachments[..]);
    assert_eq!(forge::ids(&after), forge::ids(&before));
    for (before, after) in before.iter().zip(&after) {
        if ![1, 2].contains(&before.0) {
            assert_eq!(before, after);
        }
    }
    // Fewer and more attachments than before.
    assert_eq!(forge::ids(&save(&attachments[..1])), [77, 1, 2, 3, 77, 200]);
    let more = [&attachments[..], &attachments[..2]].concat();
    assert_eq!(forge::ids(&save(&more)), [77, 1, 2, 3, 77, 3, 3, 3, 3, 200]);
    assert_eq!(forge::ids(&save(&[])), [77, 1, 2, 77, 200]);
}

#[test]
fn malformed_inner_headers() {
    use FieldProblem::{Duplicate, Missing, WrongSize};
    let algorithm = |id: u32| (1, id.to_le_bytes().to_vec());
    let key = (2, vec![7; 64]);
    let good = [algorithm(3), key.clone()];
    assert_eq!(inner_error(&good), None);
    assert_eq!(inner_error(&[key.clone(), algorithm(3)]), None);
    assert_eq!(inner_error(std::slice::from_ref(&key)), damaged(Missing(1)));
    assert_eq!(inner_error(&[algorithm(3)]), damaged(Missing(2)));
    assert_eq!(inner_error(&[]), damaged(Missing(1)));
    for field in &good {
        let twice = [&good[..], std::slice::from_ref(field)].concat();
        assert_eq!(inner_error(&twice), damaged(Duplicate(field.0)));
    }
    for len in [0, 3, 5, 8] {
        let short = [(1, vec![3; len]), key.clone()];
        assert_eq!(inner_error(&short), damaged(WrongSize(1)));
    }
    assert_eq!(
        inner_error(&[algorithm(3), (2, Vec::new())]),
        damaged(WrongSize(2))
    );
    // An attachment has at least its flags.
    let empty = [&good[..], &[(3, Vec::new())]].concat();
    assert_eq!(inner_error(&empty), damaged(WrongSize(3)));
    let only_flags = [&good[..], &[(3, vec![1])]].concat();
    assert_eq!(inner_error(&only_flags), None);
    for id in [0, 1, 4, u32::MAX] {
        assert_eq!(
            inner_error(&[algorithm(id), key.clone()]),
            Some(Error::UnknownInnerStream(id))
        );
    }
    // The key can have any size but zero.
    assert_eq!(inner_error(&[algorithm(3), (2, vec![1])]), None);
}

#[test]
fn an_inner_header_that_ends_too_early() {
    for compress in [false, true] {
        let forge = Forge {
            compress,
            ..Forge::default()
        };
        let (inner, _) = forge.parts(CLASSIC);
        let payload = forge.payload(&inner, b"");
        for len in 0..payload.len() {
            let mut part = payload[..len].to_vec();
            if compress {
                part = forge::gzip(&part);
            }
            let error = open(&forge.file_from_payload(&inner, &part, PASSWORD)).err();
            let is_expected = matches!(
                error,
                Some(Error::Damaged(Damage::InnerHeader(
                    FieldProblem::Truncated | FieldProblem::SizeOutOfRange(_)
                )))
            );
            assert!(is_expected, "{len}: {error:?}");
        }
        // Sizes that are negative or larger than what is there.
        for size in [-1, i32::MIN, i32::MAX, 1 << 20] {
            let mut part = payload.clone();
            part[1..5].copy_from_slice(&size.to_le_bytes());
            if compress {
                part = forge::gzip(&part);
            }
            let error = open(&forge.file_from_payload(&inner, &part, PASSWORD)).err();
            assert!(
                matches!(
                    error,
                    Some(
                        Error::Damaged(Damage::InnerHeader(FieldProblem::SizeOutOfRange(1)))
                            | Error::LimitExceeded { .. }
                    )
                ),
                "{size}: {error:?}"
            );
        }
    }
}

#[test]
fn too_many_inner_fields_are_refused() {
    let mut inner = Forge::default().parts(CLASSIC).0;
    inner.extend(vec![(3, vec![0]); 1 << 20]);
    let error = inner_error(&inner).unwrap();
    assert_eq!(error.code(), "limit-exceeded");
}

/// Data behind the end belongs to nothing. The file opens, and the caller
/// learns about it.
#[test]
fn trailing_data_is_reported() {
    for forge in [Forge::default(), Forge::version_3_1()] {
        let (inner, xml) = forge.parts(CLASSIC);
        let good = open(&forge.file_from_parts(&inner, &xml, PASSWORD)).unwrap();
        assert!(!good.remarks.trailing_data);
        let mut payload = forge::gzip(&forge.payload(&inner, &xml));
        payload.extend(b"more");
        let file = open(&forge.file_from_payload(&inner, &payload, PASSWORD)).unwrap();
        assert!(file.remarks.trailing_data);
        assert_eq!(plain(&file), plain(&good));
    }
    let mut data = Forge::default().file(CLASSIC, PASSWORD);
    data.push(0);
    assert!(open(&data).unwrap().remarks.trailing_data);

    // In the closing field of the inner header, which is empty otherwise.
    let forge = Forge::default();
    let (mut inner, xml) = forge.parts(CLASSIC);
    inner.push((0, b"more".to_vec()));
    let start = forge.payload(&inner, &[]);
    let (start, _) = start.split_at(start.len() - 5);
    let payload = forge::gzip(&[start, xml.as_slice()].concat());
    let file = open(&forge.file_from_payload(&inner, &payload, PASSWORD)).unwrap();
    assert!(file.remarks.trailing_data);
}

/// In KDBX 3.1 nothing but the hash inside the document protects the header.
/// Without this check, a changed number of the inner stream would turn every
/// password into something else, and the next save would keep it that way.
#[test]
fn a_changed_header_of_version_3_1_never_opens() {
    let data = Forge::version_3_1().file_with_header_hash(CLASSIC, PASSWORD);
    let file = open(&data).unwrap();
    assert!(!file.remarks.header_hash_missing);
    let header = forge::read_header(&data);
    let mut unnoticed = Vec::new();
    for bit in 0..header.header_len * 8 {
        let mut changed = data.clone();
        changed[bit / 8] ^= 1 << (bit % 8);
        // The rounds of the key derivation can become huge. They ask first.
        if open(&changed).is_ok() {
            unnoticed.push(bit);
        }
    }
    assert_eq!(unnoticed, [0; 0]);

    // The case from above in detail: the key opens the file, and only the
    // hash tells that the algorithm is another one.
    let salsa20 = 2u32.to_le_bytes();
    let place = data[..header.header_len]
        .windows(7)
        .position(|part| part == [&[10, 4, 0][..], &salsa20].concat())
        .unwrap();
    let mut changed = data.clone();
    changed[place + 3] = 3;
    assert_eq!(
        open(&changed).err(),
        Some(Error::Damaged(Damage::HeaderHash))
    );
}

#[test]
fn version_3_1_without_a_header_hash_opens_with_a_remark() {
    let forge = Forge::version_3_1();
    let with_hash = open(&forge.file_with_header_hash(CLASSIC, PASSWORD)).unwrap();
    let without = open(&forge.file(CLASSIC, PASSWORD)).unwrap();
    assert!(without.remarks.header_hash_missing);
    assert!(!with_hash.remarks.header_hash_missing);
    assert_eq!(plain(&without), plain(&with_hash));

    // The right hash at a place where a user could have written it.
    let (inner, xml) = forge.parts(CLASSIC);
    let header = forge.header(&forge.outer(&inner));
    let xml = String::from_utf8(forge::with_header_hash(&xml, &header)).unwrap();
    let hidden = xml
        .replace("<HeaderHash>", "<!--<HeaderHash>")
        .replace("</HeaderHash>", "</HeaderHash>-->");
    let file = open(&forge.file_from_parts(&inner, hidden.as_bytes(), PASSWORD)).unwrap();
    assert!(file.remarks.header_hash_missing);
    let other = forge::with_header_hash(&forge.parts(CLASSIC).1, b"another header");
    assert_eq!(
        open(&forge.file_from_parts(&inner, &other, PASSWORD)).err(),
        Some(Error::Damaged(Damage::HeaderHash))
    );
}

/// KDBX 4 has better ways to protect its header. The element is not looked
/// for, and its absence is no remark.
#[test]
fn version_4_needs_no_header_hash() {
    let file = open(&Forge::default().file(CLASSIC, PASSWORD)).unwrap();
    assert!(!file.remarks.header_hash_missing);
}

/// Damage anywhere behind the header is told apart from a wrong password.
#[test]
fn a_changed_payload_is_damage_and_no_wrong_key() {
    let version_3_1 = Forge {
        block_size: 1000,
        ..Forge::version_3_1()
    };
    let version_4 = Forge {
        block_size: 1000,
        ..Forge::default()
    };
    for forge in [version_4, version_3_1] {
        let data = forge.file(CLASSIC, PASSWORD);
        let start = if forge.major == 3 {
            // Behind the encrypted start bytes, which prove the key.
            forge::read_header(&data).header_len + 32
        } else {
            forge::read_header(&data).header_len + 64
        };
        for index in (start..data.len()).step_by(7) {
            let mut changed = data.clone();
            changed[index] ^= 0x04;
            let error = open(&changed).err();
            assert!(
                matches!(error, Some(Error::Damaged(_))),
                "{index}: {error:?}"
            );
        }
    }
}

#[test]
fn many_small_blocks_are_joined() {
    for forge in [Forge::default(), Forge::version_3_1()] {
        let small = Forge {
            block_size: 100,
            ..forge.clone()
        };
        let expected = plain(&open(&forge.file(CLASSIC, PASSWORD)).unwrap());
        let found = plain(&open(&small.file(CLASSIC, PASSWORD)).unwrap());
        assert_eq!(found, expected);
    }
}

/// A file that unpacks to more than the limit is refused although it is
/// small.
#[test]
fn a_decompression_bomb_is_refused() {
    let limits = Limits {
        payload: 1 << 20,
        ..Limits::DESKTOP
    };
    for forge in [Forge::default(), Forge::version_3_1()] {
        let (inner, _) = forge.parts(CLASSIC);
        let payload = forge::gzip(&forge.payload(&inner, &vec![b' '; 8 << 20]));
        assert!(payload.len() < 20_000);
        let data = forge.file_from_payload(&inner, &payload, PASSWORD);
        let locked = LockedFile::read(&data, &limits).unwrap();
        let result = locked.unlock(
            &default_key().composite(),
            &Confirmed::nothing(),
            &NoControl,
        );
        assert_eq!(result.err().unwrap().code(), "limit-exceeded");
    }
}

/// A document that is empty or no XML at all is not the business of this
/// layer in KDBX 4, but KDBX 3.1 has to look for its hash.
#[test]
fn only_version_3_1_looks_into_the_document() {
    for forge in [Forge::default(), Forge::version_3_1()] {
        let (inner, _) = forge.parts(CLASSIC);
        let data = forge.file_from_parts(&inner, b"<KeePassFile><Meta></x>", PASSWORD);
        let expected = (forge.major == 3).then_some(Error::Damaged(Damage::Xml));
        assert_eq!(open(&data).err(), expected);
    }
}

#[test]
fn an_uncompressed_file_stays_uncompressed() {
    let forge = Forge {
        compress: false,
        ..Forge::version_3_1()
    };
    let data = forge.file_with_header_hash(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    file.settings.version = FormatVersion::V4_1;
    let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
    assert_eq!(forge::read(&saved, PASSWORD).outer_field(3), [0; 4]);
}
