//! No change loses what it does not deal with (KDBX-04, KDBX-05): content
//! that this program does not know, values that nobody can read, and the data
//! of other programs.

use std::collections::BTreeMap;

use keemesh_core::{
    edit::{
        Deletion, EntryPart, GroupProperties, ProtectedFields, add_entry, add_group, add_icon,
        change_entry, change_group, delete, delete_icons, delete_permanently, empty_recycle_bin,
        move_to, new_entry, remove_versions, rename_icon, replace_icon_image, restore_part,
        restore_version, set_colour, set_description, set_entry_templates_group,
        set_history_limits, set_memory_protection, set_name, set_recycle_bin_enabled,
    },
    model::{Database, EntryVersion, Time, Uuid},
    secret::SecretBytes,
};

use crate::{
    doc::{ENTRY, INNER, OTHER, TOP, content, only_entry, read_with, with_entry, write_with},
    example::at,
};

/// A database with something unknown at every kind of object and with values
/// that nobody can read. Every piece has a number, `#1#` and so on.
fn document() -> (String, usize) {
    let number = std::cell::Cell::new(0);
    let new = || {
        number.set(number.get() + 1);
        let number = number.get();
        format!(
            "<New{number} mark=\"#{number}#\">x<Deep Protected=\"True\">[[y]]</Deep></New{number}>"
        )
    };
    let unreadable = |name: &str| {
        number.set(number.get() + 1);
        format!("<{name}>#{}#</{name}>", number.get())
    };
    let data = |has_times: bool| {
        let time = if has_times {
            unreadable("LastModificationTime")
        } else {
            String::new()
        };
        format!(
            "<CustomData><Item><Key>plugin</Key><Value>{{\"a\": 1}}</Value>{time}{}</Item>{}\
             </CustomData>",
            new(),
            new()
        )
    };
    let times = || {
        format!(
            "<Times>{}{}{}</Times>",
            unreadable("CreationTime"),
            unreadable("ExpiryTime"),
            new()
        )
    };
    let version = |history: &str| {
        format!(
            "<Entry><UUID>{ENTRY}</UUID>{}{}{}{}<String><Key>Title</Key>\
             <Value>title</Value>{}</String><String><Key>Own</Key>\
             <Value Protected=\"True\">[[own]]</Value>{}</String>\
             <Binary><Key>file</Key><Value Ref=\"0\"></Value>{}</Binary>\
             <AutoType>{}<Association><Window>w</Window>\
             <KeystrokeSequence>s</KeystrokeSequence>{}</Association>{}</AutoType>{}{}{history}\
             </Entry>",
            unreadable("IconID"),
            unreadable("ForegroundColor"),
            unreadable("QualityCheck"),
            times(),
            new(),
            new(),
            new(),
            unreadable("DataTransferObfuscation"),
            new(),
            new(),
            data(false),
            new(),
        )
    };
    let entry = version(&format!("<History>{}{}</History>", version(""), new()));
    let inner = format!(
        "<Group><UUID>{INNER}</UUID><Name>inner</Name>{}{}{}{}{}{}{entry}</Group>",
        unreadable("IconID"),
        times(),
        unreadable("EnableAutoType"),
        unreadable("EnableSearching"),
        data(false),
        new(),
    );
    let document = format!(
        "<KeePassFile><Meta>{}{}{}<MemoryProtection>{}{}</MemoryProtection>\
         <CustomIcons><Icon><UUID>{OTHER}</UUID>{}{}</Icon>{}</CustomIcons>{}{}{}</Meta>\
         <Root><Group><UUID>{TOP}</UUID><Name>top</Name>{}{}{inner}</Group>\
         <DeletedObjects><DeletedObject>\
         <UUID>ZGVsZXRlZC1vYmplY3QtMQ==</UUID>{}{}</DeletedObject>{}</DeletedObjects>{}</Root>{}\
         </KeePassFile>",
        unreadable("MaintenanceHistoryDays"),
        unreadable("MasterKeyChanged"),
        unreadable("MasterKeyChangeRec"),
        unreadable("ProtectURL"),
        new(),
        unreadable("Data"),
        new(),
        new(),
        unreadable("LastSelectedGroup"),
        data(true),
        new(),
        times(),
        new(),
        unreadable("DeletionTime"),
        new(),
        new(),
        new(),
        new(),
    );
    (document, number.get())
}

/// How often each numbered piece is in the written database.
fn pieces(database: &Database, count: usize) -> BTreeMap<usize, usize> {
    let (text, _) = write_with(database);
    (1..=count)
        .map(|number| (number, text.matches(&format!("#{number}#")).count()))
        .collect()
}

struct Kept {
    database: Database,
    count: usize,
    now: i64,
}

impl Kept {
    /// Changes the database and checks that every piece is still there.
    fn change<T>(&mut self, what: &str, change: impl FnOnce(&mut Database, Time) -> T) -> T {
        let before = pieces(&self.database, self.count);
        let state = self.database.clone();
        self.now += 10;
        let result = change(&mut self.database, at(self.now));
        assert!(self.database != state, "{what} changes nothing");
        let after = pieces(&self.database, self.count);
        for (number, count) in &before {
            assert!(after[number] >= *count, "{what} loses the piece {number}");
        }
        result
    }
}

#[test]
fn unknown_content_survives_every_change() {
    let (document, count) = document();
    let contents = [content("attached", true)];
    let (database, _) = read_with(&document, &contents).unwrap();
    let (top, inner) = (database.root.uuid, database.root.groups[0].uuid);
    let entry = database.root.groups[0].entries[0].uuid();
    let icon = database.meta.custom_icons.as_ref().unwrap().icons[0]
        .uuid
        .unwrap();
    let first = pieces(&database, count);
    assert!(first.values().all(|count| *count == 1), "{first:?}");
    assert!(count > 50);
    let mut kept = Kept {
        database,
        count,
        now: 0,
    };

    kept.change("a new entry", |d, now| {
        let version = new_entry(d).unwrap();
        add_entry(d, inner, version, now).unwrap()
    });
    kept.change("a changed entry", |d, now| {
        let mut version = d.entry(entry).unwrap().current.clone();
        version.set_field("Title", "new".into(), false);
        version.set_field("Password", "new".into(), true);
        version.set_attachment("file", content("other", false));
        version.set_tags(&["tag"]).unwrap();
        change_entry(d, entry, version, now).unwrap()
    });
    kept.change("a restored part", |d, now| {
        let part = EntryPart::Field("Title".into());
        restore_part(d, entry, 0, &part, now).unwrap()
    });
    kept.change("a restored version", |d, now| {
        restore_version(d, entry, 0, now).unwrap()
    });
    let mut group = kept.change("a new group", |d, now| {
        add_group(d, top, &GroupProperties::default(), now).unwrap()
    });
    kept.change("a changed group", |d, now| {
        let mut properties = GroupProperties::of(d.group(inner).unwrap()).unwrap();
        properties.name = "new".into();
        properties.notes = "new".into();
        change_group(d, inner, &properties, now).unwrap()
    });
    kept.change("a moved entry", |d, now| {
        move_to(d, entry, group, None, now).unwrap()
    });
    kept.change("a moved group", |d, now| {
        move_to(d, inner, group, None, now).unwrap()
    });
    kept.change("a group at another place", |d, now| {
        move_to(d, inner, top, Some(0), now).unwrap()
    });
    kept.change("a deleted entry", |d, now| {
        assert_eq!(delete(d, entry, "Bin", now), Ok(Deletion::Recycled));
    });
    kept.change("a deleted group", |d, now| {
        assert_eq!(delete(d, inner, "Bin", now), Ok(Deletion::Recycled));
        assert_eq!(move_to(d, inner, top, None, now), Ok(true));
        assert_eq!(move_to(d, entry, inner, None, now), Ok(true));
    });
    kept.change("a permanent deletion", |d, now| {
        delete_permanently(d, group, now).unwrap()
    });
    group = kept.change("another entry", |d, now| {
        let version = new_entry(d).unwrap();
        add_entry(d, top, version, now).unwrap()
    });
    kept.change("an empty recycle bin", |d, now| {
        assert_eq!(delete(d, group, "Bin", now), Ok(Deletion::Recycled));
        assert_eq!(empty_recycle_bin(d, now), Ok(1));
    });
    settings_and_icons(&mut kept, icon, inner);
    // Here pieces may get lost, but only as often as they are in the versions
    // that nobody wants any more.
    let before = pieces(&kept.database, count);
    let is_new = |version: &EntryVersion| version.title() == "new";
    let removed = remove_versions(&mut kept.database, entry, is_new, at(9000));
    assert_eq!(removed, Ok(1));
    for (number, count) in pieces(&kept.database, count) {
        assert!(count > 0 && count + 1 >= before[&number], "{number}");
    }
}

fn settings_and_icons(kept: &mut Kept, icon: Uuid, group: Uuid) {
    kept.change("the name", |d, now| set_name(d, "new", now).unwrap());
    kept.change("the description", |d, now| {
        set_description(d, "new", now).unwrap()
    });
    kept.change("the colour", |d, now| set_colour(d, Some([1, 2, 3]), now));
    kept.change("the recycle bin", |d, now| {
        set_recycle_bin_enabled(d, false, now)
    });
    kept.change("the templates", |d, now| {
        set_entry_templates_group(d, Some(group), now).unwrap()
    });
    kept.change("the protection", |d, now| {
        let fields = ProtectedFields {
            title: true,
            ..ProtectedFields::of(&d.meta)
        };
        set_memory_protection(d, fields, now)
    });
    kept.change("the limits", |d, now| {
        set_history_limits(d, Some(20), None, now)
    });
    let added = kept.change("a new icon", |d, now| {
        add_icon(d, SecretBytes::from(vec![1]), "new", now).unwrap()
    });
    kept.change("the name of an icon", |d, now| {
        rename_icon(d, icon, "new", now).unwrap()
    });
    kept.change("the image of an icon", |d, now| {
        replace_icon_image(d, added, SecretBytes::from(vec![2]), now).unwrap()
    });
    kept.change("a deleted icon", |d, now| {
        delete_icons(d, &[added], None, now).unwrap()
    });
}

/// A history inside an earlier version means nothing and is kept. In the
/// current version the same element would be a second history of the entry, and
/// the file could not be saved any more.
#[test]
fn a_history_in_an_earlier_version_does_not_come_back_with_it() {
    for inner in [
        "<History></History>",
        "a<History><Entry><Binary><Key>x</Key><Value Ref=\"0\"></Value></Binary></Entry></History>b",
    ] {
        let document = with_entry(&format!(
            "<History><Entry><UUID>{ENTRY}</UUID><IconID>7</IconID>{inner}</Entry></History>"
        ));
        let contents = [content("x", false)];
        let (before, _) = read_with(&document, &contents).unwrap();
        let entry = only_entry(&before).uuid();
        let earlier = only_entry(&before).earlier_versions()[0].clone();

        let mut restored = before.clone();
        assert_eq!(restore_version(&mut restored, entry, 0, at(9)), Ok(true));
        assert!(only_entry(&restored).earlier_versions()[0] == earlier);
        let mut changed = before.clone();
        let mut version = earlier.clone();
        version.set_tags(&["new"]).unwrap();
        assert_eq!(change_entry(&mut changed, entry, version, at(9)), Ok(true));
        let mut copied = before.clone();
        let mut version = earlier.clone();
        version.uuid = Uuid::new_random().unwrap();
        add_entry(&mut copied, before.root.uuid, version, at(9)).unwrap();

        for database in [restored, changed, copied] {
            let (written, attachments) = write_with(&database);
            let (again, found) = read_with(&written, &attachments).unwrap();
            assert_eq!(found.repeated_elements, 0, "{written}");
            assert_eq!(write_with(&again), (written, attachments));
        }
    }
}

/// A new version keeps some values of the entry, the time of the last move for
/// example, and gets the marks of the earlier version. A text that nobody can
/// read keeps its characters all the same: those that XML cannot hold can only
/// be written in an encrypted value.
#[test]
fn an_unreadable_value_keeps_every_character() {
    let moved = |attribute: &str, text: &str| {
        format!("<Times><LocationChanged {attribute}>{text}</LocationChanged></Times>")
    };
    let secret = moved("Protected=\"True\"", "[[a\u{1}b]]");
    let earlier = moved("own=\"1\"", "c");
    let document = with_entry(&format!(
        "{secret}<History><Entry><UUID>{ENTRY}</UUID><IconID>7</IconID>{earlier}</Entry></History>"
    ));
    let (mut database, _) = read_with(&document, &[]).unwrap();
    let entry = only_entry(&database).uuid();
    assert_eq!(restore_version(&mut database, entry, 0, at(9)), Ok(true));

    let (written, attachments) = write_with(&database);
    let current = "Protected=\"True\">[[a\u{1}b]]</LocationChanged>";
    assert_eq!(written.matches(current).count(), 2, "{written}");
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert_eq!(write_with(&again), (written, attachments));
}

/// Content of another program can have names with a prefix, and the prefix can be
/// declared at a group around it. In another group the declaration would be
/// missing, and the original would refuse the whole file.
#[test]
fn moved_content_keeps_the_declarations_of_its_prefixes() {
    let entry = with_entry(
        "<x:New><Deep y:b=\"1\"></Deep></x:New><Tags y:c=\"1\">a</Tags>\
         <Times><x:New></x:New></Times>",
    );
    let inner = format!("<Group xmlns:x=\"urn:x\" xmlns:y=\"&#117;rn:y\" ><UUID>{INNER}</UUID>");
    let start = entry.find("<Entry>").unwrap();
    let end = entry.find("</Entry>").unwrap() + "</Entry>".len();
    let inner = inner + &entry[start..end].replace("<Entry>", "<Entry x:a=\"1\">") + "</Group>";
    let document = format!("{}{inner}{}", &entry[..start], &entry[end..]);
    let (mut database, _) = read_with(&document, &[]).unwrap();
    let top = database.root.uuid;
    let uuid = database.root.groups[0].entries[0].uuid();
    assert_eq!(move_to(&mut database, uuid, top, None, at(9)), Ok(true));

    let (written, _) = write_with(&database);
    let (x, y) = ("xmlns:x=\"urn:x\"", "xmlns:y=\"urn:y\"");
    for element in [
        format!("<Entry x:a=\"1\" {x}>"),
        format!("<Tags {y} y:c=\"1\">"),
        format!("<x:New {x}><Deep {y} y:b=\"1\"></Deep></x:New>"),
        format!("<x:New {x}></x:New>"),
        format!("<Group {x} {y}>"),
    ] {
        assert!(written.contains(&element), "{element}: {written}");
    }
    let (again, _) = read_with(&written, &[]).unwrap();
    assert_eq!(write_with(&again), (written, vec![]));
}
