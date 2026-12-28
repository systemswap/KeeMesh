//! The layout of a file as the specification of KDBX 4 fixes it, byte by
//! byte, where no other test looks at the bytes themselves.

use keemesh_core::{
    Error,
    error::Damage,
    kdbx::{FormatVersion, Limits, LockedFile},
};

use crate::{
    forge::{self, Forge},
    support::{CLASSIC, PASSWORD, default_key, plain, save_plain, unlock},
};

/// Signatures, version, layout of the fields and closing field of a file that
/// this program writes, spelled out as numbers.
#[test]
fn the_start_of_a_saved_file() {
    let data = Forge::default().file(CLASSIC, PASSWORD);
    let (mut file, key) = unlock(&data, &default_key()).unwrap();
    for (version, number) in [
        (FormatVersion::V4_0, 0x0004_0000u32),
        (FormatVersion::V4_1, 0x0004_0001),
    ] {
        file.settings.version = version;
        let data = save_plain(&plain(&file), &file.settings, &key).unwrap();
        let word = |place: usize| u32::from_le_bytes(data[place..place + 4].try_into().unwrap());
        assert_eq!(word(0), 0x9AA2_D903);
        assert_eq!(word(4), 0xB54B_FB67);
        assert_eq!(word(8), number);
        // The first field: its number, four bytes of size, its value.
        assert_eq!(data[12], 2);
        assert_eq!(word(13), 16);
        assert_eq!(data[17..33], forge::AES256);
        let second = forge::read(&data, PASSWORD);
        assert_eq!(second.outer_end, [0x0D, 0x0A, 0x0D, 0x0A]);
        assert_eq!(
            data[second.header_len - 9..second.header_len],
            [0, 4, 0, 0, 0, 0x0D, 0x0A, 0x0D, 0x0A]
        );
        assert_eq!(second.inner_end, []);
    }
}

/// The closing field of the inner header should be empty. If it is not, its
/// content means nothing, and it is not taken for a part of the document.
#[test]
fn the_closing_field_of_the_inner_header_can_have_any_content() {
    let forge = Forge::default();
    let (inner, xml) = forge.parts(CLASSIC);
    let mut payload = forge.payload(&inner, b"");
    assert_eq!(payload[payload.len() - 5..], [0; 5]);
    payload.truncate(payload.len() - 4);
    payload.extend(4u32.to_le_bytes());
    payload.extend(b"<X/>");
    payload.extend(&xml);
    let data = forge.file_from_payload(&inner, &forge::gzip(&payload), PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let good = unlock(&forge.file(CLASSIC, PASSWORD), &default_key()).unwrap();
    assert_eq!(plain(&file), plain(&good.0));
    let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
    assert_eq!(forge::read(&saved, PASSWORD).inner_end, []);
}

/// The items of a variant dictionary and the fields of the header can stand
/// in any order.
#[test]
fn parameters_and_fields_in_another_order() {
    let argon2 = forge::kdf_argon2(forge::KDF_ARGON2D, 1 << 20, 2, 2, 0x13);
    for kdf in [forge::kdf_aes(forge::KDF_AES, 10), argon2] {
        let expected = Forge {
            kdf: kdf.clone(),
            ..Forge::default()
        };
        let expected = unlock(&expected.file(CLASSIC, PASSWORD), &default_key()).unwrap();
        for start in 0..kdf.len() {
            let mut turned = kdf.clone();
            turned.rotate_left(start);
            turned.reverse();
            let forge = Forge {
                kdf: turned,
                ..Forge::default()
            };
            let (inner, xml) = forge.parts(CLASSIC);
            let mut fields = forge.outer(&inner);
            let turn = start % fields.len();
            fields.rotate_left(turn);
            let payload = forge::gzip(&forge.payload(&inner, &xml));
            let data = forge.file_from_header(forge.header(&fields), &payload, PASSWORD);
            let (file, _) = unlock(&data, &default_key()).unwrap();
            assert_eq!(file.settings.kdf, expected.0.settings.kdf);
            assert_eq!(plain(&file), plain(&expected.0));
        }
    }
}

/// A block is checked before anything is done with its content. If it were
/// decrypted first, the damage of the last block would show as a wrong
/// padding, and the one of the others as a wrong compression.
#[test]
fn a_block_is_checked_before_its_content_is_used() {
    for cipher in [forge::AES256, forge::TWOFISH, forge::CHACHA20] {
        let forge = Forge {
            cipher,
            block_size: 700,
            ..Forge::default()
        };
        let data = forge.file(CLASSIC, PASSWORD);
        let (_, key) = unlock(&data, &default_key()).unwrap();
        let blocks = forge::read(&data, PASSWORD).blocks;
        assert!(blocks.len() > 2);
        let mut place = forge::read_header(&data).header_len + 64;
        for (index, len) in (0u64..).zip(blocks) {
            for offset in [0, len / 2, len - 1] {
                let mut changed = data.clone();
                changed[place + 36 + offset] ^= 1;
                let locked = LockedFile::read(&changed, &Limits::DESKTOP).unwrap();
                assert_eq!(
                    locked.open(&key).err(),
                    Some(Error::Damaged(Damage::BlockHash(index)))
                );
            }
            place += 36 + len;
        }
    }
}
