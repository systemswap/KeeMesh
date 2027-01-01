//! What this program does not know (KDBX-05): it goes with the object to which
//! it belongs, and what belongs to the database is united.

use keemesh_core::{
    merge::{Log, merge},
    model::Database,
};

use crate::{
    checks::merged,
    doc::{ENTRY, INNER, OTHER, TOP, between, read, write},
    example::{at, reopened},
};

use base64::{Engine, engine::general_purpose::STANDARD};

fn time(seconds: i64) -> String {
    STANDARD.encode(at(seconds).seconds().to_le_bytes())
}

fn read_document(document: &str) -> Database {
    read(document).unwrap().0
}

/// A document with these settings, changed at this time, and unknown elements
/// beside the tree and beside `Root`.
fn document(changed: i64, meta: &str, root: &str, end: &str) -> Database {
    let changed = time(changed);
    read_document(&format!(
        "<KeePassFile><Meta><SettingsChanged>{changed}</SettingsChanged>{meta}</Meta>\
         <Root><Group><UUID>{TOP}</UUID></Group>{root}</Root>{end}</KeePassFile>"
    ))
}

/// The unknown elements of the settings behind the known ones.
fn unknown_of(database: &Database) -> String {
    let document = write(database);
    let meta = between(&document, "<Meta>", "</Meta>");
    let start = meta.find("<New").unwrap_or(meta.len());
    meta[start..].to_owned()
}

#[test]
fn elements_with_one_name_are_one_element() {
    let local = document(10, "<NewA>1</NewA><NewB>1</NewB>", "", "");
    let remote = document(10, "<NewB>1</NewB><NewC>1</NewC>", "", "");
    let merged = merged(&local, &remote);
    let expected = "<NewA>1</NewA><NewB>1</NewB><NewC>1</NewC>";
    assert_eq!(unknown_of(&merged.database), expected);
    // What another program leaves out is no reason to write the file again.
    assert!(merged.local.others && !merged.remote.others);
}

/// The newer settings say which one of two different elements counts. If both
/// are equally new, it is the one at the target.
#[test]
fn different_elements_with_one_name() {
    let element = |value: &str, changed| document(changed, &format!("<New>{value}</New>"), "", "");
    let newer = merged(&element("old", 10), &element("new", 20));
    assert_eq!(unknown_of(&newer.database), "<New>new</New>");
    let (left, right) = (element("left", 10), element("right", 10));
    for (local, remote) in [(&left, &right), (&right, &left)] {
        let merged = merged(local, remote);
        assert_eq!(unknown_of(&merged.database), unknown_of(remote));
        assert!(merged.local.others && merged.remote.is_empty());
    }
}

/// Several elements with the same name are a list. Nothing of it is lost.
#[test]
fn a_list_of_unknown_elements() {
    let local = document(10, "<New>1</New><New>2</New><New>2</New>", "", "");
    let remote = document(20, "<New>3</New><New>2</New>", "", "");
    let merged = merged(&local, &remote);
    let united = unknown_of(&merged.database);
    for (element, count) in [
        ("<New>1</New>", 1),
        ("<New>2</New>", 2),
        ("<New>3</New>", 1),
    ] {
        assert_eq!(united.matches(element).count(), count, "{united}");
    }
}

#[test]
fn unknown_elements_of_the_document() {
    let local = document(10, "", "<NewA a=\"1\"><Deep/></NewA>", "<NewB/>");
    let remote = document(10, "", "<NewC>text</NewC>", "<NewD/>");
    let merged = merged(&local, &remote);
    let document = write(&reopened(&merged.database));
    for element in ["<NewA a=\"1\"><Deep></Deep></NewA>", "<NewC>text</NewC>"] {
        let root = between(&document, "<Root>", "</Root>");
        assert!(root.contains(element), "{document}");
    }
    let end = document.split("</Root>").nth(1).unwrap();
    assert!(
        end.contains("<NewB></NewB>") && end.contains("<NewD></NewD>"),
        "{end}"
    );
}

/// A text between the elements means nothing. It must not grow with every
/// merge.
#[test]
fn texts_between_the_elements_do_not_add_up() {
    let local = document(10, "<NewA/>one", "", "");
    let remote = document(20, "<NewA/>two", "", "");
    let merged = merged(&local, &remote);
    assert_eq!(unknown_of(&merged.database), "<NewA></NewA>two");
    // The same with several texts on a side: they are no list.
    for (own, other, expected) in [(10, 20, "two"), (20, 10, "onethree")] {
        let local = document(own, "<NewA/>one<NewB/>three", "", "");
        let remote = document(other, "<NewA/>two", "", "");
        let mut united = unknown_of(&self::merged(&local, &remote).database);
        for tag in ["<NewA></NewA>", "<NewB></NewB>"] {
            assert!(united.contains(tag), "{united}");
            united = united.replace(tag, "");
        }
        assert_eq!(united, expected);
    }
}

/// The attributes of a setting go where its value goes.
#[test]
fn the_attributes_of_a_setting_belong_to_its_value() {
    let name = |value: &str, seconds, note: &str| {
        let changed = time(seconds);
        document(
            10,
            &format!(
                "<DatabaseName note=\"{note}\">{value}</DatabaseName>\
                 <DatabaseNameChanged>{changed}</DatabaseNameChanged>"
            ),
            "",
            "",
        )
    };
    let merged = merged(&name("old", 1, "a"), &name("new", 2, "b"));
    let document = write(&merged.database);
    let expected = "<DatabaseName note=\"b\">new</DatabaseName>";
    assert!(document.contains(expected), "{document}");
}

/// The same with a limit for the histories, which can come from the side with the
/// older settings (SYNC-20).
#[test]
fn the_attributes_of_a_limit_belong_to_its_value() {
    let limit = |name: &str, value: i32, note: &str, seconds| {
        document(seconds, &format!("<{name}{note}>{value}</{name}>"), "", "")
    };
    for name in ["HistoryMaxItems", "HistoryMaxSize"] {
        for (own, other, expected) in [
            ((20, " note=\"a\""), (5, " note=\"b\""), " note=\"a\">20<"),
            ((5, " note=\"a\""), (20, " note=\"b\""), " note=\"b\">20<"),
            ((20, " note=\"a\""), (5, ""), " note=\"a\">20<"),
            ((5, " note=\"a\""), (20, ""), ">20<"),
            // With the same value one of the files only lacks it.
            ((20, " note=\"a\""), (20, ""), " note=\"a\">20<"),
            ((20, ""), (20, " note=\"b\""), " note=\"b\">20<"),
        ] {
            let (local, remote) = (
                limit(name, own.0, own.1, 10),
                limit(name, other.0, other.1, 20),
            );
            let document = write(&merged(&local, &remote).database);
            let expected = format!("<{name}{expected}");
            assert!(document.contains(&expected), "{expected} {document}");
        }
    }
}

/// An entry and a group from the other side come with everything in them, also
/// with names whose prefixes are declared further out in the document.
#[test]
fn objects_with_content_of_another_program() {
    let changed = time(10);
    let times = format!("<Times><LastModificationTime>{changed}</LastModificationTime></Times>");
    let entry = format!(
        "<Entry><UUID>{ENTRY}</UUID>{times}<p:New p:a=\"1\">invented</p:New></Entry>\
         <Group><UUID>{INNER}</UUID>{times}<p:Group/></Group>"
    );
    let tree = |declaration: &str, content: &str| {
        read_document(&format!(
            "<KeePassFile{declaration}><Meta><SettingsChanged>{changed}</SettingsChanged></Meta>\
             <Root><Group><UUID>{TOP}</UUID>{content}</Group></Root></KeePassFile>"
        ))
    };
    let remote = tree(" xmlns:p=\"urn:example:one\"", &entry);
    // The same prefix means something else here.
    let own = format!("<Entry><UUID>{OTHER}</UUID>{times}<p:New>own</p:New></Entry>");
    let local = tree(" xmlns:p=\"urn:example:two\"", &own);
    let merged = merged(&local, &remote);
    assert_eq!(merged.log, Log::default());
    let again = reopened(&merged.database);
    let document = write(&again);
    for element in [
        "<p:New p:a=\"1\" xmlns:p=\"urn:example:one\">invented</p:New>",
        "<p:Group xmlns:p=\"urn:example:one\"></p:Group>",
        "<p:New xmlns:p=\"urn:example:two\">own</p:New>",
    ] {
        assert!(document.contains(element), "{document}");
    }
    // Written once and read again it is still the same.
    let last = merge(&merged.database, &again).unwrap();
    assert!(last.local.is_empty() && last.remote.is_empty());
    assert_eq!(last.log, Log::default());
}

/// Both have the same entry, but one of them has an unknown element more.
/// That is a change like any other one.
#[test]
fn an_unknown_element_in_a_version() {
    let with = |content: &str, changed| {
        let changed = time(changed);
        read_document(&format!(
            "<KeePassFile><Meta></Meta><Root><Group><UUID>{TOP}</UUID><Entry><UUID>{ENTRY}\
             </UUID><Times><LastModificationTime>{changed}</LastModificationTime></Times>\
             {content}</Entry></Group></Root></KeePassFile>"
        ))
    };
    let merged = merged(&with("<New>secret</New>", 10), &with("", 20));
    let document = write(&merged.database);
    let history = between(&document, "<History>", "</History>");
    assert!(history.contains("<New>secret</New>"), "{document}");
    assert_eq!(merged.log.changed_on_both_sides.len(), 1);
}
