//! There and back: this program writes a file, the original changes it, this
//! program reads it again. Nothing is missing but what the original itself
//! does not know (KDBX-05, TEST-03).

use keemesh_core::{
    file,
    kdbx::{Limits, LockedFile, Settings},
};

use crate::{
    cli::Cli,
    compare,
    corpus::{saved, that_the_original_opens},
    example,
    forge::{self, Forge},
    judge::{
        As, Judge, Rule, child_mut, compare_versions, document, exported, in_xml,
        take_settings_changed,
    },
    second,
    support::{CLASSIC, PASSWORD, TestKey, default_key, unlock},
    tool::{KDBX_3_1, Made, Original, each},
    xml::Node,
};

/// What the original adds to every file in these tests.
const ADDED: &str = "Added in this test";

fn add_entry(original: &Original, data: &[u8], key: &TestKey) -> Made {
    let title = format!("-Title:{ADDED}");
    let made = original.change(data, key, "AddEntry", &[&title]);
    made.unwrap_or_else(|error| panic!("{error}"))
}

/// Takes the added entry out of the topmost group.
fn without_added(mut tree: Node) -> Node {
    let root = child_mut(&mut tree, "Root").unwrap();
    let top = child_mut(root, "Group").unwrap();
    let before = top.children.len();
    top.children.retain(|entry| {
        let mut fields = entry.children.iter();
        entry.name != "Entry" || !fields.any(|field| field.child_text("Value") == ADDED)
    });
    assert_eq!(top.children.len() + 1, before);
    tree
}

/// The settings of a file that do not change with every save.
fn lasting(settings: &Settings) -> String {
    let kdf = format!("{:?}", settings.kdf);
    let (cipher, compression) = (settings.cipher, settings.compression);
    // The salt is new.
    let (start, rest) = kdf.split_once("salt: [").unwrap();
    let (_, end) = rest.split_once(']').unwrap();
    format!("{cipher:?} {compression:?} {start}{end}")
}

#[test]
fn every_file_comes_back_complete() {
    let Some(original) = Original::find() else {
        return;
    };
    each(&that_the_original_opens(), |opened| {
        let (name, key) = (&opened.sample.name, &opened.sample.key);
        let data = saved(opened);
        let ours = document(&data, key);
        let back = add_entry(&original, &data, key);

        let theirs = without_added(document(&back.data, key));
        Judge::default().compare(name, &ours, (As::File, &theirs), back.span);
        compare_versions(name, &ours, &data, &back.data);
        let (before, _) = unlock(&data, key).unwrap();
        let (after, transformed) = unlock(&back.data, key).unwrap();
        assert_eq!(
            lasting(&before.settings),
            lasting(&after.settings),
            "{name}"
        );

        // Written once more by this program it is still the same.
        let locked = LockedFile::read(&back.data, &Limits::DESKTOP).unwrap();
        let read = file::open(&locked, &transformed, &Limits::DESKTOP).unwrap();
        let again = file::save(
            &read.database,
            &read.settings,
            &transformed,
            &Limits::DESKTOP,
        );
        let mut again = without_added(document(&again.unwrap(), key));
        let meta = child_mut(&mut again, "Meta").unwrap();
        child_mut(meta, "Generator").unwrap().text = "KeePass".into();
        compare::assert_same(name, &theirs, &again);
    });
}

/// Fields of the headers: the original keeps the public custom data with
/// all their types. It drops fields that it does not know.
#[test]
fn the_original_drops_unknown_fields_of_the_headers() {
    let Some(original) = Original::find() else {
        return;
    };
    let public: Vec<forge::Item> = vec![
        (0x42, "Example.Bytes".into(), vec![0, 1, 2, 255]),
        (0x04, "Example.UInt32".into(), 7u32.to_le_bytes().into()),
        (0x05, "Example.UInt64".into(), 8u64.to_le_bytes().into()),
        (0x08, "Example.Bool".into(), vec![1]),
        (0x0C, "Example.Int32".into(), (-9i32).to_le_bytes().into()),
        (0x0D, "Example.Int64".into(), (-10i64).to_le_bytes().into()),
        (0x18, "Example.String".into(), "Zeichen ä€".into()),
    ];
    let forge = Forge {
        extra_outer: vec![
            (1, (12, forge::write_dictionary(&public))),
            (2, (99, vec![1; 300])),
        ],
        extra_inner: vec![(1, (77, b"unknown".to_vec()))],
        ..Forge::default()
    };
    let key = default_key();
    let forged = forge.file(CLASSIC, PASSWORD);
    let locked = LockedFile::read(&forged, &Limits::DESKTOP).unwrap();
    let (_, transformed) = unlock(&forged, &key).unwrap();
    let read = file::open(&locked, &transformed, &Limits::DESKTOP).unwrap();
    let data = file::save(
        &read.database,
        &read.settings,
        &transformed,
        &Limits::DESKTOP,
    );
    let data = data.unwrap();

    let ours = forge::read(&data, PASSWORD);
    assert!(forge::ids(&ours.outer).contains(&99));
    assert!(forge::ids(&ours.inner).contains(&77));
    let back = add_entry(&original, &data, &key).data;
    let theirs = forge::read(&back, PASSWORD);
    assert!(!forge::ids(&theirs.outer).contains(&99));
    assert!(!forge::ids(&theirs.inner).contains(&77));
    let sorted = |file: &forge::Container| {
        let mut items = forge::read_dictionary(file.outer_field(12));
        items.sort();
        items
    };
    assert_eq!(sorted(&theirs), sorted(&ours));
}

/// Characters that are easily lost arrive in the original: line ends of all
/// kinds, white space around a text and, in a protected field, what XML
/// cannot hold at all.
#[test]
fn the_original_reads_every_character() {
    let Some(original) = Original::find() else {
        return;
    };
    let texts = [
        ("Lines", "a\rb\r\nc\nd", false),
        ("Around", " \t a \t ", false),
        ("Blank", "  ", false),
        ("Outside", "😀 𝄞 \u{FEFF}|\u{85}|\u{2028}|", false),
        ("Forbidden", "a\u{1}b\u{B}c\u{1F}d\u{FFFE}e\u{FFFF}", true),
        ("Blank and protected", " \r", true),
    ];
    let mut database = example::database();
    let entry = database.entry_mut(example::uuid(10)).unwrap();
    for (name, text, protected) in texts {
        entry.current.set_field(name, text.into(), protected);
    }
    let data = example::file(&database);
    each(&texts, |(name, text, _)| {
        let field = format!("-Field:{name}");
        let which = format!("-refx-UUID:{}", "0A".repeat(16));
        let said = original.ask(&data, &default_key(), "GetEntryString", &[&field, &which]);
        let (said, _) = said.unwrap();
        assert!(said.starts_with(&format!("{text}\n")), "{name}: {said:?}");
    });
}

/// All characters that XML can hold, in groups, arrive in both programs: in a
/// readable field and in a protected one, whose text is not XML at all.
#[test]
fn both_programs_read_all_of_unicode() {
    let (Some(original), Some(cli)) = (Original::find(), Cli::find()) else {
        return;
    };
    let all: Vec<char> = ('\u{20}'..=char::MAX).filter(|c| in_xml(*c)).collect();
    let mut database = example::database();
    let entry = database.entry_mut(example::uuid(10)).unwrap();
    for (number, part) in all.chunks(5000).enumerate() {
        // Another program could take the first or the last one for a sign of
        // its own.
        let text = format!("<{}>", part.iter().collect::<String>());
        let version = &mut entry.current;
        version.set_field(&format!("Own {number}"), (&*text).into(), number % 2 == 0);
        version.set_field(&format!("Too {number}"), (&*text).into(), number % 2 == 1);
    }
    let (data, key) = (example::file(&database), default_key());
    let ours = document(&data, &key);
    let export = original.export(&data, &key).unwrap();
    let theirs = exported(&export.data);
    Judge::default().compare("export", &ours, (As::Export, &theirs), export.span);
    let back = original.change(&data, &key, "AddEntry", &[&format!("-Title:{ADDED}")]);
    let back = back.unwrap();
    let theirs = without_added(document(&back.data, &key));
    Judge::default().compare("file", &ours, (As::File, &theirs), back.span);

    let export = cli.export_data(&data, &key).unwrap();
    let mut export = crate::xml::parse(&export);
    compare::times_to_kdbx_4(&mut export);
    let lost = second::lost(&ours, &export);
    assert!(lost.is_empty(), "{:.2000}", format!("{lost:?}"));
}

/// It keeps such characters only where it writes a protected value. A title
/// loses them as soon as it saves the file.
#[test]
fn the_original_drops_what_xml_cannot_hold() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut database = example::database();
    let entry = database.entry_mut(example::uuid(10)).unwrap();
    let version = &mut entry.current;
    version.set_field("Title", "a\u{1}b\rc".into(), false);
    version.set_field("Password", "a\u{1}b\rc".into(), true);
    version.set_field("Own", "a\u{1}b\rc".into(), true);
    let (data, key) = (example::file(&database), default_key());
    let ours = document(&data, &key);
    let back = add_entry(&original, &data, &key);
    let theirs = without_added(document(&back.data, &key));
    let mut judge = Judge::default();
    judge.compare("file", &ours, (As::File, &theirs), back.span);
    assert!(judge.used.contains(&Rule::Characters));
    let mut values = Vec::new();
    theirs.all("Value", &mut values);
    let count = |text: &str| values.iter().filter(|value| value.text == text).count();
    assert_eq!((count("a\u{1}b\rc"), count("ab\nc")), (2, 1));

    let export = original.export(&data, &key).unwrap();
    let theirs = exported(&export.data);
    judge.compare("export", &ours, (As::Export, &theirs), export.span);
}

/// The original writes KDBX 3.1 only when it is told to. This program reads
/// the same in it as the original in the file from before.
#[test]
fn the_older_version_from_the_original_is_read() {
    let Some(original) = Original::find() else {
        return;
    };
    let is_older = |name: &str| name.starts_with("kdbx40-aes256") || name.starts_with("kdbx31");
    let mut files = that_the_original_opens();
    files.retain(|opened| is_older(&opened.sample.name));
    let read = each(&files, |opened| {
        let (name, key) = (&opened.sample.name, &opened.sample.key);
        let data = saved(opened);
        let older = original.export_as(&data, key, KDBX_3_1).unwrap();
        let (file, transformed) = unlock(&older.data, key).unwrap();
        assert_eq!(file.settings.version.major, 3);

        // Through the data model and back into a document.
        let locked = LockedFile::read(&older.data, &Limits::DESKTOP).unwrap();
        let read = file::open(&locked, &transformed, &Limits::DESKTOP).unwrap();
        let settings = crate::support::writable(&read.settings);
        let again = file::save(&read.database, &settings, &transformed, &Limits::DESKTOP);
        let mut ours = document(&again.unwrap(), key);
        let export = original.export(&data, key).unwrap();
        let theirs = exported(&export.data);
        assert!(take_settings_changed(&mut ours, &theirs));
        Judge::default().compare(name, &ours, (As::Export, &theirs), export.span);
    });
    assert!(read.len() > 8);
}

/// KDBX 3.0 is 3.1 before the hash of the header was invented. The original
/// still opens such a file, and this program reads the same in it (KDBX-12).
#[test]
fn the_oldest_version_is_read_as_well() {
    let Some(original) = Original::find() else {
        return;
    };
    let key = default_key();
    let forge = Forge {
        minor: 0,
        ..Forge::version_3_1()
    };
    let oldest = forge.file(CLASSIC, PASSWORD);
    let export = original.export(&oldest, &key).unwrap();
    let theirs = exported(&export.data);

    // Through the data model and into a new file.
    let locked = LockedFile::read(&oldest, &Limits::DESKTOP).unwrap();
    let (_, transformed) = unlock(&oldest, &key).unwrap();
    let read = file::open(&locked, &transformed, &Limits::DESKTOP).unwrap();
    let mut ours = document(&example::file(&read.database), &key);
    assert!(take_settings_changed(&mut ours, &theirs));
    Judge::default().compare("3.0", &ours, (As::Export, &theirs), export.span);
}
