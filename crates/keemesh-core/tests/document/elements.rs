//! Every element and attribute of the schema: what its value means and how
//! it is written. The names of these tests stand in `conformance.tsv`.
//!
//! The elements are given in another order than that of the schema, because
//! the order does not matter for a reader.

use keemesh_core::{
    kdbx::Attachment,
    model::{Database, Inheritable, Time, Uuid},
};

use crate::doc::{
    ENTRY, INNER, OTHER, TOP, content, entry_of, group_of, inner_group, meta_of, only_entry,
    read_plain, read_with, top_of, with_entry, with_group, with_meta, with_top, write, write_with,
};

/// 2024-01-02 03:04:05 and the four seconds behind it, as KDBX 4 writes them.
const TIMES: [&str; 5] = [
    "JXQl3Q4AAAA=",
    "JnQl3Q4AAAA=",
    "J3Ql3Q4AAAA=",
    "KHQl3Q4AAAA=",
    "KXQl3Q4AAAA=",
];

fn time(index: usize) -> Option<Time> {
    let first = Time::parse_iso("2024-01-02T03:04:05Z").unwrap().seconds();
    Some(Time::from_seconds(first + i64::try_from(index).unwrap()))
}

fn uuid(text: &[u8; 16]) -> Option<Uuid> {
    Some(Uuid::from_bytes(*text))
}

/// Reads a document without anything unusual, lets `check` look at the
/// database, writes it, and compares the part that `part` takes from it.
fn there_and_back(
    document: &str,
    check: impl Fn(&Database),
    part: impl Fn(&str) -> &str,
    expected: &str,
) {
    let database = read_plain(document);
    check(&database);
    let written = write(&database);
    assert_eq!(part(&written), expected);
    // What was written means the same.
    let again = read_plain(&written);
    check(&again);
    assert_eq!(again.root, database.root);
    assert_eq!(write(&again), written);
}

#[test]
fn the_times_of_these_tests_are_right() {
    for (index, text) in TIMES.iter().enumerate() {
        let database = read_plain(&with_meta(&format!(
            "<SettingsChanged>{text}</SettingsChanged>"
        )));
        assert_eq!(database.meta.settings_changed.get(), time(index));
    }
}

#[test]
fn document_with_declaration_and_both_parts() {
    let database = read_plain(&with_meta(""));
    assert_eq!(database.root.uuid, Uuid::from_bytes(*b"top-group------1"));
    let written = write(&database);
    let start = "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?><KeePassFile><Meta>";
    assert!(written.starts_with(start));
    assert_eq!(
        written.strip_prefix(start).unwrap(),
        format!(
            "<Generator>KeeMesh</Generator></Meta><Root><Group><UUID>{TOP}</UUID></Group></Root>\
             </KeePassFile>"
        )
    );
}

#[test]
fn generator_is_read_and_replaced() {
    let database = read_plain(&with_meta("<Generator>Example</Generator>"));
    assert_eq!(database.meta.generator, Some("Example".into()));
    assert_eq!(meta_of(&write(&database)), "");
}

#[test]
fn header_hash_belongs_to_the_file_and_is_not_written() {
    let database = read_plain(&with_meta("<HeaderHash>AAAA</HeaderHash>"));
    assert_eq!(meta_of(&write(&database)), "");
}

#[test]
fn names_and_description_of_the_database() {
    there_and_back(
        &with_meta(&format!(
            "<Color>#1A2B3C</Color>\
             <DefaultUserNameChanged>{}</DefaultUserNameChanged>\
             <DefaultUserName>user@example.org</DefaultUserName>\
             <DatabaseDescriptionChanged>{}</DatabaseDescriptionChanged>\
             <DatabaseDescription>Two\nlines</DatabaseDescription>\
             <DatabaseNameChanged>{}</DatabaseNameChanged>\
             <DatabaseName>Exämple &amp; more</DatabaseName>\
             <SettingsChanged>{}</SettingsChanged>",
            TIMES[3], TIMES[2], TIMES[1], TIMES[0]
        )),
        |database| {
            let meta = &database.meta;
            assert_eq!(meta.settings_changed.get(), time(0));
            assert_eq!(meta.name, Some("Exämple & more".into()));
            assert_eq!(meta.name_changed.get(), time(1));
            assert_eq!(meta.description, Some("Two\nlines".into()));
            assert_eq!(meta.description_changed.get(), time(2));
            assert_eq!(meta.default_user_name, Some("user@example.org".into()));
            assert_eq!(meta.default_user_name_changed.get(), time(3));
            let colour = meta.colour.as_ref().unwrap();
            assert_eq!(colour.rgb(), Some([0x1A, 0x2B, 0x3C]));
        },
        meta_of,
        &format!(
            "<SettingsChanged>{}</SettingsChanged>\
             <DatabaseName>Exämple &amp; more</DatabaseName>\
             <DatabaseNameChanged>{}</DatabaseNameChanged>\
             <DatabaseDescription>Two\nlines</DatabaseDescription>\
             <DatabaseDescriptionChanged>{}</DatabaseDescriptionChanged>\
             <DefaultUserName>user@example.org</DefaultUserName>\
             <DefaultUserNameChanged>{}</DefaultUserNameChanged>\
             <Color>#1A2B3C</Color>",
            TIMES[0], TIMES[1], TIMES[2], TIMES[3]
        ),
    );
}

#[test]
fn rules_for_the_master_key_and_the_history() {
    there_and_back(
        &with_meta(&format!(
            "<HistoryMaxSize>-1</HistoryMaxSize>\
             <HistoryMaxItems>15</HistoryMaxItems>\
             <MasterKeyChangeForceOnce>True</MasterKeyChangeForceOnce>\
             <MasterKeyChangeForce>-1</MasterKeyChangeForce>\
             <MasterKeyChangeRec>182</MasterKeyChangeRec>\
             <MasterKeyChanged>{}</MasterKeyChanged>\
             <MaintenanceHistoryDays>123</MaintenanceHistoryDays>",
            TIMES[0]
        )),
        |database| {
            let meta = &database.meta;
            assert_eq!(meta.maintenance_history_days(), 123);
            assert_eq!(meta.master_key_changed.get(), time(0));
            assert_eq!(meta.master_key_change_recommended_after(), Some(182));
            assert_eq!(meta.master_key_change_forced_after(), None);
            assert!(meta.is_master_key_change_forced_once());
            assert_eq!(meta.history_max_items(), Some(15));
            assert_eq!(meta.history_max_size(), None);
        },
        meta_of,
        &format!(
            "<MaintenanceHistoryDays>123</MaintenanceHistoryDays>\
             <MasterKeyChanged>{}</MasterKeyChanged>\
             <MasterKeyChangeRec>182</MasterKeyChangeRec>\
             <MasterKeyChangeForce>-1</MasterKeyChangeForce>\
             <MasterKeyChangeForceOnce>True</MasterKeyChangeForceOnce>\
             <HistoryMaxItems>15</HistoryMaxItems>\
             <HistoryMaxSize>-1</HistoryMaxSize>",
            TIMES[0]
        ),
    );
}

#[test]
fn groups_with_a_task() {
    there_and_back(
        &with_meta(&format!(
            "<LastTopVisibleGroup>{INNER}</LastTopVisibleGroup>\
             <LastSelectedGroup>{TOP}</LastSelectedGroup>\
             <EntryTemplatesGroupChanged>{}</EntryTemplatesGroupChanged>\
             <EntryTemplatesGroup>{OTHER}</EntryTemplatesGroup>\
             <RecycleBinChanged>{}</RecycleBinChanged>\
             <RecycleBinUUID>{INNER}</RecycleBinUUID>\
             <RecycleBinEnabled>False</RecycleBinEnabled>",
            TIMES[1], TIMES[0]
        )),
        |database| {
            let meta = &database.meta;
            assert!(!meta.is_recycle_bin_enabled());
            assert_eq!(meta.recycle_bin(), uuid(b"inner-group----1"));
            assert_eq!(meta.recycle_bin_changed.get(), time(0));
            assert_eq!(meta.entry_templates_group(), uuid(b"other-object---1"));
            assert_eq!(meta.entry_templates_group_changed.get(), time(1));
            assert_eq!(meta.last_selected_group.get(), uuid(b"top-group------1"));
            assert_eq!(meta.last_top_visible_group.get(), uuid(b"inner-group----1"));
        },
        meta_of,
        &format!(
            "<RecycleBinEnabled>False</RecycleBinEnabled>\
             <RecycleBinUUID>{INNER}</RecycleBinUUID>\
             <RecycleBinChanged>{}</RecycleBinChanged>\
             <EntryTemplatesGroup>{OTHER}</EntryTemplatesGroup>\
             <EntryTemplatesGroupChanged>{}</EntryTemplatesGroupChanged>\
             <LastSelectedGroup>{TOP}</LastSelectedGroup>\
             <LastTopVisibleGroup>{INNER}</LastTopVisibleGroup>",
            TIMES[0], TIMES[1]
        ),
    );
}

#[test]
fn protection_of_the_standard_fields() {
    there_and_back(
        &with_meta(
            "<MemoryProtection><ProtectNotes>True</ProtectNotes>\
             <ProtectURL>True</ProtectURL><ProtectPassword>False</ProtectPassword>\
             <ProtectUserName>True</ProtectUserName><ProtectTitle>True</ProtectTitle>\
             </MemoryProtection>",
        ),
        |database| {
            let settings = database.meta.memory_protection.as_ref().unwrap();
            assert_eq!(settings.title.get(), Some(true));
            assert_eq!(settings.user_name.get(), Some(true));
            assert_eq!(settings.password.get(), Some(false));
            assert_eq!(settings.url.get(), Some(true));
            assert_eq!(settings.notes.get(), Some(true));
        },
        meta_of,
        "<MemoryProtection><ProtectTitle>True</ProtectTitle>\
         <ProtectUserName>True</ProtectUserName><ProtectPassword>False</ProtectPassword>\
         <ProtectURL>True</ProtectURL><ProtectNotes>True</ProtectNotes></MemoryProtection>",
    );
}

#[test]
fn custom_icons() {
    there_and_back(
        &with_meta(&format!(
            "<CustomIcons><Icon><LastModificationTime>{}</LastModificationTime>\
             <Name>Example</Name><Data>aW1hZ2U=</Data><UUID>{OTHER}</UUID></Icon>\
             <Icon><UUID>{INNER}</UUID><Data></Data></Icon></CustomIcons>",
            TIMES[0]
        )),
        |database| {
            let icons = &database.meta.custom_icons.as_ref().unwrap().icons;
            assert_eq!(icons.len(), 2);
            assert_eq!(icons[0].uuid, uuid(b"other-object---1"));
            assert_eq!(icons[0].data.known().unwrap().expose(), b"image");
            assert_eq!(icons[0].name, Some("Example".into()));
            assert_eq!(icons[0].last_modified.get(), time(0));
            assert_eq!(icons[1].uuid, uuid(b"inner-group----1"));
            assert!(icons[1].data.known().unwrap().is_empty());
            assert_eq!(icons[1].name, None);
            assert!(icons[1].last_modified.is_absent());
        },
        meta_of,
        &format!(
            "<CustomIcons><Icon><UUID>{OTHER}</UUID><Data>aW1hZ2U=</Data><Name>Example</Name>\
             <LastModificationTime>{}</LastModificationTime></Icon>\
             <Icon><UUID>{INNER}</UUID><Data></Data></Icon></CustomIcons>",
            TIMES[0]
        ),
    );
}

#[test]
fn custom_data_of_the_database() {
    there_and_back(
        &with_meta(&format!(
            "<CustomData><Item><LastModificationTime>{}</LastModificationTime>\
             <Value>one</Value><Key>Example.One</Key></Item>\
             <Item><Key>Example.Two</Key><Value></Value></Item></CustomData>",
            TIMES[0]
        )),
        |database| {
            let data = database.meta.custom_data.as_ref().unwrap();
            assert_eq!(data.get("Example.One"), Some(&"one".into()));
            assert_eq!(data.items[0].last_modified.get(), time(0));
            assert_eq!(data.get("Example.Two"), Some(&"".into()));
            assert!(data.items[1].last_modified.is_absent());
        },
        meta_of,
        &format!(
            "<CustomData><Item><Key>Example.One</Key><Value>one</Value>\
             <LastModificationTime>{}</LastModificationTime></Item>\
             <Item><Key>Example.Two</Key><Value></Value></Item></CustomData>",
            TIMES[0]
        ),
    );
}

/// The list of KDBX 3.1 with its three attributes. It is read; written are
/// the contents that an attachment refers to, outside of the document.
#[test]
fn list_of_attachments_in_the_document() {
    let packed = crate::forge::gzip(b"packed content");
    let packed = {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD.encode(packed)
    };
    let document = format!(
        "<KeePassFile><Meta><Binaries>\
         <Binary ID=\"7\" Protected=\"True\">[[protected content]]</Binary>\
         <Binary Compressed=\"True\" ID=\"0\">{packed}</Binary>\
         <Binary ID=\"3\" Compressed=\"False\" Protected=\"False\">cGxhaW4=</Binary>\
         </Binaries></Meta><Root><Group><UUID>{TOP}</UUID><Entry><UUID>{ENTRY}</UUID>\
         <Binary><Value Ref=\"0\" /><Key>a</Key></Binary>\
         <Binary><Key>b</Key><Value Ref=\"3\"></Value></Binary>\
         <Binary><Key>c</Key><Value Ref=\"7\"/></Binary></Entry></Group></Root></KeePassFile>"
    );
    let database = read_plain(&document);
    let files = &only_entry(&database).current.attachments;
    let expected: Vec<(&str, Attachment)> = vec![
        ("a", content("packed content", false)),
        ("b", content("plain", false)),
        ("c", content("protected content", true)),
    ];
    let found: Vec<(&str, Attachment)> = files
        .iter()
        .map(|file| (file.name.expose(), file.content.clone()))
        .collect();
    assert_eq!(found, expected);

    let (written, attachments) = write_with(&database);
    let expected: Vec<Attachment> = expected.into_iter().map(|(_, content)| content).collect();
    assert_eq!(attachments, expected);
    assert_eq!(meta_of(&written), "");
    assert_eq!(
        entry_of(&written),
        "<Binary><Key>a</Key><Value Ref=\"0\"></Value></Binary>\
         <Binary><Key>b</Key><Value Ref=\"1\"></Value></Binary>\
         <Binary><Key>c</Key><Value Ref=\"2\"></Value></Binary>"
    );
}

/// An attachment without a number has its content in itself.
#[test]
fn attachments_with_a_number_and_without() {
    let document = with_entry(
        "<Binary><Key>number</Key><Value Ref=\"1\"/></Binary>\
         <Binary><Key>own</Key><Value>b3du</Value></Binary>\
         <Binary><Key>own, protected</Key><Value Protected=\"True\">[[own]]</Value></Binary>\
         <Binary><Key>again</Key><Value Ref=\"1\"/></Binary>",
    );
    let contents = [content("not used", false), content("used", true)];
    let (database, remarks) = read_with(&document, &contents).unwrap();
    assert_eq!(remarks.unused_attachments, 1);
    let entry = &only_entry(&database).current;
    let of = |name: &str| entry.attachment(name).unwrap().content.clone();
    assert_eq!(of("number"), contents[1]);
    assert!(of("number").shares_content_with(&of("again")));
    assert_eq!(of("own"), content("own", false));
    assert_eq!(of("own, protected"), content("own", true));

    let (written, attachments) = write_with(&database);
    assert_eq!(
        attachments,
        [
            content("used", true),
            content("own", false),
            content("own", true)
        ]
    );
    assert_eq!(
        entry_of(&written),
        "<Binary><Key>number</Key><Value Ref=\"0\"></Value></Binary>\
         <Binary><Key>own</Key><Value Ref=\"1\"></Value></Binary>\
         <Binary><Key>own, protected</Key><Value Ref=\"2\"></Value></Binary>\
         <Binary><Key>again</Key><Value Ref=\"0\"></Value></Binary>"
    );
}

#[test]
fn all_values_of_a_group() {
    const GROUP: &str = "<Name>Internet</Name><Notes>Some notes</Notes><IconID>1</IconID>";
    let icon = format!(
        "<CustomIcons><Icon><UUID>{OTHER}</UUID><Data>aW1hZ2U=</Data></Icon></CustomIcons>"
    );
    let group = format!(
        "<Group><Tags>b;a</Tags><PreviousParentGroup>{OTHER}</PreviousParentGroup>\
         <LastTopVisibleEntry>{ENTRY}</LastTopVisibleEntry>\
         <EnableSearching>False</EnableSearching><EnableAutoType>true</EnableAutoType>\
         <DefaultAutoTypeSequence>{{PASSWORD}}</DefaultAutoTypeSequence>\
         <IsExpanded>False</IsExpanded><CustomIconUUID>{OTHER}</CustomIconUUID>\
         {GROUP}<UUID>{INNER}</UUID></Group>"
    );
    let document = with_top(&group).replace("<Meta></Meta>", &format!("<Meta>{icon}</Meta>"));
    there_and_back(
        &document,
        |database| {
            let group = inner_group(database);
            assert_eq!(group.uuid, Uuid::from_bytes(*b"inner-group----1"));
            assert_eq!(group.name(), "Internet");
            assert_eq!(group.notes, Some("Some notes".into()));
            assert_eq!(group.icon(), 1);
            assert_eq!(group.custom_icon(), uuid(b"other-object---1"));
            assert!(!group.is_expanded());
            assert_eq!(group.default_auto_type_sequence, Some("{PASSWORD}".into()));
            assert_eq!(group.auto_type_enabled.get(), Some(Inheritable::Yes));
            assert_eq!(group.searching_enabled.get(), Some(Inheritable::No));
            assert_eq!(
                group.last_top_visible_entry.get(),
                uuid(b"entry----------1")
            );
            assert_eq!(group.previous_parent(), uuid(b"other-object---1"));
            assert_eq!(group.tags().unwrap(), ["b", "a"]);
        },
        group_of,
        &format!(
            "{GROUP}<CustomIconUUID>{OTHER}</CustomIconUUID><IsExpanded>False</IsExpanded>\
             <DefaultAutoTypeSequence>{{PASSWORD}}</DefaultAutoTypeSequence>\
             <EnableAutoType>True</EnableAutoType><EnableSearching>False</EnableSearching>\
             <LastTopVisibleEntry>{ENTRY}</LastTopVisibleEntry>\
             <PreviousParentGroup>{OTHER}</PreviousParentGroup><Tags>b;a</Tags>"
        ),
    );
}

#[test]
fn times_of_groups_and_entries() {
    let written = format!(
        "<Times><CreationTime>{}</CreationTime>\
         <LastModificationTime>{}</LastModificationTime><LastAccessTime>{}</LastAccessTime>\
         <ExpiryTime>{}</ExpiryTime><Expires>True</Expires><UsageCount>42</UsageCount>\
         <LocationChanged>{}</LocationChanged></Times>",
        TIMES[0], TIMES[1], TIMES[2], TIMES[3], TIMES[4]
    );
    // The form of KDBX 3.1 and of exports, and another order.
    let read = "<Times><LocationChanged>2024-01-02T03:04:09Z</LocationChanged>\
         <UsageCount>42</UsageCount><Expires>True</Expires>\
         <ExpiryTime>2024-01-02T03:04:08Z</ExpiryTime>\
         <LastAccessTime>2024-01-02T03:04:07Z</LastAccessTime>\
         <LastModificationTime>2024-01-02T03:04:06Z</LastModificationTime>\
         <CreationTime>2024-01-02T03:04:05Z</CreationTime></Times>";
    let check = |times: &keemesh_core::model::Times| {
        assert_eq!(times.created.get(), time(0));
        assert_eq!(times.last_modified.get(), time(1));
        assert_eq!(times.last_accessed.get(), time(2));
        assert_eq!(times.expiry.get(), time(3));
        assert!(times.expires());
        assert_eq!(times.usage_count.get(), Some(42));
        assert_eq!(times.location_changed.get(), time(4));
    };
    for read in [read, &written] {
        there_and_back(
            &with_group(read),
            |database| check(inner_group(database).times.as_ref().unwrap()),
            group_of,
            &written,
        );
        there_and_back(
            &with_entry(read),
            |database| check(only_entry(database).current.times.as_ref().unwrap()),
            entry_of,
            &written,
        );
    }
}

/// Entries stand in front of the groups, whatever the order was.
#[test]
fn entries_and_groups_in_a_group() {
    let group = |uuid: &str, content: &str| format!("<Group><UUID>{uuid}</UUID>{content}</Group>");
    let entry = |uuid: &str| format!("<Entry><UUID>{uuid}</UUID></Entry>");
    let deep = group("AQEBAQEBAQEBAQEBAQEBAQ==", &entry(OTHER));
    there_and_back(
        &with_top(&format!(
            "{}{}{}",
            group(INNER, &deep),
            entry(ENTRY),
            group("AgICAgICAgICAgICAgICAg==", "")
        )),
        |database| {
            assert_eq!(database.groups().count(), 4);
            assert_eq!(database.root.entries.len(), 1);
            assert_eq!(database.root.groups.len(), 2);
            let deep = &database.root.groups[0].groups[0];
            assert_eq!(
                deep.entries[0].uuid(),
                Uuid::from_bytes(*b"other-object---1")
            );
        },
        top_of,
        &format!(
            "{}{}{}",
            entry(ENTRY),
            group(INNER, &deep),
            group("AgICAgICAgICAgICAgICAg==", "")
        ),
    );
}

#[test]
fn custom_data_of_groups_and_entries() {
    let data = "<CustomData><Item><Key>Example</Key><Value>value</Value></Item></CustomData>";
    there_and_back(
        &with_group(data),
        |database| {
            let data = inner_group(database).custom_data.as_ref().unwrap();
            assert_eq!(data.get("Example"), Some(&"value".into()));
        },
        group_of,
        data,
    );
    there_and_back(
        &with_entry(data),
        |database| {
            let data = only_entry(database).current.custom_data.as_ref().unwrap();
            assert_eq!(data.get("Example"), Some(&"value".into()));
        },
        entry_of,
        data,
    );
}

#[test]
fn all_values_of_an_entry() {
    let icon = format!(
        "<Meta><CustomIcons><Icon><UUID>{OTHER}</UUID><Data>aW1hZ2U=</Data></Icon>\
         </CustomIcons></Meta>"
    );
    let document = with_top(&format!(
        "<Entry><PreviousParentGroup>{INNER}</PreviousParentGroup><Tags>bank;money</Tags>\
         <QualityCheck>False</QualityCheck><OverrideURL>cmd://example</OverrideURL>\
         <BackgroundColor>#00FF7F</BackgroundColor><ForegroundColor></ForegroundColor>\
         <CustomIconUUID>{OTHER}</CustomIconUUID><IconID>12</IconID>\
         <UUID>{ENTRY}</UUID></Entry>"
    ));
    there_and_back(
        &document.replace("<Meta></Meta>", &icon),
        |database| {
            let entry = &only_entry(database).current;
            assert_eq!(entry.uuid, Uuid::from_bytes(*b"entry----------1"));
            assert_eq!(entry.icon(), 12);
            assert_eq!(entry.custom_icon(), uuid(b"other-object---1"));
            assert_eq!(entry.foreground.as_ref().unwrap().rgb(), None);
            let background = entry.background.as_ref().unwrap();
            assert_eq!(background.rgb(), Some([0, 0xFF, 0x7F]));
            assert_eq!(entry.override_url, Some("cmd://example".into()));
            assert!(!entry.is_quality_checked());
            assert_eq!(entry.tags().unwrap(), ["bank", "money"]);
            assert_eq!(entry.previous_parent(), uuid(b"inner-group----1"));
        },
        entry_of,
        &format!(
            "<IconID>12</IconID><CustomIconUUID>{OTHER}</CustomIconUUID>\
             <ForegroundColor></ForegroundColor><BackgroundColor>#00FF7F</BackgroundColor>\
             <OverrideURL>cmd://example</OverrideURL><QualityCheck>False</QualityCheck>\
             <Tags>bank;money</Tags><PreviousParentGroup>{INNER}</PreviousParentGroup>"
        ),
    );
}

#[test]
fn fields_of_an_entry() {
    there_and_back(
        &with_entry(
            "<String><Value Protected=\"True\">[[first ü &<>]]</Value><Key>Password</Key></String>\
             <String><Key>Title</Key><Value Protected=\"False\"> Title </Value></String>\
             <String><Key>PIN</Key><Value Protected=\"True\">[[0000]]</Value></String>\
             <String><Key>Empty</Key><Value Protected=\"True\">[[]]</Value></String>\
             <String><Key>Number</Key><Value/></String>",
        ),
        |database| {
            let entry = &only_entry(database).current;
            let fields: Vec<(&str, &str, bool)> = entry
                .fields
                .iter()
                .map(|field| (field.name.expose(), field.value.expose(), field.protected))
                .collect();
            assert_eq!(
                fields,
                [
                    ("Password", "first ü &<>", true),
                    ("Title", " Title ", false),
                    ("PIN", "0000", true),
                    ("Empty", "", true),
                    ("Number", "", false),
                ]
            );
        },
        entry_of,
        "<String><Key>Password</Key><Value Protected=\"True\">[[first ü &<>]]</Value></String>\
         <String><Key>Title</Key><Value> Title </Value></String>\
         <String><Key>PIN</Key><Value Protected=\"True\">[[0000]]</Value></String>\
         <String><Key>Empty</Key><Value Protected=\"True\">[[]]</Value></String>\
         <String><Key>Number</Key><Value></Value></String>",
    );
}

/// The mark for documents outside a file: the value is readable, and in a
/// file it becomes a protected one.
#[test]
fn values_of_an_export_become_protected() {
    let database = read_plain(&with_entry(
        "<String><Key>PIN</Key><Value ProtectInMemory=\"True\">0000</Value></String>\
         <String><Key>Number</Key><Value ProtectInMemory=\"False\">1</Value></String>",
    ));
    let entry = &only_entry(&database).current;
    assert_eq!(entry.text("PIN"), "0000");
    assert!(entry.field("PIN").unwrap().protected);
    assert!(!entry.field("Number").unwrap().protected);
    assert_eq!(
        entry_of(&write(&database)),
        "<String><Key>PIN</Key><Value Protected=\"True\">[[0000]]</Value></String>\
         <String><Key>Number</Key><Value>1</Value></String>"
    );
}

#[test]
fn auto_type() {
    there_and_back(
        &with_entry(
            "<AutoType>\
             <Association><KeystrokeSequence>{PASSWORD}</KeystrokeSequence>\
             <Window>Example - *</Window></Association>\
             <DefaultSequence>{USERNAME}</DefaultSequence>\
             <Association><Window>*</Window><KeystrokeSequence></KeystrokeSequence></Association>\
             <DataTransferObfuscation>1</DataTransferObfuscation>\
             <Enabled>False</Enabled></AutoType>",
        ),
        |database| {
            let auto_type = only_entry(database).current.auto_type.as_ref().unwrap();
            assert!(!auto_type.is_enabled());
            assert_eq!(auto_type.obfuscation(), 1);
            assert_eq!(auto_type.default_sequence, Some("{USERNAME}".into()));
            let associations = &auto_type.associations;
            assert_eq!(associations.len(), 2);
            assert_eq!(associations[0].window, Some("Example - *".into()));
            assert_eq!(associations[0].sequence, Some("{PASSWORD}".into()));
            assert_eq!(associations[1].window, Some("*".into()));
            assert_eq!(associations[1].sequence, Some("".into()));
        },
        entry_of,
        "<AutoType><Enabled>False</Enabled>\
         <DataTransferObfuscation>1</DataTransferObfuscation>\
         <DefaultSequence>{USERNAME}</DefaultSequence>\
         <Association><Window>Example - *</Window>\
         <KeystrokeSequence>{PASSWORD}</KeystrokeSequence></Association>\
         <Association><Window>*</Window><KeystrokeSequence></KeystrokeSequence></Association>\
         </AutoType>",
    );
}

#[test]
fn history_of_an_entry() {
    let title = |title: &str| format!("<String><Key>Title</Key><Value>{title}</Value></String>");
    let version = |content: &str| format!("<Entry><UUID>{ENTRY}</UUID>{content}</Entry>");
    let history = format!(
        "<History>{}{}</History>",
        version(&title("first")),
        version(&title("second"))
    );
    there_and_back(
        &with_entry(&format!("{history}{}", title("now"))),
        |database| {
            let entry = only_entry(database);
            let titles: Vec<&str> = entry.versions().map(|version| version.title()).collect();
            assert_eq!(titles, ["now", "first", "second"]);
            assert_eq!(entry.earlier_versions()[1].uuid, entry.uuid());
        },
        entry_of,
        &format!("{}{history}", title("now")),
    );
    // An empty list is something else than none.
    there_and_back(
        &with_entry("<History></History>"),
        |database| assert!(only_entry(database).history.is_some()),
        entry_of,
        "<History></History>",
    );
}

#[test]
fn deleted_objects() {
    let deleted = format!(
        "<DeletedObjects><DeletedObject><UUID>{OTHER}</UUID>\
         <DeletionTime>{}</DeletionTime></DeletedObject>\
         <DeletedObject><UUID>{INNER}</UUID><DeletionTime>{}</DeletionTime></DeletedObject>\
         </DeletedObjects>",
        TIMES[0], TIMES[1]
    );
    let top = format!("<Group><UUID>{TOP}</UUID></Group>");
    // The list stands in front of the tree here.
    there_and_back(
        &format!("<KeePassFile><Meta/><Root>{deleted}{top}</Root></KeePassFile>"),
        |database| {
            let objects = &database.deleted_objects.as_ref().unwrap().objects;
            assert_eq!(objects.len(), 2);
            assert_eq!(objects[0].uuid, Uuid::from_bytes(*b"other-object---1"));
            assert_eq!(objects[0].deleted.get(), time(0));
            assert_eq!(objects[1].deleted.get(), time(1));
        },
        |document| crate::doc::between(document, "<Root>", "</Root>"),
        &format!("{top}{deleted}"),
    );
}
