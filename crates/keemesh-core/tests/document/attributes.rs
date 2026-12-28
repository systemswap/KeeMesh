//! Attributes that the format does not know. XML allows each of them once in
//! an element, in any order.

use keemesh_core::{file, kdbx::Limits, xml::Remarks};

use crate::{
    doc::{
        CHEAP, ENTRY, INNER, OTHER, TOP, content, read, read_with, with_entry, with_group,
        with_meta, with_top, write, write_with,
    },
    keep::everywhere,
    roundtrip::as_saved,
};

/// Puts something into a document.
type Place = fn(&str) -> String;

/// The objects of which there can be only one, but which can occur again in a
/// file. Their attributes are put together, and the last one of each name
/// counts.
#[test]
fn a_repeated_object_has_every_attribute_once() {
    let earlier: Place = |content| {
        let history = format!("<History><Entry>{content}</Entry></History>");
        with_entry(&history)
    };
    let deleted: Place = |content| {
        format!(
            "<KeePassFile><Root><Group><UUID>{TOP}</UUID></Group>{content}</Root></KeePassFile>"
        )
    };
    let places: [(&str, Place); 13] = [
        ("MemoryProtection", with_meta),
        ("CustomIcons", with_meta),
        ("CustomData", with_meta),
        ("Times", with_group),
        ("CustomData", with_group),
        ("Times", with_entry),
        ("AutoType", with_entry),
        ("CustomData", with_entry),
        ("History", with_entry),
        ("Times", earlier),
        ("AutoType", earlier),
        ("CustomData", earlier),
        ("DeletedObjects", deleted),
    ];
    for (name, place) in places {
        let document = place(&format!(
            "<{name} a=\"1\" b=\"2\" d=\"3\"></{name}>\
             <{name} d=\"4\" c=\"5\"></{name}><{name} a=\"6\"></{name}>"
        ));
        let (database, found) = read(&document).unwrap();
        // Two elements and two attributes.
        let mut expected = Remarks::default();
        expected.repeated_elements = 4;
        expected.unknown_content = 6;
        assert_eq!(found, expected, "{name}");
        let written = write(&database);
        let once = format!("<{name} a=\"6\" b=\"2\" c=\"5\" d=\"4\"></{name}>");
        assert_eq!(written.matches(&once).count(), 1, "{name}: {written}");
        assert_eq!(written.matches(&format!("<{name}")).count(), 1, "{name}");
        assert!(read(&written).unwrap().0 == as_saved(&database), "{name}");
        let (settings, key) = &*CHEAP;
        assert!(file::save(&database, settings, key, &Limits::DESKTOP).is_ok());
    }
}

/// All objects, some values and content that nobody knows, with these
/// attributes.
fn with_attributes(attributes: &str, on_values: &str) -> String {
    let inside = format!(
        "<New {attributes}><Deep {attributes}></Deep></New>\
         <Secret {on_values} Protected=\"True\">[[secret]]</Secret>"
    );
    let document =
        everywhere(|name, known| format!("<{name} {attributes}>{known}{inside}</{name}>"));
    let document = document.replace("<Window>", &format!("<Window {on_values}>"));
    document.replace("<UsageCount>", &format!("<UsageCount {on_values}>"))
}

#[test]
fn the_order_of_attributes_means_nothing() {
    let contents = [content("file", false)];
    let read = |attributes: &str| {
        let document = with_attributes(attributes, attributes);
        read_with(&document, &contents).unwrap()
    };
    let (one, other) = (
        read("b=\"2\" a=\"1\" B=\"3\""),
        read("a=\"1\" B=\"3\" b=\"2\""),
    );
    assert!(one == other);
    assert!(one != read("a=\"1\" B=\"3\" b=\"4\""));
    assert_eq!(write_with(&one.0), write_with(&other.0));
}

/// Attributes that the format uses at one place are unknown at all others.
/// They stay, and an element never gets a second one with the same name.
#[test]
fn attributes_with_the_names_of_the_format() {
    let all = "Compressed=\"True\" ID=\"7\" ProtectInMemory=\"True\" Protected=\"True\" Ref=\"9\"";
    // This mark belongs to the value, and the program writes it itself.
    let on_values = all.replace("Protected=\"True\" ", "");
    // At all other elements a mark would make the content an encrypted one.
    let document = with_attributes(&all.replace("\"True\"", "\"False\""), &on_values);
    let document = document.replace("<New Compressed=\"False\"", "<New Compressed=\"True\"");
    let contents = [content("file", false)];
    let (database, _) = read_with(&document, &contents).unwrap();
    let (written, attachments) = write_with(&database);
    // In unknown content the mark that says no is left out.
    let mut expected = document;
    for name in ["New", "Deep"] {
        for (at, _) in expected.clone().rmatch_indices(&format!("<{name} ")) {
            let mark = " Protected=\"False\"";
            let place = at + expected[at..].find(mark).unwrap();
            expected.replace_range(place..place + mark.len(), "");
        }
    }
    let (_, body) = written.split_once("?>").unwrap();
    assert_eq!(body, expected);
    let (again, _) = read_with(&written, &attachments).unwrap();
    assert!(again == as_saved(&database));

    // An object itself is never encrypted, whatever a mark says.
    let marked = "<Times Protected=\"True\">[[]]</Times>";
    for document in [with_group(marked), with_entry(marked)] {
        let (database, _) = read(&document).unwrap();
        let written = write(&database);
        assert!(written.contains(marked));
        assert!(read(&written).unwrap().0 == as_saved(&database));
    }
    // The value of an attachment has a number and marks of its own.
    let value = "<Value ID=\"7\" Compressed=\"False\" Protected=\"True\" ProtectInMemory=\"False\" \
                 Ref=\"0\"></Value>";
    let entry = with_entry(&format!("<Binary><Key>f</Key>{value}</Binary>"));
    let (database, _) = read_with(&entry, &contents).unwrap();
    let (written, _) = write_with(&database);
    assert!(written.contains("<Value ID=\"7\" Ref=\"0\"></Value>"));
}

/// Of a repeated value the last element counts, with its attributes.
#[test]
fn a_repeated_value_has_the_attributes_of_the_last_one() {
    let group = with_group("<Name a=\"1\" b=\"1\">x</Name><Name c=\"2\" a=\"2\">y</Name>");
    let written = write(&read(&group).unwrap().0);
    assert!(
        written.contains("<Name a=\"2\" c=\"2\">y</Name>"),
        "{written}"
    );
    let group = with_group("<Name a=\"1\">x</Name><Name>y</Name>");
    assert!(write(&read(&group).unwrap().0).contains("<Name>y</Name>"));
}

/// The same objects in an unusual order stay different ones.
#[test]
fn objects_that_can_occur_again_keep_their_own_attributes() {
    let field = |a: u8| format!("<String a=\"{a}\"><Key>x</Key><Value>{a}</Value></String>");
    let group = |id: &str, a: u8| format!("<Group a=\"{a}\"><UUID>{id}</UUID></Group>");
    let entry = format!(
        "<Entry a=\"5\"><UUID>{ENTRY}</UUID>{}{}</Entry>",
        field(1),
        field(2)
    );
    let top = format!("{entry}{}{}", group(INNER, 3), group(OTHER, 4));
    let written = write(&read(&with_top(&top)).unwrap().0);
    assert_eq!(crate::doc::top_of(&written), top);
}
