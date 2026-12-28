//! A new database (KDBX-06).

use keemesh_core::{
    crypto::NoControl,
    edit::{
        Deletion, GroupProperties, add_entry, add_group, add_icon, delete, new_database, new_entry,
    },
    error::EditProblem,
    file,
    kdbx::{Confirmed, FormatVersion, Limits, LockedFile, Settings},
    model::{Database, DeletedObjects, Uuid},
    secret::SecretBytes,
};

use crate::{
    cli::Cli,
    compare,
    doc::{CHEAP, write},
    example::{as_saved, at, problem},
    schema::assert_valid,
    support::{default_key, scratch_file},
    xml,
};

/// Every element that a new database of the original has, with what is in it.
#[test]
fn a_new_database_has_all_settings() {
    let database = new_database("Family", "Passwords", at(0)).unwrap();
    assert!(!database.root.uuid.is_zero());
    let mut expected = database.clone();
    expected.root.uuid = Uuid::from_bytes([1; 16]);
    let time = "AJ+84A4AAAA=";
    let zero = crate::doc::ZERO;
    let group = "AQEBAQEBAQEBAQEBAQEBAQ==";
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\
         <KeePassFile><Meta><Generator>KeeMesh</Generator>\
         <SettingsChanged>{time}</SettingsChanged>\
         <DatabaseName>Family</DatabaseName><DatabaseNameChanged>{time}</DatabaseNameChanged>\
         <DatabaseDescription></DatabaseDescription>\
         <DatabaseDescriptionChanged>{time}</DatabaseDescriptionChanged>\
         <DefaultUserName></DefaultUserName>\
         <DefaultUserNameChanged>{time}</DefaultUserNameChanged>\
         <MaintenanceHistoryDays>365</MaintenanceHistoryDays><Color></Color>\
         <MasterKeyChanged>{time}</MasterKeyChanged>\
         <MasterKeyChangeRec>-1</MasterKeyChangeRec>\
         <MasterKeyChangeForce>-1</MasterKeyChangeForce>\
         <MemoryProtection><ProtectTitle>False</ProtectTitle>\
         <ProtectUserName>False</ProtectUserName><ProtectPassword>True</ProtectPassword>\
         <ProtectURL>False</ProtectURL><ProtectNotes>False</ProtectNotes></MemoryProtection>\
         <RecycleBinEnabled>True</RecycleBinEnabled><RecycleBinUUID>{zero}</RecycleBinUUID>\
         <RecycleBinChanged>{time}</RecycleBinChanged>\
         <EntryTemplatesGroup>{zero}</EntryTemplatesGroup>\
         <EntryTemplatesGroupChanged>{time}</EntryTemplatesGroupChanged>\
         <HistoryMaxItems>10</HistoryMaxItems><HistoryMaxSize>6291456</HistoryMaxSize>\
         <LastSelectedGroup>{zero}</LastSelectedGroup>\
         <LastTopVisibleGroup>{zero}</LastTopVisibleGroup><CustomData></CustomData></Meta>\
         <Root><Group><UUID>{group}</UUID><Name>Passwords</Name><Notes></Notes>\
         <IconID>48</IconID><Times><CreationTime>{time}</CreationTime>\
         <LastModificationTime>{time}</LastModificationTime>\
         <LastAccessTime>{time}</LastAccessTime><ExpiryTime>{time}</ExpiryTime>\
         <Expires>False</Expires><UsageCount>0</UsageCount>\
         <LocationChanged>{time}</LocationChanged></Times><IsExpanded>True</IsExpanded>\
         <DefaultAutoTypeSequence></DefaultAutoTypeSequence>\
         <EnableAutoType>Null</EnableAutoType><EnableSearching>Null</EnableSearching>\
         <LastTopVisibleEntry>{zero}</LastTopVisibleEntry></Group>\
         <DeletedObjects></DeletedObjects></Root></KeePassFile>"
    );
    assert_eq!(write(&expected), document);
    assert_eq!(database.deleted_objects, Some(DeletedObjects::default()));
}

/// Something in every place of a new database.
fn filled() -> Database {
    let mut database = new_database("Family", "Passwords", at(0)).unwrap();
    let root = database.root.uuid;
    let properties = GroupProperties {
        name: "Bank".into(),
        ..GroupProperties::default()
    };
    let group = add_group(&mut database, root, &properties, at(1)).unwrap();
    let mut version = new_entry(&database).unwrap();
    version.set_field("Title", "Example".into(), false);
    version.set_field("Password", "invented 1".into(), true);
    // The smallest PNG image: one point.
    let image = [
        "89504e470d0a1a0a0000000d494844520000000100000001080400000",
        "0b51c0c020000000b4944415478da6364f80f00010501012718e3660",
        "000000049454e44ae426082",
    ]
    .concat();
    let image: Vec<u8> = (0..image.len() / 2)
        .map(|at| u8::from_str_radix(&image[2 * at..2 * at + 2], 16).unwrap())
        .collect();
    let icon = add_icon(&mut database, SecretBytes::from(image), "Point", at(1)).unwrap();
    version.custom_icon = icon.into();
    let entry = add_entry(&mut database, group, version, at(2)).unwrap();
    let version = new_entry(&database).unwrap();
    add_entry(&mut database, root, version, at(2)).unwrap();
    let deleted = delete(&mut database, entry, "Recycle bin", at(3));
    assert_eq!(deleted, Ok(Deletion::Recycled));
    database
}

#[test]
fn a_new_database_is_saved_and_opened_again() {
    for database in [new_database("", "", at(0)).unwrap(), filled()] {
        let mut settings = Settings::for_new_database().unwrap();
        let key = settings.renew_key(&default_key().composite(), &NoControl);
        let data = file::save(&database, &settings, &key.unwrap(), &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let composite = default_key().composite();
        let key = locked.derive_key(&composite, &Confirmed::nothing(), &NoControl);
        let opened = file::open(&locked, &key.unwrap(), &Limits::DESKTOP).unwrap();
        assert!(opened.database == as_saved(&database));
        assert_eq!(opened.remarks, file::Remarks::default());
        assert_eq!(opened.settings.cipher, settings.cipher);
        assert_eq!(opened.settings.kdf, settings.kdf);
    }
}

#[test]
fn a_new_database_is_what_the_schema_asks_for() {
    let documents = [new_database("", "", at(0)).unwrap(), filled()];
    let documents = documents.iter().enumerate();
    let documents: Vec<_> = documents
        .map(|(number, database)| (format!("new-{number}"), write(database).into_bytes()))
        .collect();
    assert_valid(&documents);
}

/// `keepassxc-cli` opens it and exports the same.
#[test]
fn another_program_opens_a_new_database() {
    let Some(cli) = Cli::find() else { return };
    for database in [new_database("Empty", "", at(0)).unwrap(), filled()] {
        let (settings, key) = &*CHEAP;
        let data = file::save(&database, settings, key, &Limits::DESKTOP).unwrap();
        let path = scratch_file("new.kdbx");
        std::fs::write(&path, &data).unwrap();
        let export = cli.export(&path, &default_key()).unwrap();
        let mut document = xml::parse(write(&database).as_bytes());
        let mut export = xml::parse(&export);
        for tree in [&mut document, &mut export] {
            tree.visit_mut(&mut without_form);
        }
        document.visit_mut(&mut |node| {
            // The tests show protected values in brackets.
            let text = node.text.strip_prefix("[[");
            if let Some(text) = text.and_then(|text| text.strip_suffix("]]")) {
                node.text = text.into();
            }
        });
        let (document, export) = (compare::normalise(document), compare::normalise(export));
        compare::assert_same("new", &document, &export);
    }
}

/// Removes what the other program writes in another way: the order of the
/// elements and of the fields, two elements that say nothing if they are
/// empty, and `Null` without a capital letter.
fn without_form(node: &mut xml::Node) {
    node.children
        .retain(|child| child.name != "CustomIcons" || !child.children.is_empty());
    node.children
        .retain(|child| child.name != "DefaultSequence" || !child.text.is_empty());
    let order = |node: &xml::Node| (node.name.clone(), node.child_text("Key").to_owned());
    node.children.sort_by_key(order);
    if node.name.starts_with("Enable") {
        node.text.make_ascii_lowercase();
    }
}

/// Older programs can open it too.
#[test]
fn a_new_database_needs_no_newer_version_of_the_format() {
    let database = new_database("Family", "Passwords", at(0)).unwrap();
    let (settings, key) = &*CHEAP;
    let data = file::save(&database, settings, key, &Limits::DESKTOP).unwrap();
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    assert_eq!(locked.header().version(), FormatVersion::V4_0);
}

#[test]
fn names_that_the_format_cannot_hold() {
    let characters = problem(EditProblem::Characters);
    assert_eq!(new_database("\u{B}", "Passwords", at(0)), characters);
    let characters = problem(EditProblem::Characters);
    assert_eq!(new_database("Family", "\0", at(0)), characters);
}
