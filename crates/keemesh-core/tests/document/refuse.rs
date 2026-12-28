//! Documents that are XML but leave open what is meant. They are refused with
//! an error of their own, so that a guess never becomes permanent.

use keemesh_core::{
    Error,
    error::{Damage, DocumentProblem},
    kdbx::{LimitKind, Limits},
    xml,
};

use crate::doc::{
    ENTRY, OTHER, TOP, content, read, read_with, unlocked, with_entry, with_group, with_meta,
    with_top,
};

fn refused(document: &str) -> DocumentProblem {
    match read(document) {
        Err(Error::Document(problem)) => problem,
        other => panic!("{document}: {:?}", other.map(|_| ())),
    }
}

#[test]
fn another_kind_of_document() {
    for document in ["<html/>", "<keepassfile/>", "<x:KeePassFile xmlns:x='u'/>"] {
        assert_eq!(refused(document), DocumentProblem::NoDatabase);
    }
}

#[test]
fn a_document_without_groups() {
    for document in [
        "<KeePassFile/>",
        "<KeePassFile><Meta/></KeePassFile>",
        "<KeePassFile><Meta/><Root/></KeePassFile>",
        "<KeePassFile><Root><DeletedObjects/></Root></KeePassFile>",
    ] {
        assert_eq!(refused(document), DocumentProblem::NoGroups);
    }
    // Settings are not necessary.
    let root = format!("<Root><Group><UUID>{TOP}</UUID></Group></Root>");
    assert!(read(&format!("<KeePassFile>{root}</KeePassFile>")).is_ok());
}

#[test]
fn two_of_what_there_can_be_only_one() {
    let group = "<Group/>";
    for document in [
        format!("<KeePassFile><Meta/><Meta/><Root>{group}</Root></KeePassFile>"),
        format!("<KeePassFile><Meta/><Root>{group}</Root><Root>{group}</Root></KeePassFile>"),
        format!("<KeePassFile><Meta/><Root>{group}{group}</Root></KeePassFile>"),
        format!("<KeePassFile><Meta/><Root>{group}</Root><Meta/></KeePassFile>"),
    ] {
        assert_eq!(refused(&document), DocumentProblem::Repeated, "{document}");
    }
}

#[test]
fn objects_without_a_name_or_a_value() {
    for entry in [
        "<String/>",
        "<String><Key>a</Key></String>",
        "<String><Value>a</Value></String>",
        "<Binary/>",
        "<Binary><Key>a</Key></Binary>",
        "<Binary><Value Ref=\"0\"/></Binary>",
    ] {
        assert_eq!(
            refused(&with_entry(entry)),
            DocumentProblem::Incomplete,
            "{entry}"
        );
        let history = format!("<History><Entry>{entry}</Entry></History>");
        assert_eq!(refused(&with_entry(&history)), DocumentProblem::Incomplete);
    }
    for object in [
        String::new(),
        format!("<UUID>{OTHER}</UUID>"),
        "<DeletionTime>AAAAAAAAAAA=</DeletionTime>".to_owned(),
    ] {
        let document = format!(
            "<KeePassFile><Root><Group/><DeletedObjects><DeletedObject>{object}</DeletedObject>\
             </DeletedObjects></Root></KeePassFile>"
        );
        assert_eq!(refused(&document), DocumentProblem::Incomplete, "{object}");
    }
    let list = "<Binaries><Binary>YQ==</Binary></Binaries>";
    assert_eq!(refused(&with_meta(list)), DocumentProblem::Incomplete);
}

#[test]
fn identifiers_that_are_none() {
    for bad in [
        "AAAA",
        "?",
        "dG9wLWdyb3VwLS0tLS0tMQ",
        "dG9wLWdyb3VwLS0tLS0tMQAA",
    ] {
        let uuid = format!("<UUID>{bad}</UUID>");
        for document in [
            with_top(&format!("<Group>{uuid}</Group>")),
            with_top(&format!("<Entry>{uuid}</Entry>")),
            with_entry(&format!("<History><Entry>{uuid}</Entry></History>")),
            with_meta(&format!("<CustomIcons><Icon>{uuid}</Icon></CustomIcons>")),
            format!(
                "<KeePassFile><Root><Group/><DeletedObjects><DeletedObject>{uuid}\
                 <DeletionTime>AAAAAAAAAAA=</DeletionTime></DeletedObject></DeletedObjects></Root>\
                 </KeePassFile>"
            ),
        ] {
            assert_eq!(refused(&document), DocumentProblem::Uuid, "{document}");
        }
    }
}

/// If the mark is not one of the two words, nobody knows whether the text is
/// a password or an encrypted password.
#[test]
fn marks_that_are_neither_yes_nor_no() {
    for mark in ["true", "TRUE", "1", "", " True"] {
        let attribute = format!("Protected=\"{mark}\"");
        for document in [
            with_entry(&format!(
                "<String><Key>a</Key><Value {attribute}>AAAA</Value></String>"
            )),
            with_entry(&format!(
                "<Binary><Key>a</Key><Value {attribute}>AAAA</Value></Binary>"
            )),
            with_group(&format!("<Name {attribute}>AAAA</Name>")),
            with_group(&format!("<New><Deep {attribute}>AAAA</Deep></New>")),
            with_meta(&format!(
                "<Binaries><Binary ID=\"0\" {attribute}>AAAA</Binary></Binaries>"
            )),
            with_meta(&format!("<Binaries><New {attribute}>AAAA</New></Binaries>")),
        ] {
            assert_eq!(
                refused(&document),
                DocumentProblem::ProtectedMark,
                "{document}"
            );
        }
    }
}

#[test]
fn protected_values_that_cannot_be_decrypted() {
    for value in ["?", "AAA", "[[x]]AA="] {
        for document in [
            with_entry(&format!(
                "<String><Key>a</Key><Value Protected=\"True\">{value}</Value></String>"
            )),
            with_group(&format!("<New Protected=\"True\">{value}</New>")),
        ] {
            assert_eq!(
                refused(&document),
                DocumentProblem::ProtectedValue,
                "{document}"
            );
        }
    }
    // With another key stream there is no text any more. One in four bytes
    // is no part of a text, so these are never one.
    let noise = "AAAA".repeat(100);
    let value = format!("<String><Key>a</Key><Value Protected=\"True\">{noise}</Value></String>");
    assert_eq!(
        refused(&with_entry(&value)),
        DocumentProblem::ProtectedValue
    );
}

#[test]
fn attachments_that_cannot_be_read() {
    let list = |inner: &str| with_meta(&format!("<Binaries>{inner}</Binaries>"));
    for document in [
        list("<Binary ID=\"0\">?</Binary>"),
        list("<Binary ID=\"x\">YQ==</Binary>"),
        list("<Binary ID=\"0\">YQ==</Binary><Binary ID=\"00\">Yg==</Binary>"),
        list("<Binary ID=\"0\" Compressed=\"True\">YQ==</Binary>"),
        list("<Binary ID=\"0\" Compressed=\"true\">YQ==</Binary>"),
        with_entry("<Binary><Key>a</Key><Value>?</Value></Binary>"),
    ] {
        assert_eq!(
            refused(&document),
            DocumentProblem::Attachment,
            "{document}"
        );
    }
    // Twice the same is no contradiction.
    let same = "<Binary ID=\"0\">YQ==</Binary>".repeat(2);
    assert!(read(&list(&same)).is_ok());

    // A number and a content of its own at one attachment.
    let both = with_entry("<Binary><Key>a</Key><Value Ref=\"0\">YQ==</Value></Binary>");
    let error = read_with(&both, &[content("x", false)]).err();
    assert_eq!(error, Some(Error::Document(DocumentProblem::Attachment)));
    let late = both.replace("<Meta></Meta>", "").replace(
        "</Root>",
        "</Root><Meta><Binaries><Binary ID=\"0\">Yg==</Binary></Binaries></Meta>",
    );
    assert_eq!(refused(&late), DocumentProblem::Attachment);
    // A list in the document besides the contents of the file.
    let error = read_with(
        &list("<Binary ID=\"0\">YQ==</Binary>"),
        &[content("x", false)],
    )
    .err();
    assert_eq!(error, Some(Error::Document(DocumentProblem::Attachment)));
}

#[test]
fn elements_in_a_value() {
    for document in [
        with_group("<Name>a<b/></Name>"),
        with_group("<IconID><b>1</b></IconID>"),
        with_entry("<String><Key>a</Key><Value><b/></Value></String>"),
        with_group("<New Protected=\"True\"><b/></New>"),
        with_meta("<HeaderHash><b/></HeaderHash>"),
    ] {
        assert_eq!(
            refused(&document),
            DocumentProblem::ElementInValue,
            "{document}"
        );
    }
}

#[test]
fn what_is_not_xml() {
    for document in [
        "",
        "<KeePassFile>",
        "<KeePassFile><Meta/><Root><Group></Root></KeePassFile>",
        "<KeePassFile><Root><Group/></Root></KeePassFile><!-- -- -->",
        "<KeePassFile><Root><Group/></Root></KeePassFile><KeePassFile/>",
        "<!DOCTYPE KeePassFile [<!ENTITY e \"x\">]><KeePassFile><Root><Group><Name>&e;</Name>\
         </Group></Root></KeePassFile>",
        "<KeePassFile><Root><Group><Name>\u{1}</Name></Group></Root></KeePassFile>",
        "<KeePassFile><Root><Group a=\"1\" a=\"2\"/></Root></KeePassFile>",
    ] {
        let error = read(document).err();
        assert_eq!(error, Some(Error::Damaged(Damage::Xml)), "{document}");
    }
}

fn nested_groups(depth: usize) -> String {
    let groups = "<Group>".repeat(depth) + &"</Group>".repeat(depth);
    format!("<KeePassFile><Root>{groups}</Root></KeePassFile>")
}

/// The limits hold for reading and for writing, so that no file is written
/// that cannot be opened again.
#[test]
fn nesting_has_a_limit() {
    let (mut database, _) = read(&nested_groups(256)).unwrap();
    assert_eq!(database.groups().count(), 256);
    let too_deep = |limit, maximum| {
        Some(Error::LimitExceeded {
            limit,
            value: maximum + 1,
            maximum,
        })
    };
    let error = read(&nested_groups(257)).err();
    assert_eq!(error, too_deep(LimitKind::GroupDepth, 256));

    assert!(xml::write(&database, &Limits::DESKTOP).is_ok());
    let root = keemesh_core::model::Group::new("above").unwrap();
    let inner = std::mem::replace(&mut database.root, root);
    database.root.groups.push(inner);
    let error = xml::write(&database, &Limits::DESKTOP).err();
    assert_eq!(error, too_deep(LimitKind::GroupDepth, 256));

    // The unknown elements are in the fourth element: file, root, two groups.
    let deep = |depth: usize| with_group(&("<a>".repeat(depth) + &"</a>".repeat(depth)));
    let (mut database, _) = read(&deep(1020)).unwrap();
    let error = read(&deep(1021)).err();
    assert_eq!(error, too_deep(LimitKind::ElementDepth, 1024));
    assert!(xml::write(&database, &Limits::DESKTOP).is_ok());
    let root = keemesh_core::model::Group::new("above").unwrap();
    let inner = std::mem::replace(&mut database.root, root);
    database.root.groups.push(inner);
    let error = xml::write(&database, &Limits::DESKTOP).err();
    assert_eq!(error, too_deep(LimitKind::ElementDepth, 1024));
}

/// Empty elements need far more memory than they take in the document.
#[test]
fn the_memory_for_the_content_has_a_limit() {
    let mut small = Limits::DESKTOP;
    small.content = 1 << 20;
    let entry = format!("<Entry><UUID>{ENTRY}</UUID></Entry>");
    for (many, few) in [
        ("<Group/>".repeat(5000), "<Group/>".repeat(100)),
        (entry.repeat(5000), entry.repeat(100)),
        ("<a/>".repeat(5000), "<a/>".repeat(100)),
        (
            format!("<Notes>{}</Notes>", "x".repeat(2 << 20)),
            format!("<Notes>{}</Notes>", "x".repeat(1 << 19)),
        ),
        (
            format!(
                "<Name {}/>",
                (0..9000).map(|n| format!("a{n}='' ")).collect::<String>()
            ),
            "<Name a='1'/>".to_owned(),
        ),
    ] {
        let is_over = |error: Option<Error>| {
            matches!(
                error,
                Some(Error::LimitExceeded {
                    limit: LimitKind::Content,
                    maximum: 1_048_576,
                    ..
                })
            )
        };
        let error = xml::read(&unlocked(&with_top(&many), &[]).payload, &small).err();
        assert!(is_over(error));
        let (database, _) = xml::read(&unlocked(&with_top(&few), &[]).payload, &small).unwrap();
        assert!(xml::write(&database, &small).is_ok());
        // The writer refuses what the reader would refuse.
        let (database, _) = read(&with_top(&many)).unwrap();
        assert!(is_over(xml::write(&database, &small).err()));
    }
}

/// Contents of attachments in the document take memory on top of it.
#[test]
fn the_list_of_attachments_has_a_limit() {
    let mut small = Limits::DESKTOP;
    small.content = 1 << 20;
    let list = |count: usize, content: &str| {
        let all: String = (0..count)
            .map(|id| format!("<Binary ID=\"{id}\">{content}</Binary>"))
            .collect();
        with_meta(&format!("<Binaries>{all}</Binaries>"))
    };
    let own =
        |count: usize| with_entry(&"<Binary><Key/><Value>YQ==</Value></Binary>".repeat(count));
    let read = |document: &str| xml::read(&unlocked(document, &[]).payload, &small);
    assert!(read(&list(100, "")).is_ok());
    assert!(read(&own(100)).is_ok());
    let large = "AAAA".repeat(200_000);
    assert!(read(&list(1, &large)).is_ok());
    for document in [list(5000, ""), own(5000), list(2, &large)] {
        assert!(matches!(
            read(&document),
            Err(Error::LimitExceeded {
                limit: LimitKind::Content,
                ..
            })
        ));
    }
}

/// Compressed attachments in the document can be bombs, each of them small
/// enough.
#[test]
fn unpacked_attachments_have_one_limit_together() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bomb = STANDARD.encode(crate::forge::gzip(&vec![0; 700_000]));
    let list = |count: usize| {
        let all: String = (0..count)
            .map(|id| format!("<Binary ID=\"{id}\" Compressed=\"True\">{bomb}</Binary>"))
            .collect();
        with_meta(&format!("<Binaries>{all}</Binaries>"))
    };
    let mut limits = Limits::DESKTOP;
    limits.payload = 1 << 20;
    assert!(xml::read(&unlocked(&list(1), &[]).payload, &limits).is_ok());
    let error = xml::read(&unlocked(&list(2), &[]).payload, &limits).err();
    assert!(matches!(
        error,
        Some(Error::LimitExceeded {
            limit: LimitKind::Payload,
            maximum: 1_048_576,
            ..
        })
    ));
}
