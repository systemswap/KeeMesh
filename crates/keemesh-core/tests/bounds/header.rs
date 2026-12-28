//! Headers of many MiB when there is not enough memory for them. That is an
//! error, and what else is open stays open.

use keemesh_core::{
    crypto::NoControl,
    file,
    kdbx::{Confirmed, Limits, LockedFile},
    xml,
};

use crate::{
    Work, assert_says, code,
    forge::{Forge, write_dictionary},
    support::{CLASSIC, PASSWORD, default_key},
};

/// A file with an unknown field of this length.
fn with_field(len: usize) -> Vec<u8> {
    let forge = Forge {
        extra_outer: vec![(0, (200, vec![1; len]))],
        ..Forge::default()
    };
    forge.file(CLASSIC, PASSWORD)
}

fn read(file: Vec<u8>) -> Work {
    Box::new(move || code(LockedFile::read(&file, &Limits::DESKTOP)).into())
}

#[test]
fn an_unknown_field_that_does_not_fit() {
    let test = "header::an_unknown_field_that_does_not_fit";
    assert_says(test, || read(with_field(100 << 20)), "out-of-memory");
}

#[test]
fn a_key_derivation_that_does_not_fit() {
    let prepare = || {
        let mut forge = Forge::default();
        let long = |len| vec![1; len];
        forge.kdf.push((0x42, "K".into(), long(100 << 20)));
        read(forge.file(CLASSIC, PASSWORD))
    };
    let test = "header::a_key_derivation_that_does_not_fit";
    assert_says(test, prepare, "out-of-memory");
}

#[test]
fn public_data_that_does_not_fit() {
    let prepare = || {
        let data = write_dictionary(&[(0x18, "a".into(), vec![b'a'; 100 << 20])]);
        let forge = Forge {
            extra_outer: vec![(0, (12, data))],
            ..Forge::default()
        };
        read(forge.file(CLASSIC, PASSWORD))
    };
    let test = "header::public_data_that_does_not_fit";
    assert_says(test, prepare, "out-of-memory");
}

/// The file is read already. The settings for the next save need the field a
/// second time.
#[test]
fn a_second_copy_that_does_not_fit() {
    let prepare = || {
        // The case has a process of its own.
        let file = Vec::leak(with_field(100 << 20));
        let locked = LockedFile::read(file, &Limits::DESKTOP).unwrap();
        let work = move || {
            let key = default_key().composite();
            code(locked.unlock(&key, &Confirmed::nothing(), &NoControl)).into()
        };
        Box::new(work) as Work
    };
    let test = "header::a_second_copy_that_does_not_fit";
    assert_says(test, prepare, "out-of-memory");
}

/// Saving needs the field once more for each thing it does with it.
#[test]
fn a_save_that_does_not_fit() {
    let prepare = || {
        let data = with_field(100 << 20);
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let composite = default_key().composite();
        let unlocked = locked.unlock(&composite, &Confirmed::nothing(), &NoControl);
        let (unlocked, key) = unlocked.unwrap();
        let (database, _) = xml::read(&unlocked.payload, &Limits::DESKTOP).unwrap();
        let settings = unlocked.settings;
        let work = move || code(file::save(&database, &settings, &key, &Limits::DESKTOP)).into();
        Box::new(work) as Work
    };
    let test = "header::a_save_that_does_not_fit";
    assert_says(test, prepare, "out-of-memory");
}
