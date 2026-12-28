//! Numbers of attachments in content that nobody knows.
//!
//! Every file has a list of contents with numbers of its own. A newer version
//! of the format can refer to it from an element that this program does not
//! know, so the content has to go with the reference.

use keemesh_core::{
    kdbx::{Attachment, Limits},
    model::Database,
    xml::{self, Remarks},
};

use crate::{
    doc::{
        ENTRY, OTHER, TOP, content, entry_of, group_of, only_entry, read, read_with, unlocked,
        with_entry, with_group, with_meta, write_with,
    },
    keep::everywhere,
    roundtrip::as_saved,
};

/// A document in which every number is replaced by the content that it means.
fn with_contents(document: &str, contents: &[Attachment]) -> String {
    let mut parts = document.split("Ref=\"");
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let (number, rest) = part.split_once('"').unwrap();
        let content = number.parse().ok();
        let content: Option<&Attachment> = content.and_then(|number: usize| contents.get(number));
        match content {
            Some(content) => out.push_str(&format!(
                "Ref=\"{:?} {}",
                str::from_utf8(content.data().expose()).unwrap(),
                content.is_protected()
            )),
            None => out.push_str(&format!("Ref=\"no content {number}")),
        }
        out.push('"');
        out.push_str(rest);
    }
    out
}

/// Saves a database and opens it again. Every number means the same content
/// as in the document from which the database was read.
fn assert_same_contents(document: &str, contents: &[Attachment], database: &Database) {
    let (written, attachments) = write_with(database);
    let (_, body) = written.split_once("?>").unwrap();
    let body = body.replace("<Generator>KeeMesh</Generator>", "");
    let document = document.replace("<Generator>KeeMesh</Generator>", "");
    assert_eq!(
        with_contents(&body, &attachments),
        with_contents(&document, contents)
    );
    let (again, found) = read_with(&written, &attachments).unwrap();
    assert!(again == as_saved(database));
    assert_eq!(found.unused_attachments, 0);
    assert_eq!(write_with(&again), (written, attachments));
}

/// At every object, also in an earlier version, with contents that nothing
/// else refers to and one that an attachment uses as well.
#[test]
fn a_reference_in_unknown_content_keeps_its_content() {
    let objects = std::cell::Cell::new(0);
    everywhere(|_, known| {
        objects.set(objects.get() + 1);
        known.into()
    });
    let total = objects.get();
    // The number 0 is the one of the attachment. The others go backwards, so
    // that none of them can stay by chance.
    let contents: Vec<Attachment> = (0..=total)
        .map(|number| content(&format!("content {number}"), number % 2 == 1))
        .collect();
    let left = std::cell::Cell::new(total);
    let unknown = std::cell::Cell::new(0);
    let document = everywhere(|name, known| {
        let number = left.get();
        left.set(number - 1);
        // Some have a value with this name of their own.
        let direct = if matches!(name, "String" | "Binary" | "Item") {
            String::new()
        } else {
            unknown.set(unknown.get() + 1);
            format!("<Value Ref=\"{number}\">text</Value>")
        };
        unknown.set(unknown.get() + 1);
        format!(
            "<{name}>{known}<New><Value Ref=\"{number}\"></Value>\
             <Value x=\"1\" Ref=\"0\"></Value></New>{direct}</{name}>"
        )
    });
    let (database, found) = read_with(&document, &contents).unwrap();
    let mut expected = Remarks::default();
    expected.unknown_content = unknown.get();
    assert_eq!(found, expected);
    assert_same_contents(&document, &contents, &database);

    // Another attachment in front of all others changes every number.
    let mut changed = database.clone();
    let new = content("new", false);
    let entry = &mut changed.root.entries[0].current;
    entry.set_attachment("new", new.clone());
    entry.attachments.rotate_right(1);
    let (written, attachments) = write_with(&changed);
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert!(again == as_saved(&changed));
    assert_eq!(attachments.len(), contents.len() + 1);
    // Without its database the content of a reference goes as well.
    changed.root.entries.clear();
    let (_, attachments) = write_with(&changed);
    assert!(!attachments.contains(&new));
    assert!(attachments.len() < contents.len());
}

/// The earlier version of an earlier version is unknown content.
#[test]
fn attachments_of_a_history_in_the_history() {
    let binary = |name: &str, number: u8| {
        format!("<Binary><Key>{name}</Key><Value Ref=\"{number}\"></Value></Binary>")
    };
    let inner = format!("<Entry><UUID>{ENTRY}</UUID>{}</Entry>", binary("a", 2));
    let document = with_entry(&format!(
        "{}<History><Entry><UUID>{ENTRY}</UUID><History>{inner}</History></Entry></History>",
        binary("b", 1)
    ));
    let contents = [
        content("unused", false),
        content("current", false),
        content("old", false),
    ];
    let (database, found) = read_with(&document, &contents).unwrap();
    assert_eq!(found.unused_attachments, 1);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments, contents[1..]);
    assert_eq!(
        with_contents(entry_of(&written), &attachments),
        with_contents(entry_of(&document), &contents)
    );
}

/// The list of KDBX 3.1 can stand in front of the references or behind them.
#[test]
fn references_to_the_list_in_the_document() {
    let list = "<Meta><Binaries><Binary ID=\"3\">b25l</Binary>\
                <Binary ID=\"8\" Protected=\"True\">[[two]]</Binary></Binaries></Meta>";
    let tree = format!(
        "<Root><Group><UUID>{TOP}</UUID><Group><UUID>{OTHER}</UUID>\
         <New><Value Ref=\"8\"/></New><New><Value Ref=\"03\"/></New>\
         <New><Value Ref=\"4\"/></New></Group></Group></Root>"
    );
    let read = |document: String| {
        let (database, found) = read(&document).unwrap();
        assert_eq!(found.unused_attachments, 0);
        assert_eq!(found.unknown_content, 3);
        database
    };
    let before = read(format!("<KeePassFile>{list}{tree}</KeePassFile>"));
    // The key stream runs through the document, so the secret is another one
    // for the program, but the same for the reader.
    let behind = read(format!("<KeePassFile>{tree}{list}</KeePassFile>"));
    assert!(before == behind);
    let (written, attachments) = write_with(&before);
    assert_eq!(attachments, [content("two", true), content("one", false)]);
    assert!(written.contains(
        "<New><Value Ref=\"0\"></Value></New><New><Value Ref=\"1\"></Value></New>\
         <New><Value Ref=\"4\"></Value></New>"
    ));
}

/// What only looks like a reference stays as it is.
#[test]
fn numbers_that_are_no_references() {
    let contents = [content("a", false), content("b", false)];
    for kept in [
        "<New><Value Ref=\"2\"></Value></New>",
        "<New><Value Ref=\"-1\"></Value></New>",
        "<New><Value Ref=\"one\"></Value></New>",
        "<New><Value Ref=\"\"></Value></New>",
        "<New><Value Ref=\"99999999999999999999999\"></Value></New>",
        "<New><Value Ref=\"1\"><Deep></Deep></Value></New>",
        "<New><Value Ref=\"1\">text<Deep></Deep></Value></New>",
        "<New><Other Ref=\"1\"></Other></New>",
        "<New><value Ref=\"1\"></value></New>",
        "<New><Value ref=\"1\"></Value></New>",
        "<New Ref=\"1\"></New>",
    ] {
        let (database, found) = read_with(&with_group(kept), &contents).unwrap();
        assert_eq!(found.unused_attachments, 2, "{kept}");
        let (written, attachments) = write_with(&database);
        assert_eq!(group_of(&written), kept);
        assert_eq!(attachments, []);
        assert!(read_with(&written, &[]).unwrap().0 == as_saved(&database));
    }
}

/// An element of unknown content can have a secret of its own beside the number
/// of a content. It keeps both. The number as it was would lead to another
/// attachment in the next file.
#[test]
fn a_number_beside_a_secret() {
    let contents = [content("a", false), content("b", false)];
    let element = |number: u8| {
        format!("<New><Value Ref=\"{number}\" Protected=\"True\">[[secret]]</Value></New>")
    };
    let file = |name: &str, number: u8| {
        format!("<Binary><Key>{name}</Key><Value Ref=\"{number}\"></Value></Binary>")
    };
    let read = |unknown: &str| {
        let document = with_entry(&(file("b", 1) + unknown));
        read_with(&document, &contents).unwrap()
    };
    let (database, found) = read(&element(0));
    assert_eq!(found.unused_attachments, 0);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments, [content("b", false), content("a", false)]);
    assert!(written.contains(&(file("b", 0) + &element(1))), "{written}");
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert!(again == as_saved(&database));
    assert_eq!(write_with(&again), (written, attachments));

    // A number that leads nowhere still does so in the next file.
    let (mut database, found) = read(&element(2));
    assert_eq!(found.unused_attachments, 1);
    let current = &mut database.root.entries[0].current;
    current.set_attachment("c", content("c", false));
    current.set_attachment("d", content("d", false));
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments.len(), 3);
    assert!(written.contains(&element(5)), "{written}");
}

/// A number without a content must not get one by chance in the next file.
#[test]
fn a_number_that_leads_nowhere_does_not_lead_to_something_later() {
    let document = with_group("<New><Value Ref=\"1\"/><Value Ref=\"0\"/><Value Ref=\"7\"/></New>");
    let (mut database, _) = read_with(&document, &[content("a", false)]).unwrap();
    let (written, _) = write_with(&database);
    let numbers = |written: &str, expected: [u8; 3]| {
        let [a, b, c] = expected.map(|number| format!("<Value Ref=\"{number}\"></Value>"));
        assert_eq!(group_of(written), format!("<New>{a}{b}{c}</New>"));
    };
    numbers(&written, [1, 0, 7]);
    // Two more contents, so that there are three.
    let top = &mut database.root;
    let mut entry = only_entry(&read(&with_entry("")).unwrap().0).clone();
    entry.current.set_attachment("b", content("b", false));
    entry.current.set_attachment("c", content("c", false));
    top.entries.push(entry);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments.len(), 3);
    numbers(&written, [4, 2, 7]);
    // From here on nothing changes any more.
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert_eq!(write_with(&again), (written, attachments));
}

/// The number changes and everything else stays. With the attributes in
/// another order the next save would give another document, and the proof of
/// every save compares the bytes: such a file could be opened and never saved.
#[test]
fn a_new_number_does_not_change_the_order_of_the_attributes() {
    let value = "<Value A=\"1\" Ref=\"0\" b=\"2\"></Value>";
    let file = "<Binary><Key>a</Key><Value Ref=\"5\"/></Binary>";
    let document = with_entry(&format!("{file}<New>{value}</New>"));
    let (database, _) = read_with(&document, &[]).unwrap();
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments.len(), 1);
    let value = "<Value A=\"1\" b=\"2\" Ref=\"1\"></Value>";
    assert!(written.contains(value), "{written}");
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert_eq!(write_with(&again), (written, attachments));
}

/// An empty value that is marked as protected has no secret in it.
#[test]
fn a_reference_with_a_mark() {
    let value = "<Value Protected=\"True\" Ref=\"0\">[[]]</Value>";
    let contents = [content("a", true)];
    let document = with_group(&format!(
        "<New>{value}</New><P Protected=\"True\">[[x]]</P>"
    ));
    let (database, found) = read_with(&document, &contents).unwrap();
    assert_eq!(found.unused_attachments, 0);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments, contents);
    assert_eq!(
        group_of(&written),
        "<New><Value Protected=\"True\" Ref=\"0\">[[]]</Value></New>\
         <P Protected=\"True\">[[x]]</P>"
    );
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert!(again == as_saved(&database));
}

/// A million references to a large content need no more memory than a million
/// other elements, and the content is in the file once.
#[test]
fn many_references_to_the_same_content() {
    let count = 100_000;
    let large = content(&"x".repeat(1 << 20), false);
    let references = "<Value Ref=\"0\"/>".repeat(count);
    let document = with_meta(&format!("<New>{references}</New>"));
    let contents = [large];
    let (database, found) = read_with(&document, &contents).unwrap();
    assert_eq!(found.unused_attachments, 0);
    let (written, attachments) = write_with(&database);
    assert_eq!(attachments, contents);
    assert_eq!(written.matches("<Value Ref=\"0\"></Value>").count(), count);
    // They count like other elements with an attribute.
    let others = document.replace("<Value Ref=\"0\"/>", "<Value Ruf=\"0\"/>");
    let smallest = |document: &str| {
        let file = unlocked(document, &contents);
        let mut limits = Limits::DESKTOP;
        let (mut fails, mut works) = (0, limits.content);
        while works - fails > 1 {
            limits.content = fails.midpoint(works);
            match xml::read(&file.payload, &limits) {
                Ok(_) => works = limits.content,
                Err(_) => fails = limits.content,
            }
        }
        works
    };
    assert_eq!(smallest(&document), smallest(&others));
}
