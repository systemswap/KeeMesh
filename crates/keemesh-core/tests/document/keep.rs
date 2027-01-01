//! Nothing that a file contains is lost or replaced without a word
//! (KDBX-04, KDBX-05): unknown content, values nobody can read, repeated
//! names, marks, and characters that XML cannot hold.

use keemesh_core::{
    kdbx::{FormatVersion, Limits},
    model::{Database, Inheritable, MemoryProtection, Time, Uuid, Value},
    names,
    xml::{self, Remarks},
};

use crate::doc::{
    ENTRY, INNER, OTHER, TOP, ZERO, content, entry_of, group_of, inner_group, meta_of, only_entry,
    read, read_plain, read_with, top_of, with_entry, with_group, with_meta, with_top, write,
    write_with,
};

const TIME: &str = "JXQl3Q4AAAA=";

/// The remarks with one or more numbers.
fn remarks(change: impl Fn(&mut Remarks)) -> Remarks {
    let mut remarks = Remarks::default();
    change(&mut remarks);
    remarks
}

/// All objects of a document. `element` gives the content of each: it gets the
/// name, the known part and the number of the object.
pub(crate) fn everywhere(object: impl Fn(&str, &str) -> String) -> String {
    let data = || {
        object(
            "CustomData",
            &object("Item", "<Key>k</Key><Value>v</Value>"),
        )
    };
    let times = || object("Times", "<UsageCount>1</UsageCount>");
    let meta = object(
        "Meta",
        &format!(
            "<Generator>KeeMesh</Generator>{}{}{}",
            object("MemoryProtection", "<ProtectTitle>False</ProtectTitle>"),
            object(
                "CustomIcons",
                &object("Icon", &format!("<UUID>{OTHER}</UUID><Data></Data>"))
            ),
            data()
        ),
    );
    let version = |inner: &str| {
        object(
            "Entry",
            &format!(
                "<UUID>{ENTRY}</UUID>{}{}{}{}{}{inner}",
                times(),
                object("String", "<Key>Title</Key><Value>t</Value>"),
                object("Binary", "<Key>file</Key><Value Ref=\"0\"></Value>"),
                object(
                    "AutoType",
                    &format!(
                        "<Enabled>True</Enabled>{}",
                        object(
                            "Association",
                            "<Window>w</Window><KeystrokeSequence>k</KeystrokeSequence>"
                        )
                    )
                ),
                data()
            ),
        )
    };
    let entry = version(&object("History", &version("")));
    let inner = object("Group", &format!("<UUID>{INNER}</UUID>{}", times()));
    let top = object(
        "Group",
        &format!("<UUID>{TOP}</UUID>{}{}{entry}{inner}", times(), data()),
    );
    let deleted = object(
        "DeletedObjects",
        &object(
            "DeletedObject",
            &format!("<UUID>{OTHER}</UUID><DeletionTime>{TIME}</DeletionTime>"),
        ),
    );
    object(
        "KeePassFile",
        &format!("{meta}{}", object("Root", &format!("{top}{deleted}"))),
    )
}

/// The names of all kinds of objects, for the test below to be complete.
const OBJECTS: [&str; 18] = [
    "KeePassFile",
    "Meta",
    "MemoryProtection",
    "CustomIcons",
    "Icon",
    "CustomData",
    "Item",
    "Root",
    "Group",
    "Entry",
    "Times",
    "String",
    "Binary",
    "AutoType",
    "Association",
    "History",
    "DeletedObjects",
    "DeletedObject",
];

/// Unknown elements and attributes at every object, protected values in them,
/// and known values that are protected although the format does not ask for
/// it. The first word of the document that is read wrongly makes all
/// protected values behind it wrong, so this also proves that every one of
/// them is decrypted in its turn.
#[test]
fn unknown_content_stays_at_every_object() {
    let number = std::cell::Cell::new(0);
    let seen = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let unknown = |name: &str| {
        seen.borrow_mut().insert(name.to_owned());
        number.set(number.get() + 1);
        let n = number.get();
        format!(
            "<New{n} b=\"&quot;&lt;&#xA;{n}\">text &amp; <Deep><Secret c=\"1\" Protected=\"True\">\
             [[secret {n} ä]]</Secret>\n  <Group></Group></Deep>&#xD;\n</New{n}>\
             <Other{n} Protected=\"True\">[[]]</Other{n}>"
        )
    };
    let behind =
        everywhere(|name, known| format!("<{name} a=\"value\">{known}{}</{name}>", unknown(name)));
    let expected: std::collections::BTreeSet<String> = OBJECTS.map(str::to_owned).into();
    assert_eq!(*seen.borrow(), expected);
    let contents = [content("file", false)];

    let (database, found) = read_with(&behind, &contents).unwrap();
    // One attribute and two elements at each object.
    assert_eq!(found, remarks(|all| all.unknown_content = 3 * number.get()));
    let (written, attachments) = write_with(&database);
    let declaration = "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>";
    assert_eq!(written, format!("{declaration}{behind}"));
    assert_eq!(attachments, contents);

    // In front of what is known, the unknown content means the same. The
    // numbers are given in the same order, so the documents are equal.
    number.set(0);
    let in_front = everywhere(|name, known| {
        format!(
            "<{name} a=\"value\">\n\t{}\n{known}</{name}>",
            unknown(name)
        )
    });
    let (again, found) = read_with(&in_front, &contents).unwrap();
    assert_eq!(found, remarks(|all| all.unknown_content = 3 * number.get()));
    assert_eq!(again, database);
}

/// Attributes that the format does not know stay with their value, and a
/// known value that was encrypted is encrypted again.
#[test]
fn attributes_of_single_values_stay() {
    let group = "<Name x=\"1\" Protected=\"True\">[[secret name]]</Name>\
                 <Notes y=\"2\" z=\"\">notes</Notes>\
                 <IconID Protected=\"True\">[[7]]</IconID>\
                 <CustomIconUUID w=\"3\">AAAAAAAAAAAAAAAAAAAAAA==</CustomIconUUID>";
    let (database, found) = read(&with_group(group)).unwrap();
    assert_eq!(found, remarks(|all| all.unknown_content = 4));
    assert_eq!(inner_group(&database).name(), "secret name");
    assert_eq!(inner_group(&database).icon(), 7);
    assert_eq!(inner_group(&database).custom_icon(), None);
    let written = write(&database);
    let expected = "<Name x=\"1\" Protected=\"True\">[[secret name]]</Name>\
                    <Notes y=\"2\" z=\"\">notes</Notes>\
                    <IconID Protected=\"True\">[[7]]</IconID>\
                    <CustomIconUUID w=\"3\">AAAAAAAAAAAAAAAAAAAAAA==</CustomIconUUID>";
    assert_eq!(group_of(&written), expected);

    let entry = "<String><Key Protected=\"True\">[[PIN]]</Key>\
                 <Value a=\"1\" Protected=\"True\">[[0000]]</Value></String>\
                 <Binary><Key>file</Key><Value b=\"2\" Ref=\"0\"></Value></Binary>";
    let contents = [content("file", true)];
    let (database, found) = read_with(&with_entry(entry), &contents).unwrap();
    assert_eq!(found, remarks(|all| all.unknown_content = 2));
    let (written, _) = write_with(&database);
    assert_eq!(entry_of(&written), entry);
}

/// What is in an element that stands twice is put together. A tag with two
/// attributes of the same name is no XML, and nobody could open the file: the
/// last value counts, as for elements.
#[test]
fn attributes_of_repeated_elements_have_one_value() {
    type Around<'a> = &'a dyn Fn(&str) -> String;
    let twice =
        |name: &str| format!("<{name} a=\"1\" b=\"2\"></{name}><{name} c=\"3\" a=\"4\"></{name}>");
    let in_root = |content: &str| with_top("").replace("</Root>", &format!("{content}</Root>"));
    let places: [(Around<'_>, &[&str]); 4] = [
        (
            &with_meta,
            &["MemoryProtection", "CustomIcons", "CustomData"],
        ),
        (&in_root, &["DeletedObjects"]),
        (&with_group, &["Times", "CustomData"]),
        (&with_entry, &["Times", "AutoType", "CustomData", "History"]),
    ];
    for (document, names) in places {
        for name in names {
            let (database, found) = read(&document(&twice(name))).unwrap();
            // The element, and its attribute.
            assert_eq!(found.repeated_elements, 2, "{name}");
            let written = write(&database);
            let tag = format!("<{name} a=\"4\" b=\"2\" c=\"3\">");
            assert!(written.contains(&tag), "{written}");
            assert_eq!(write(&read(&written).unwrap().0), written);
        }
    }
    // Many, in another way.
    let many: String = (100..200).map(|n| format!(" a{n}=\"1\"")).collect();
    let document = with_group(&format!("<Times{many}></Times><Times{many}></Times>"));
    let written = write(&read(&document).unwrap().0);
    assert!(written.contains(&format!("<Times{many}>")), "{written}");
}

/// Text between elements means nothing, and nobody writes it. It is kept all
/// the same, behind the known elements.
#[test]
fn stray_text_stays() {
    let (database, found) =
        read(&with_group("one<Name>n</Name>\r\n<Notes>m</Notes> &lt;two")).unwrap();
    assert_eq!(found, remarks(|all| all.unknown_content = 2));
    let written = write(&database);
    assert_eq!(
        group_of(&written),
        "<Name>n</Name><Notes>m</Notes>one &lt;two"
    );
    let (again, _) = read(&written).unwrap();
    assert_eq!(write(&again), written);
}

/// An earlier version has no history in the format.
#[test]
fn a_history_in_the_history_stays() {
    let deep = format!(
        "<History><Entry><UUID>{ENTRY}</UUID><History><Entry></Entry></History></Entry></History>"
    );
    let (database, found) = read(&with_entry(&deep)).unwrap();
    assert_eq!(found, remarks(|all| all.unknown_content = 1));
    assert_eq!(only_entry(&database).earlier_versions().len(), 1);
    assert_eq!(entry_of(&write(&database)), deep);
}

/// A value that nobody can read counts as absent, and its text stays.
#[test]
fn unreadable_values_are_shown_as_absent_and_stay() {
    let meta = format!(
        "<SettingsChanged>yesterday</SettingsChanged>\
         <DatabaseNameChanged>AAAAAAAA</DatabaseNameChanged>\
         <DatabaseDescriptionChanged>{TIME}{TIME}</DatabaseDescriptionChanged>\
         <DefaultUserNameChanged></DefaultUserNameChanged>\
         <MaintenanceHistoryDays>-5</MaintenanceHistoryDays>\
         <MasterKeyChanged>2024-13-01T00:00:00Z</MasterKeyChanged>\
         <MasterKeyChangeRec>often</MasterKeyChangeRec>\
         <MasterKeyChangeForce>1.5</MasterKeyChangeForce>\
         <MasterKeyChangeForceOnce>true</MasterKeyChangeForceOnce>\
         <MemoryProtection><ProtectPassword>no</ProtectPassword></MemoryProtection>\
         <CustomIcons><Icon><UUID>{OTHER}</UUID><Data>?</Data>\
         <LastModificationTime> </LastModificationTime></Icon></CustomIcons>\
         <RecycleBinEnabled>false</RecycleBinEnabled>\
         <RecycleBinUUID>AAAA</RecycleBinUUID>\
         <HistoryMaxItems>all</HistoryMaxItems>\
         <HistoryMaxSize>99999999999999999999</HistoryMaxSize>"
    );
    let (database, found) = read(&with_meta(&meta)).unwrap();
    assert_eq!(found, remarks(|all| all.unreadable_values = 16));
    let values = &database.meta;
    assert_eq!(values.settings_changed.get(), None);
    assert_eq!(
        values.settings_changed,
        Value::Unreadable("yesterday".into())
    );
    assert_eq!(values.maintenance_history_days(), 365);
    assert_eq!(values.master_key_change_recommended_after(), None);
    assert!(!values.is_master_key_change_forced_once());
    assert!(values.protects("Password"));
    assert!(values.is_recycle_bin_enabled());
    assert_eq!(values.recycle_bin(), None);
    assert_eq!(values.history_max_items(), None);
    assert_eq!(values.history_max_size(), None);
    let written = write(&database);
    // The same text; white space is written so that all programs see it.
    assert_eq!(meta_of(&written), meta.replace("> <", "><![CDATA[ ]]><"));
    assert_eq!(read(&written).unwrap().0.meta, {
        let mut meta = database.meta.clone();
        meta.generator = Some("KeeMesh".into());
        meta
    });

    let group = "<IconID>-1</IconID><CustomIconUUID>AAAA</CustomIconUUID>\
                 <Times><LastModificationTime>now &amp; then</LastModificationTime>\
                 <Expires>yes</Expires><UsageCount>-1</UsageCount></Times>\
                 <IsExpanded>1</IsExpanded><EnableAutoType>maybe</EnableAutoType>\
                 <PreviousParentGroup>x</PreviousParentGroup>";
    let (database, found) = read(&with_group(group)).unwrap();
    assert_eq!(found, remarks(|all| all.unreadable_values = 8));
    let values = inner_group(&database);
    assert_eq!(values.icon(), 48);
    assert_eq!(values.custom_icon(), None);
    assert!(values.is_expanded());
    assert_eq!(values.auto_type_enabled.get(), None);
    let times = values.times.as_ref().unwrap();
    assert_eq!(times.last_modified.get(), None);
    assert!(!times.expires());
    assert_eq!(group_of(&write(&database)), group);
}

/// A new value takes the place of the text that nobody could read.
#[test]
fn an_unreadable_value_is_gone_when_it_is_set() {
    let (mut database, _) = read(&with_group(
        "<IconID>red</IconID><IsExpanded>1</IsExpanded>",
    ))
    .unwrap();
    database.root.groups[0].icon = 3.into();
    database.root.groups[0].expanded = Value::Absent;
    assert_eq!(group_of(&write(&database)), "<IconID>3</IconID>");
}

/// What the original would replace by something it knows.
#[test]
fn values_without_a_meaning_today_stay() {
    let group = "<IconID>4000000000</IconID>";
    let database = read_plain(&with_group(group));
    assert_eq!(inner_group(&database).icon(), 4_000_000_000);
    assert_eq!(group_of(&write(&database)), group);

    let entry = "<IconID>69</IconID><ForegroundColor>Red</ForegroundColor>\
                 <BackgroundColor>#abc</BackgroundColor><Tags> b , a;;b</Tags>\
                 <AutoType><DataTransferObfuscation>7</DataTransferObfuscation></AutoType>";
    let database = read_plain(&with_entry(entry));
    let values = &only_entry(&database).current;
    assert_eq!(values.icon(), 69);
    assert_eq!(
        values.foreground.as_ref().unwrap().rgb(),
        Some([0xFF, 0, 0])
    );
    assert_eq!(values.background.as_ref().unwrap().rgb(), None);
    assert_eq!(values.tags().unwrap(), ["b", "a"]);
    assert_eq!(values.auto_type.as_ref().unwrap().obfuscation(), 7);
    assert_eq!(entry_of(&write(&database)), entry);
}

/// Absent is not the same as the default, and above all no time is invented.
#[test]
fn what_is_absent_stays_absent() {
    let database = read_plain(&with_entry(""));
    let entry = &only_entry(&database).current;
    assert!(entry.times.is_none());
    assert_eq!(meta_of(&write(&database)), "");
    assert_eq!(entry_of(&write(&database)), "");

    let some = "<Times><CreationTime>JXQl3Q4AAAA=</CreationTime></Times>";
    let database = read_plain(&with_entry(some));
    let times = only_entry(&database).current.times.as_ref().unwrap();
    assert!(times.last_modified.is_absent());
    assert_eq!(entry_of(&write(&database)), some);
    // An empty element says something else than none.
    for empty in [
        "<Times></Times>",
        "<AutoType></AutoType>",
        "<CustomData></CustomData>",
    ] {
        assert_eq!(entry_of(&write(&read_plain(&with_entry(empty)))), empty);
    }
}

/// The original writes the number of the standard icon and the custom icon
/// side by side.
#[test]
fn both_icons_stay() {
    let meta = format!(
        "<Meta><CustomIcons><Icon><UUID>{OTHER}</UUID><Data></Data></Icon></CustomIcons></Meta>"
    );
    let icons = format!("<IconID>12</IconID><CustomIconUUID>{OTHER}</CustomIconUUID>");
    for document in [with_group(&icons), with_entry(&icons)] {
        let database = read_plain(&document.replace("<Meta></Meta>", &meta));
        assert!(write(&database).contains(&icons));
    }
}

/// A reference to an icon that is not there stays, one that says "none" is
/// left out.
#[test]
fn references_to_icons() {
    let missing = format!("<CustomIconUUID>{OTHER}</CustomIconUUID>");
    for document in [with_group(&missing), with_entry(&missing)] {
        let (database, found) = read(&document).unwrap();
        assert_eq!(found, remarks(|all| all.missing_icons = 1));
        assert!(write(&database).contains(&missing));
    }
    for none in [ZERO, ""] {
        let none = format!("<CustomIconUUID>{none}</CustomIconUUID>");
        let database = read_plain(&with_entry(&none));
        assert!(only_entry(&database).current.custom_icon.is_absent());
        assert_eq!(entry_of(&write(&database)), "");
    }
    let mut database = read_plain(&with_group(""));
    database.root.groups[0].custom_icon = Uuid::ZERO.into();
    assert_eq!(group_of(&write(&database)), "");
}

/// Names that only the original takes for the same: all stay, and all can be
/// read.
#[test]
fn similar_names() {
    let data = "<CustomData><Item><Key>Straße</Key><Value>1</Value></Item>\
                <Item><Key>Strasse</Key><Value>2</Value></Item></CustomData>";
    let entry = format!(
        "<String><Key>Straße</Key><Value>1</Value></String>\
         <String><Key>STRASSE</Key><Value>2</Value></String>\
         <String><Key>Strasse</Key><Value>3</Value></String>\
         <String><Key>Strasse</Key><Value>4</Value></String>\
         <Binary><Key>ä</Key><Value Ref=\"0\"></Value></Binary>\
         <Binary><Key>a</Key><Value Ref=\"0\"></Value></Binary>\
         <Binary><Key>a\u{308}</Key><Value Ref=\"0\"></Value></Binary>{data}"
    );
    let contents = [content("one", false)];
    let (database, found) = read_with(&with_entry(&entry), &contents).unwrap();
    let expected = remarks(|all| {
        all.repeated_names = 1;
        all.similar_names = 3;
    });
    assert_eq!(found, expected);
    let current = &only_entry(&database).current;
    assert_eq!(current.text("Straße"), "1");
    assert_eq!(current.text("Strasse"), "4");
    let uuid = only_entry(&database).uuid();
    assert_eq!(names::entries_with_similar_names(&database), Ok(vec![uuid]));
    assert_eq!(entry_of(&write_with(&database).0), entry);

    for document in [with_group(data), with_meta(data)] {
        let (_, found) = read_with(&document, &[]).unwrap();
        assert_eq!(found, remarks(|all| all.similar_names = 1));
    }
}

/// Who has renamed them is not told again because of the earlier version or of
/// what no program shows.
#[test]
fn similar_names_that_nobody_can_change() {
    let field = |name: &str| format!("<String><Key>{name}</Key><Value>1</Value></String>");
    let pair = field("Straße") + &field("Strasse");
    let data = "<CustomData><Item><Key>ß</Key><Value>1</Value></Item>\
                <Item><Key>ss</Key><Value>2</Value></Item></CustomData>";
    let id = "AQEBAQEBAQEBAQEBAQEBAQ==";
    let history = format!("<History><Entry><UUID>{id}</UUID>{pair}</Entry></History>");
    let (database, found) = read_with(&with_entry(&format!("{data}{history}")), &[]).unwrap();
    assert_eq!(found.similar_names, 2);
    assert_eq!(names::entries_with_similar_names(&database), Ok(Vec::new()));
}

/// Several fields, attachments or items with one name: all stay, the last one
/// counts.
#[test]
fn repeated_names() {
    let entry = "<String><Key>A</Key><Value>1</Value></String>\
                 <String><Key>B</Key><Value>2</Value></String>\
                 <String><Key>A</Key><Value Protected=\"True\">[[3]]</Value></String>\
                 <String><Key>A</Key><Value>4</Value></String>\
                 <Binary><Key>f</Key><Value Ref=\"0\"></Value></Binary>\
                 <Binary><Key>f</Key><Value Ref=\"1\"></Value></Binary>\
                 <CustomData><Item><Key>i</Key><Value>1</Value></Item>\
                 <Item><Key>i</Key><Value>2</Value></Item></CustomData>";
    let contents = [content("one", false), content("two", false)];
    let (mut database, found) = read_with(&with_entry(entry), &contents).unwrap();
    assert_eq!(found, remarks(|all| all.repeated_names = 4));
    let current = &only_entry(&database).current;
    assert_eq!(current.text("A"), "4");
    assert_eq!(current.attachment("f").unwrap().content, contents[1]);
    let data = current.custom_data.as_ref().unwrap();
    assert_eq!(data.get("i"), Some(&"2".into()));
    assert_eq!(entry_of(&write_with(&database).0), entry);

    // Changing one changes the last and removes the others.
    let current = &mut database.root.entries[0].current;
    current.set_field("A", "5".into(), true);
    current.set_attachment("f", contents[0].clone());
    let data = current.custom_data.as_mut().unwrap();
    data.set(&"i".into(), "3".into(), Value::Absent);
    let (written, attachments) = write_with(&database);
    assert_eq!(
        entry_of(&written),
        "<String><Key>B</Key><Value>2</Value></String>\
         <String><Key>A</Key><Value>5</Value></String>\
         <Binary><Key>f</Key><Value Ref=\"0\"></Value></Binary>\
         <CustomData><Item><Key>i</Key><Value>3</Value></Item></CustomData>"
    );
    assert_eq!(attachments, contents[..1]);
}

/// A repeated element of which there can be only one. The last value counts,
/// lists are put together, and the caller is told.
#[test]
fn repeated_elements() {
    let group = "<Name x=\"1\">first</Name><IconID>1</IconID><Name>second</Name>\
                 <IconID>2</IconID><Times><UsageCount>1</UsageCount></Times>\
                 <Times><Expires>True</Expires></Times>";
    let (database, found) = read(&with_group(group)).unwrap();
    assert_eq!(
        found,
        remarks(|all| {
            all.repeated_elements = 3;
            all.unknown_content = 1;
        })
    );
    assert_eq!(
        group_of(&write(&database)),
        "<Name>second</Name><IconID>2</IconID>\
         <Times><Expires>True</Expires><UsageCount>1</UsageCount></Times>"
    );
    let entry = "<History><Entry></Entry></History><History><Entry></Entry></History>\
                 <CustomData><Item><Key>a</Key><Value>1</Value></Item></CustomData>\
                 <CustomData><Item><Key>b</Key><Value>2</Value></Item></CustomData>";
    let (database, found) = read(&with_entry(entry)).unwrap();
    assert_eq!(found, remarks(|all| all.repeated_elements = 2));
    let entry = only_entry(&database);
    assert_eq!(entry.earlier_versions().len(), 2);
    assert_eq!(entry.current.custom_data.as_ref().unwrap().items.len(), 2);
}

/// Icons, items and associations that lack a part mean nothing to anybody,
/// but they stay. An association gets the part that it lacks: without it the
/// original refuses the file.
#[test]
fn incomplete_items() {
    let meta = format!(
        "<CustomIcons><Icon><Data>aW1hZ2U=</Data></Icon><Icon><UUID>{OTHER}</UUID></Icon>\
         <Icon><UUID>{ZERO}</UUID><Data></Data></Icon></CustomIcons>\
         <CustomData><Item><Key>only a name</Key></Item><Item><Value>only a value</Value></Item>\
         <Item></Item></CustomData>"
    );
    let (database, found) = read(&with_meta(&meta)).unwrap();
    assert_eq!(found, remarks(|all| all.incomplete_items = 6));
    assert_eq!(meta_of(&write(&database)), meta);

    let entry = "<AutoType><Association><Window>w</Window></Association>\
                 <Association><KeystrokeSequence>s</KeystrokeSequence></Association>\
                 <Association/></AutoType>";
    let (database, found) = read(&with_entry(entry)).unwrap();
    assert_eq!(found, remarks(|all| all.incomplete_items = 3));
    let part = |window: &str, sequence: &str| {
        format!(
            "<Association><Window>{window}</Window>\
             <KeystrokeSequence>{sequence}</KeystrokeSequence></Association>"
        )
    };
    let parts = [part("w", ""), part("", "s"), part("", "")].concat();
    let written = format!("<AutoType>{parts}</AutoType>");
    assert_eq!(entry_of(&write(&database)), written);
}

/// The mark of a field stays. A standard field is also encrypted if the
/// settings of the database ask for it.
#[test]
fn marks_and_settings_decide_about_protection() {
    let field = |name: &str, value: &str| {
        format!("<String><Key>{name}</Key><Value{value}</Value></String>")
    };
    let protected = |name: &str| field(name, " Protected=\"True\">[[x]]");
    let readable = |name: &str| field(name, ">x");
    let entry = [
        protected("Title"),
        readable("UserName"),
        readable("Password"),
        readable("Notes"),
        readable("Other"),
        protected("PIN"),
    ]
    .concat();
    let mut database = read_plain(&with_entry(&entry));
    let marks = |database: &Database| {
        let fields = only_entry(database).current.fields.iter();
        fields.map(|field| field.protected).collect::<Vec<_>>()
    };
    assert_eq!(marks(&database), [true, false, false, false, false, true]);
    // Without settings only the password is protected.
    assert_eq!(
        entry_of(&write(&database)),
        [
            protected("Title"),
            readable("UserName"),
            protected("Password"),
            readable("Notes"),
            readable("Other"),
            protected("PIN"),
        ]
        .concat()
    );
    database.meta.memory_protection = Some(MemoryProtection {
        password: false.into(),
        notes: true.into(),
        ..MemoryProtection::default()
    });
    assert_eq!(
        entry_of(&write(&database)),
        [
            protected("Title"),
            readable("UserName"),
            readable("Password"),
            protected("Notes"),
            readable("Other"),
            protected("PIN"),
        ]
        .concat()
    );
    // Writing does not change the marks.
    assert_eq!(marks(&database), [true, false, false, false, false, true]);
}

/// No character of a field is ever lost. Where a text cannot be encrypted,
/// the characters that XML cannot hold are left out.
#[test]
fn characters_that_xml_cannot_hold() {
    let mut database = read_plain(&with_entry(""));
    let odd = "a\u{0}b\u{1F}c\u{FFFF}d";
    let entry = &mut database.root.entries[0].current;
    entry.set_field("Control", odd.into(), false);
    entry.set_field("Lines", " \r\n\t\r x \n".into(), false);
    entry.set_field("Name\u{1}", "x".into(), false);
    entry.tags = Some(odd.into());
    let written = write(&database);
    assert_eq!(
        entry_of(&written),
        "<Tags>abcd</Tags>\
         <String><Key>Control</Key><Value Protected=\"True\">[[a\u{0}b\u{1F}c\u{FFFF}d]]</Value></String>\
         <String><Key>Lines</Key><Value> &#xD;\n\t&#xD; x \n</Value></String>\
         <String><Key>Name</Key><Value>x</Value></String>"
    );
    let again = read_plain(&written);
    let entry = &only_entry(&again).current;
    assert_eq!(entry.text("Control"), odd);
    assert_eq!(entry.text("Lines"), " \r\n\t\r x \n");

    // A name that was encrypted in the file can have them and keeps them.
    let name = "<Name Protected=\"True\">[[a\u{0}b]]</Name>";
    let database = read_plain(&with_group(name));
    assert_eq!(inner_group(&database).name(), "a\u{0}b");
    assert_eq!(group_of(&write(&database)), name);

    assert!(xml::can_hold("a\r\n\tä€"));
    assert!(!xml::can_hold(odd));
}

/// White space is part of a value, also if there is nothing else.
#[test]
fn white_space_is_part_of_a_value() {
    let entry = "<OverrideURL> </OverrideURL>\
                 <String><Key> </Key><Value>\n\t </Value></String>\
                 <String><Key>P</Key><Value Protected=\"True\">[[  ]]</Value></String>";
    let database = read_plain(&with_entry(entry));
    let current = &only_entry(&database).current;
    assert_eq!(current.override_url, Some(" ".into()));
    assert_eq!(current.text(" "), "\n\t ");
    assert_eq!(current.text("P"), "  ");
    // The original reads white space only where it is marked as text.
    let written = "<OverrideURL><![CDATA[ ]]></OverrideURL>\
                   <String><Key><![CDATA[ ]]></Key><Value><![CDATA[\n\t ]]></Value></String>\
                   <String><Key>P</Key><Value Protected=\"True\">[[  ]]</Value></String>";
    assert_eq!(entry_of(&write(&database)), written);
    assert!(read_plain(&with_entry(written)) == database);
    // Line ends of the file are one line feed each, written ones are kept.
    let database = read_plain(&with_group("<Name>a\r\nb\rc&#13;\n&#xD;</Name>"));
    assert_eq!(inner_group(&database).name(), "a\nb\nc\r\n\r");
}

/// Comments and sections of raw text can divide a value.
#[test]
fn a_value_in_pieces() {
    let database = read_plain(&with_group(
        "<Name>a<!-- <Name>x</Name> -->b<![CDATA[<c>&amp;]]>&#100;<?x y?>&apos;</Name>",
    ));
    assert_eq!(inner_group(&database).name(), "ab<c>&amp;d'");
}

/// Groups and entries without an identifier get one, and the caller is told.
#[test]
fn missing_identifiers() {
    let history = "<History><Entry><String><Key>Title</Key><Value>old</Value></String></Entry>\
                   <Entry><UUID/></Entry></History>";
    let document = with_top(&format!(
        "<Group/><Group><UUID></UUID></Group><Group><UUID>{ZERO}</UUID></Group>\
         <Entry>{history}</Entry>"
    ));
    let (database, found) = read(&document).unwrap();
    assert_eq!(found, remarks(|all| all.created_uuids = 4));
    let mut uuids: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
    let entry = only_entry(&database);
    uuids.push(entry.uuid());
    // The earlier versions are versions of the same entry.
    assert!(entry.versions().all(|version| version.uuid == entry.uuid()));
    uuids.sort_unstable();
    uuids.dedup();
    assert_eq!(uuids.len(), 5);
    assert!(uuids.iter().all(|uuid| !uuid.is_zero()));
    // The new identifiers are in the file from now on.
    assert_eq!(read_plain(&write(&database)).root, database.root);
}

/// Identifiers that occur twice are reported and stay as they are. Earlier
/// versions of an entry have the one of the entry.
#[test]
fn repeated_identifiers() {
    let entry = format!("<Entry><UUID>{ENTRY}</UUID></Entry>");
    let document = with_top(&format!(
        "<Entry><UUID>{ENTRY}</UUID><History>{entry}{entry}</History></Entry>{entry}\
         <Group><UUID>{TOP}</UUID></Group>"
    ));
    let (database, found) = read(&document).unwrap();
    assert_eq!(found, remarks(|all| all.repeated_uuids = 2));
    assert_eq!(database.root.groups[0].uuid, database.root.uuid);
    let (again, _) = read(&write(&database)).unwrap();
    assert_eq!(again.root, database.root);

    let icon = format!("<Icon><UUID>{OTHER}</UUID><Data></Data></Icon>");
    let (_, found) = read(&with_meta(&format!(
        "<CustomIcons>{icon}{icon}</CustomIcons>"
    )))
    .unwrap();
    assert_eq!(found, remarks(|all| all.repeated_uuids = 1));
    // An earlier version with another identifier is strange, but no reason to
    // change anything.
    let other = format!("<History><Entry><UUID>{OTHER}</UUID></Entry></History>");
    let database = read_plain(&with_entry(&other));
    assert_eq!(entry_of(&write(&database)), other);
}

/// The previous group is written whatever the version, and the version does
/// not depend on it.
#[test]
fn the_previous_group_stays_in_every_version() {
    let previous = format!("<PreviousParentGroup>{OTHER}</PreviousParentGroup>");
    for document in [with_group(&previous), with_entry(&previous)] {
        let database = read_plain(&document);
        let version = xml::version_for(&database, FormatVersion::V4_0);
        assert_eq!(version, FormatVersion::V4_0);
        assert!(write(&database).contains(&previous));
    }
}

/// An attachment whose content is not there keeps its name.
#[test]
fn attachments_without_content() {
    let entry = "<Binary><Key>a</Key><Value Ref=\"5\"/></Binary>\
                 <Binary><Key>b</Key><Value Ref=\"five\"/></Binary>\
                 <Binary><Key>c</Key><Value Ref=\"5\"/></Binary>\
                 <Binary><Key>d</Key><Value Ref=\"5\">b3du</Value></Binary>";
    let (database, found) = read_with(&with_entry(entry), &[content("x", true)]).unwrap();
    assert_eq!(
        found,
        remarks(|all| {
            all.attachments_without_content = 3;
            all.unused_attachments = 1;
        })
    );
    let files = &only_entry(&database).current.attachments;
    let contents: Vec<&[u8]> = files
        .iter()
        .map(|file| file.content.data().expose())
        .collect();
    assert_eq!(contents, [&b""[..], b"", b"", b"own"]);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments, [content("", false), content("own", false)]);
    assert!(
        entry_of(&written).starts_with("<Binary><Key>a</Key><Value Ref=\"0\"></Value></Binary>")
    );
}

/// The list in the document can stand behind the entries that need it.
#[test]
fn the_list_of_attachments_can_come_last() {
    let document = format!(
        "<KeePassFile><Root><Group><UUID>{TOP}</UUID><Entry><UUID>{ENTRY}</UUID>\
         <Binary><Key>a</Key><Value Ref=\"0\"/></Binary>\
         <Binary><Key>b</Key><Value Ref=\"01\"/></Binary>\
         <Binary><Key>c</Key><Value Ref=\"2\"/></Binary>\
         <String><Key>P</Key><Value Protected=\"True\">[[one]]</Value></String>\
         <History><Entry><Binary><Key>a</Key><Value Ref=\"0\"/></Binary></Entry></History>\
         </Entry></Group></Root><Meta><Binaries><Binary ID=\"0\">b25l</Binary>\
         <Binary ID=\"1\" Protected=\"True\">[[two]]</Binary></Binaries></Meta></KeePassFile>"
    );
    let (database, found) = read(&document).unwrap();
    assert_eq!(found, remarks(|all| all.attachments_without_content = 1));
    let entry = only_entry(&database);
    let of = |name: &str| &entry.current.attachment(name).unwrap().content;
    assert_eq!(*of("a"), content("one", false));
    assert_eq!(*of("b"), content("two", true));
    assert!(of("c").data().is_empty());
    let earlier = &entry.earlier_versions()[0].attachments[0].content;
    assert!(earlier.shares_content_with(of("a")));
}

/// A program can add what this one does not know to the list of attachments.
/// The list is gone in KDBX 4, so the caller has to be told.
#[test]
fn unknown_content_in_the_list_of_attachments_has_no_place() {
    let list = "<Binaries x=\"1\">stray<Binary ID=\"0\" y=\"1\">b25l</Binary>\
                <New Protected=\"True\">[[secret]]</New></Binaries>\
                <DatabaseName Protected=\"True\">[[name]]</DatabaseName>";
    let (database, found) = read(&with_meta(list)).unwrap();
    assert_eq!(found.content_without_place, 4);
    assert_eq!(found.unknown_content, 0, "nothing of it is kept");
    assert_eq!(found.unused_attachments, 1);
    // The secret in between was decrypted in its turn.
    assert_eq!(database.meta.name, Some("name".into()));
}

/// The hash of the header is not written again, so nothing at its element is.
#[test]
fn attributes_at_the_hash_of_the_header_have_no_place() {
    let hash = "<HeaderHash x=\"1\" y=\"2\" Protected=\"True\">[[a]]</HeaderHash>";
    let (_, found) = read(&with_meta(hash)).unwrap();
    assert_eq!(found, remarks(|all| all.content_without_place = 2));
}

/// Texts are what a file says, also if they look like something else.
#[test]
fn a_new_database_has_only_what_was_put_in() {
    let mut database = Database::new(keemesh_core::model::Group::new("Top").unwrap());
    database.root.searching_enabled = Inheritable::Inherit.into();
    database.root.times = Some(keemesh_core::model::Times {
        created: Time::from_seconds(0).into(),
        ..Default::default()
    });
    let document = xml::write(&database, &Limits::DESKTOP).unwrap();
    let text = str::from_utf8(document.xml.expose()).unwrap();
    let (_, behind) = text.split_once("</UUID>").unwrap();
    assert_eq!(
        behind,
        "<Name>Top</Name><Times><CreationTime>AAAAAAAAAAA=</CreationTime></Times>\
         <EnableSearching>Null</EnableSearching></Group></Root></KeePassFile>"
    );
    assert_eq!(top_of(&write(&read_plain(&with_top("")))), "");
}
