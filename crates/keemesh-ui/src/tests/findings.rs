//! What is in a file and not on the screen is said once (KDBX-04).

use std::path::Path;

use keemesh_core::{
    crypto::NoControl,
    file::{self, Opened, Remarks},
    kdbx::{
        self, Confirmed, Content, FormatVersion, Limits, LockedFile, Settings, TransformedKey,
        VariantDictionary, VariantValue,
    },
    key::{CompositeKey, PasswordKey},
    secret::SecretText,
    xml,
};

use super::{
    bench::{Bench, open_on_shelf, start_again},
    sample::PASSWORD,
};
use crate::generated::{Command, Page};

const UNKNOWN: &str = "that this version of KeeMesh does not know";
const DAMAGED: &str = "are damaged or incomplete";
const UNPLACED: &str = "that KeeMesh cannot assign to anything";

/// Opens a file without the program.
fn open(path: &Path) -> (Opened, TransformedKey) {
    let data = std::fs::read(path).unwrap();
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let password = PasswordKey::new(&SecretText::from(PASSWORD.to_owned()));
    let composite = CompositeKey::new(vec![Box::new(password)]).unwrap();
    let key = locked.derive_key(&composite, &Confirmed::nothing(), &NoControl);
    let key = key.unwrap();
    (file::open(&locked, &key, &Limits::DESKTOP).unwrap(), key)
}

fn remarks_of(path: &Path) -> Remarks {
    open(path).0.remarks
}

/// Writes a file as another program would: with other settings and another document.
/// Returns what the core says about it.
pub(super) fn rewrite(
    path: &Path,
    settings: impl FnOnce(&mut Settings),
    document: impl FnOnce(String) -> String,
) -> Remarks {
    let (mut opened, key) = open(path);
    settings(&mut opened.settings);
    let written = xml::write(&opened.database, &Limits::DESKTOP).unwrap();
    let text = String::from_utf8(written.xml.expose().to_vec()).unwrap();
    let text = document(text);
    let content = Content {
        xml: text.as_bytes(),
        attachments: &written.attachments,
        inner_key: written.inner_key,
    };
    let data = kdbx::save(content, &opened.settings, &key, &Limits::DESKTOP).unwrap();
    std::fs::write(path, data).unwrap();
    remarks_of(path)
}

fn next_version(settings: &mut Settings) {
    settings.version = FormatVersion { major: 4, minor: 2 };
}

/// A part of the header that nobody knows today.
pub(super) fn later_item(settings: &mut Settings) {
    next_version(settings);
    let mut public = VariantDictionary::new();
    let (kind, data) = (0x77, vec![1, 2, 3]);
    public.set("Later_Item", VariantValue::Unknown { kind, data });
    settings.public_custom_data = Some(public);
}

fn says(bench: &Bench) -> [bool; 3] {
    [UNKNOWN, DAMAGED, UNPLACED].map(|text| bench.has_text(text))
}

/// Opens a file that was changed like this, and returns the program.
fn open_again(change: impl FnOnce(&Path)) -> Bench {
    let (bench, path) = open_on_shelf(Vec::new());
    assert_eq!(says(&bench), [false; 3]);
    bench.add_entry("One");
    bench.run(Command::Lock);
    change(&path);
    bench.unlock();
    assert_eq!(bench.page(), Page::Main);
    bench
}

/// Everything in it stays, but the user does not see it. They have to know that before
/// they rely on what they see.
#[test]
fn unknown_parts_of_a_newer_version_are_pointed_out_once() {
    let bench = open_again(|path| {
        let remarks = rewrite(path, later_item, |text| text);
        assert!(remarks.file.newer_version && remarks.file.unknown_parts);
    });
    assert_eq!(says(&bench), [true, false, false]);
    // Perhaps nobody has read it before the lock.
    bench.run(Command::Lock);
    assert_eq!(says(&bench), [true, false, false]);
    bench.unlock();
    assert_eq!(bench.all("Close message").len(), 1);
    bench.press("Close message");
    // A save keeps them, as the message says, and that is nothing new.
    bench.add_entry("Two");
    bench.run(Command::Lock);
    bench.unlock();
    assert_eq!(says(&bench), [false; 3]);
    start_again(&bench.folder, |bench| {
        bench.press("Example");
        bench.unlock();
        assert_eq!(says(bench), [false; 3]);
        let path = bench.folder.path().join("shelf/Example.kdbx");
        let remarks = remarks_of(&path);
        assert!(remarks.file.newer_version && remarks.file.unknown_parts);
    });
}

/// There is nothing in it that is not in every other file.
#[test]
fn the_number_of_a_newer_version_alone_is_no_reason() {
    let bench = open_again(|path| {
        let remarks = rewrite(path, next_version, |text| text);
        assert!(remarks.file.newer_version && !remarks.file.unknown_parts);
    });
    assert_eq!(says(&bench), [false; 3]);
}

#[test]
fn unknown_elements_of_a_newer_version_are_pointed_out() {
    let bench = open_again(|path| {
        let later = |text: String| text.replacen("<Entry>", "<Entry><Later>1</Later>", 1);
        assert_eq!(
            rewrite(path, next_version, later).document.unknown_content,
            1
        );
    });
    assert_eq!(says(&bench), [true, false, false]);
}

#[test]
fn what_cannot_be_read_is_pointed_out() {
    let bench = open_again(|path| {
        let damage = |text: String| text.replacen("<IconID>", "<IconID>x", 1);
        assert_eq!(rewrite(path, |_| (), damage).document.unreadable_values, 1);
    });
    assert_eq!(says(&bench), [false, true, false]);
}

/// What a save drops is not among what "is kept".
#[test]
fn what_will_be_gone_is_said_to_be_so() {
    let bench = open_again(|path| {
        rewrite(path, later_item, |text| text);
        let mut data = std::fs::read(path).unwrap();
        data.extend(b"more");
        std::fs::write(path, data).unwrap();
    });
    assert_eq!(says(&bench), [false, false, true]);
    bench.press("Close message");
    bench.add_entry("Two");
    let path = bench.folder.path().join("shelf/Example.kdbx");
    assert!(!remarks_of(&path).file.trailing_data);
    // Now the other reason is the first one.
    bench.run(Command::Lock);
    bench.unlock();
    assert_eq!(says(&bench), [true, false, false]);
}
