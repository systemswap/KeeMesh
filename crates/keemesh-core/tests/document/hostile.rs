//! Documents that are damaged or made to do harm. Every one of them is read
//! or gives an error. None ends the program, takes long or needs more memory
//! than the limits allow (KDBX-07).
//!
//! The large ones are tried on demand, each in a process of its own, with the
//! real limits and with the operating system watching over time and memory.
//! Without optimisation most of them take too long:
//!
//! ```text
//! cargo test --release -p keemesh-core --test document -- --ignored --nocapture hostile
//! ```

use std::{
    collections::{BTreeMap, BTreeSet},
    process::Command,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Error,
    error::Damage,
    kdbx::{LimitKind, Limits, UnlockedFile},
    model::Database,
    secret::SecretBytes,
    xml::{self, Remarks},
};

use crate::{
    doc::{read, unlocked, unlocked_bytes, with_entry, with_group, with_meta, write_with},
    forge,
    guard::{FILE_VARIABLE, attempt, report},
    roundtrip::as_saved,
    schema::has_xmllint,
    support::{decrypted, scratch_file},
};

/// A small document with every kind of content.
const SMALL: &str = "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n\
    <KeePassFile>\n<Meta><Generator>x</Generator><DatabaseName>a&amp;ä</DatabaseName>\
    <SettingsChanged>JXQl3Q4AAAA=</SettingsChanged><HistoryMaxItems>10</HistoryMaxItems>\
    <MemoryProtection><ProtectTitle>False</ProtectTitle></MemoryProtection>\
    <CustomIcons><Icon><UUID>b3RoZXItb2JqZWN0LS0tMQ==</UUID><Data>aQ==</Data></Icon></CustomIcons>\
    <Binaries><Binary ID=\"0\" Protected=\"True\">[[one]]</Binary>\
    <Binary ID=\"1\" Compressed=\"False\">dHdv</Binary></Binaries></Meta>\
    <Root><Group><UUID>dG9wLWdyb3VwLS0tLS0tMQ==</UUID><Times><Expires>True</Expires>\
    <CreationTime>2024-01-02T03:04:05Z</CreationTime></Times>\
    <EnableSearching>null</EnableSearching>\
    <Entry><UUID>ZW50cnktLS0tLS0tLS0tMQ==</UUID><IconID>3</IconID>\
    <!-- a --><String><Key>Password</Key><Value Protected=\"True\">[[two]]</Value></String>\
    <String><Key>N</Key><Value><![CDATA[<]]>&#65;\r</Value></String>\
    <Binary><Key>f</Key><Value Ref=\"0\"/></Binary>\
    <AutoType><Association><Window>w</Window><KeystrokeSequence>k</KeystrokeSequence>\
    </Association></AutoType><New a='1' b=\"&lt;\">x<Deep Protected=\"True\">[[three]]</Deep></New>\
    <History><Entry><UUID>ZW50cnktLS0tLS0tLS0tMQ==</UUID>\
    <String><Key>Password</Key><Value Protected=\"True\">[[four]]</Value></String></Entry></History>\
    </Entry></Group><DeletedObjects><DeletedObject><UUID>AQEBAQEBAQEBAQEBAQEBAQ==</UUID>\
    <DeletionTime>JXQl3Q4AAAA=</DeletionTime></DeletedObject></DeletedObjects></Root>\
    </KeePassFile>";

/// The document of this file is replaced by others.
struct Harness {
    file: UnlockedFile,
}

impl Harness {
    fn new() -> Self {
        Harness {
            file: unlocked(SMALL, &[]),
        }
    }

    fn document(&self) -> Vec<u8> {
        self.file.payload.xml.expose().to_vec()
    }

    fn read(&mut self, document: Vec<u8>) -> Result<(Database, Remarks), Error> {
        self.file.payload.xml = SecretBytes::from(document);
        xml::read(&self.file.payload, &Limits::DESKTOP)
    }
}

fn saved(database: &Database) -> UnlockedFile {
    let document = xml::write(database, &Limits::DESKTOP).unwrap();
    unlocked_bytes(
        document.xml.expose(),
        &document.attachments,
        document.inner_key,
    )
}

/// What can be read can be written, and then it means the same.
fn assert_lasts(database: &Database, what: &str) {
    let first = saved(database);
    let (again, _) = xml::read(&first.payload, &Limits::DESKTOP)
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    let second = saved(&again);
    assert_eq!(decrypted(&first), decrypted(&second), "{what}");
    assert_eq!(
        first.payload.attachments, second.payload.attachments,
        "{what}"
    );
    // Stray texts beside each other become one, everything else is equal.
    let expected = as_saved(database);
    assert_eq!(again.groups().count(), expected.groups().count(), "{what}");
    assert_eq!(
        again.entries().count(),
        expected.entries().count(),
        "{what}"
    );
    for (left, right) in expected.entries().zip(again.entries()) {
        assert_eq!(left.versions().count(), right.versions().count(), "{what}");
        for (left, right) in left.versions().zip(right.versions()) {
            assert_eq!(left.fields, right.fields, "{what}");
            assert_eq!(left.attachments, right.attachments, "{what}");
        }
    }
}

/// Which of the documents `xmllint` takes for well-formed. Nothing without
/// the tool.
fn well_formed(documents: &[Vec<u8>]) -> Option<Vec<bool>> {
    if !has_xmllint() {
        return None;
    }
    let folder = scratch_file("documents");
    std::fs::create_dir_all(&folder).unwrap();
    let mut out = vec![true; documents.len()];
    for (chunk, part) in documents.chunks(500).enumerate() {
        for (index, document) in part.iter().enumerate() {
            std::fs::write(folder.join(index.to_string()), document).unwrap();
        }
        let output = Command::new("xmllint")
            .args(["--noout", "--nonet"])
            .args((0..part.len()).map(|index| index.to_string()))
            .current_dir(&folder)
            .output()
            .unwrap();
        // A prefix without a declaration is an error of another kind there. The
        // original refuses such a document like any other wrong one.
        let said = String::from_utf8_lossy(&output.stderr);
        let is_error = |line: &&str| {
            line.contains(": parser error : ") || line.contains(": namespace error : ")
        };
        for line in said.lines().filter(is_error) {
            let index: usize = line.split(':').next().unwrap().parse().unwrap();
            out[chunk * 500 + index] = false;
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
    Some(out)
}

/// What `xmllint` accepts although the standard does not allow it: a version
/// without its second number [26], and no space in front of an attribute of
/// the declaration [32].
const LAX: [&str; 2] = ["version=\"1.\"", "\"standalone="];

/// Reads the documents and compares the judgement about them.
fn assert_agrees(harness: &mut Harness, documents: Vec<Vec<u8>>) -> usize {
    let Some(expected) = well_formed(&documents) else {
        return 0;
    };
    let count = documents.len();
    let mut wrong = Vec::new();
    for (document, is_well_formed) in documents.into_iter().zip(expected) {
        let text = String::from_utf8_lossy(&document).into_owned();
        let agrees = match harness.read(document) {
            Ok(_) => is_well_formed,
            Err(Error::Damaged(Damage::Xml)) => {
                !is_well_formed || LAX.iter().any(|lax| text.contains(lax))
            }
            // Another problem was found first.
            Err(_) => true,
        };
        if !agrees {
            wrong.push(text);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    count
}

#[test]
fn a_document_that_ends_too_early_is_an_error() {
    let mut harness = Harness::new();
    let document = harness.document();
    let (database, remarks) = harness.read(document.clone()).unwrap();
    assert_eq!(remarks.unknown_content, 1);
    assert_eq!(remarks.unused_attachments, 1);
    assert_lasts(&database, SMALL);
    for end in 0..document.len() {
        let error = harness.read(document[..end].to_vec()).err();
        assert!(error.is_some(), "{end}");
    }
    let all = (0..document.len()).step_by(7);
    let all = all.map(|end| document[..end].to_vec()).collect();
    assert_agrees(&mut harness, all);
}

/// The bytes that are put into the document.
const BYTES: &[u8] = b"<>&\"'/ =!?-[];#:A0\n\r\x00\x01\x7F\x80\xC3\xFF";

/// The document with another byte, an additional one or a missing one at
/// `position`.
fn changes(document: &[u8], position: usize) -> Vec<Vec<u8>> {
    let (before, behind) = document.split_at(position);
    let with = |bytes: &[u8], rest: usize| [before, bytes, &behind[rest..]].concat();
    let mut out = vec![with(&[], 1), with(&[], 2.min(behind.len()))];
    for byte in BYTES {
        out.push(with(&[*byte], 1));
        out.push(with(&[*byte], 0));
    }
    out
}

/// Every kind of change at every position. The result is one of the typed
/// errors or a database that can be saved.
#[test]
fn a_change_at_any_position_is_an_error_or_harmless() {
    let mut harness = Harness::new();
    let document = harness.document();
    let mut codes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut sample = Vec::new();
    for position in 0..document.len() {
        for (index, changed) in changes(&document, position).into_iter().enumerate() {
            if (position * 53 + index) % 40 == 0 {
                sample.push(changed.clone());
            }
            let code = match harness.read(changed) {
                Ok((database, _)) => {
                    // Saving all of them would take too long.
                    if (position * 53 + index) % 20 == 0 {
                        assert_lasts(&database, &format!("{position}, {index}"));
                    }
                    "read"
                }
                Err(error) => error.code(),
            };
            *codes.entry(code).or_default() += 1;
        }
    }
    // The changes reach all the checks, not only the first ones.
    for code in [
        "read",
        "damaged-xml",
        "document-no-database",
        "document-no-groups",
        "document-incomplete",
        "document-uuid",
        "document-protected-mark",
        "document-protected-value",
        "document-attachment",
        "document-element-in-value",
    ] {
        assert!(codes.contains_key(code), "{code}: {codes:?}");
    }
    assert_agrees(&mut harness, sample);
}

/// All changes, compared with another parser.
#[test]
#[ignore = "takes a minute; needs xmllint"]
fn hostile_changes_are_judged_like_another_parser_does() {
    let mut harness = Harness::new();
    let document = harness.document();
    let mut count = 0;
    for position in 0..document.len() {
        count += assert_agrees(&mut harness, changes(&document, position));
    }
    println!("{count} documents");
}

/// Whole parts of the document at other places, twice or not at all.
#[test]
fn parts_at_the_wrong_place() {
    let mut harness = Harness::new();
    let document = harness.document();
    let tags: Vec<usize> = document
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'<')
        .map(|(index, _)| index)
        .collect();
    let mut sample = Vec::new();
    for (index, start) in tags.iter().enumerate() {
        for end in tags[index..].iter().skip(1) {
            let part = &document[*start..*end];
            let doubled = [&document[..*end], part, &document[*end..]].concat();
            let missing = [&document[..*start], &document[*end..]].concat();
            for changed in [doubled, missing] {
                if sample.len() < 20_000 && (start + end) % 5 == 0 {
                    sample.push(changed.clone());
                }
                if let Ok((database, _)) = harness.read(changed)
                    && (start * 7 + end) % 11 == 0
                {
                    assert_lasts(&database, &format!("{start} {end}"));
                }
            }
        }
    }
    assert_agrees(&mut harness, sample);
}

/// A document type is passed over. It cannot define anything.
#[test]
fn entities_are_never_resolved() {
    let body = |name: &str| with_group(&format!("<Name>{name}</Name>"));
    let types = [
        "<!DOCTYPE KeePassFile>",
        "<!DOCTYPE KeePassFile SYSTEM \"file:///etc/hostname\">",
        "<!DOCTYPE KeePassFile PUBLIC \"x\" 'http://example.org/x.dtd'>",
        "<!DOCTYPE KeePassFile [<!ENTITY e \"text\">]>",
        "<!DOCTYPE KeePassFile [<!ENTITY e SYSTEM \"file:///etc/hostname\">]>",
        "<!DOCTYPE KeePassFile [<!ENTITY % p SYSTEM \"file:///etc/hostname\"> %p;]>",
        "<!DOCTYPE KeePassFile [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">\
         <!ENTITY e \"&b;&b;&b;&b;&b;&b;&b;&b;\">]>",
        "<!DOCTYPE KeePassFile [<!ENTITY e \"&e;\">]>",
        "<!DOCTYPE KeePassFile [<!ENTITY amp \"wrong\"><!ATTLIST Name x CDATA \"default\">]>",
    ];
    for document_type in types {
        let (database, remarks) = read(&format!("{document_type}{}", body("a&amp;b"))).unwrap();
        assert_eq!(remarks, Remarks::default());
        assert_eq!(database.root.groups[0].name(), "a&b");
        for reference in ["&e;", "&p;", "%p;&e;", "<x a=\"&e;\"/>"] {
            let error = read(&format!("{document_type}{}", body(reference))).err();
            assert_eq!(error, Some(Error::Damaged(Damage::Xml)), "{reference}");
        }
    }
    for reference in [
        "&#0;",
        "&#x0;",
        "&#xD800;",
        "&#xFFFE;",
        "&#x110000;",
        "&#99999999999999999999;",
        "&#;",
        "&#x;",
        "&;",
        "&",
        "&amp",
        "&AMP;",
        "&nbsp;",
        "&#-1;",
        "&#+65;",
        "&# 65;",
        "&amp ;",
    ] {
        let error = read(&body(reference)).err();
        assert_eq!(error, Some(Error::Damaged(Damage::Xml)), "{reference}");
    }
}

/// The deepest tree that is allowed, and in it everything that can be deep.
#[test]
fn the_deepest_tree_needs_little_stack() {
    let run = || {
        let secret = "<S Protected=\"True\">[[deep secret]]</S>";
        let unknown = |depth: usize| "<a b=\"1\">".repeat(depth) + secret + &"</a>".repeat(depth);
        let entry = |unknown: &str| {
            format!("<Entry>{unknown}<History><Entry>{unknown}</Entry></History></Entry>")
        };
        // The file and its root are two elements, the innermost entry with
        // its history three.
        let entries = entry(&unknown(1023 - 2 - 256 - 3));
        let groups = "<Group>".repeat(256) + &entries + &"</Group>".repeat(256);
        let document = format!("<KeePassFile><Root>{groups}</Root></KeePassFile>");
        let (database, _) = read(&document).unwrap();
        assert_eq!(database.groups().count(), 256);
        let copy = database.clone();
        assert!(copy == database);
        assert!(!format!("{database:?}").contains("deep secret"));
        assert!(!format!("{database:#?}").contains("deep secret"));
        let written = write_with(&database);
        drop(database);
        assert!(written.0.matches("deep secret").count() == 2);
        assert!(write_with(&copy) == written);
        let last = copy.entries().last().unwrap().uuid();
        let mut copy = copy;
        assert!(copy.entry_mut(last).is_some());
        drop(copy);
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    thread.spawn(run).unwrap().join().unwrap();
}

/// A document with very much of one thing: its name, the document with an `@`
/// for the place, and the text for each number that is put there.
struct Kind {
    name: &'static str,
    frame: String,
    part: Box<dyn Fn(usize) -> String>,
}

fn uuid(number: usize) -> String {
    let mut bytes = [1; 16];
    bytes[..8].copy_from_slice(&number.to_le_bytes());
    STANDARD.encode(bytes)
}

/// All kinds. `size` is the size of the document, for those that depend on
/// it.
fn kinds(size: usize) -> Vec<Kind> {
    let mut kinds = Vec::new();
    let mut add = |name, frame: String, part: Box<dyn Fn(usize) -> String>| {
        kinds.push(Kind { name, frame, part });
    };
    // The same text again and again. Short ones are put together, so that
    // the document is made quickly.
    let same = |part: &'static str| {
        let many = part.repeat(1 + 1000 / part.len());
        Box::new(move |_| many.clone()) as Box<dyn Fn(usize) -> String>
    };
    let reference = "<Binary><Key/><Value Ref=\"1\"/></Binary>";
    let list = "<Binaries><Binary ID=\"1\">AAAA</Binary></Binaries>";
    let entry = with_entry("@");
    let group = with_group("@");
    let name = with_group("<Name>@</Name>");
    let value = with_group("<Name a='@'/>");

    add("empty groups", group.clone(), same("<Group/>"));
    add("nested groups", group.clone(), same("<Group>"));
    add(
        "groups with identifiers",
        group.clone(),
        Box::new(|number| format!("<Group><UUID>{}</UUID></Group>", uuid(number))),
    );
    add(
        "entries with the same identifier",
        group.clone(),
        same("<Entry><UUID>AQEBAQEBAQEBAQEBAQEBAQ==</UUID></Entry>"),
    );
    add("empty entries", group.clone(), same("<Entry/>"));
    add(
        "empty versions",
        with_entry("<History>@</History>"),
        same("<Entry/>"),
    );
    add(
        "empty fields",
        entry.clone(),
        same("<String><Key/><Value/></String>"),
    );
    add(
        "fields with names",
        entry.clone(),
        Box::new(|number| format!("<String><Key>{number}</Key><Value>x</Value></String>")),
    );
    add(
        "protected fields",
        entry.clone(),
        same("<String><Key/><Value Protected=\"True\"/></String>"),
    );
    add(
        "attachments without content",
        entry.clone(),
        same(reference),
    );
    add(
        "attachments with the same content",
        entry.replace("<Meta>", &format!("<Meta>{list}")),
        same(reference),
    );
    add(
        "attachments with their own content",
        entry.clone(),
        same("<Binary><Key/><Value>AAAA</Value></Binary>"),
    );
    add(
        "attachments with different contents",
        entry.clone(),
        Box::new(|number| format!("<Binary><Key/><Value>{}</Value></Binary>", uuid(number))),
    );
    add(
        "list of attachments",
        with_meta("<Binaries>@</Binaries>"),
        Box::new(|number| format!("<Binary ID=\"{number}\"/>")),
    );
    add(
        "associations",
        with_entry("<AutoType>@</AutoType>"),
        same("<Association/>"),
    );
    add(
        "items",
        with_meta("<CustomData>@</CustomData>"),
        same("<Item/>"),
    );
    add(
        "items with names",
        with_meta("<CustomData>@</CustomData>"),
        Box::new(|number| format!("<Item><Key>{number}</Key></Item>")),
    );
    add(
        "icons",
        with_meta("<CustomIcons>@</CustomIcons>"),
        same("<Icon/>"),
    );
    add(
        "icons that are missing",
        group.clone(),
        Box::new(|number| {
            format!(
                "<Group><CustomIconUUID>{}</CustomIconUUID></Group>",
                uuid(number)
            )
        }),
    );
    add(
        "deleted objects",
        with_meta("").replace("</Root>", "<DeletedObjects>@</DeletedObjects></Root>"),
        Box::new(|number| {
            format!(
                "<DeletedObject><UUID>{}</UUID><DeletionTime/></DeletedObject>",
                uuid(number)
            )
        }),
    );
    add("repeated elements", group.clone(), same("<Name>a</Name>"));
    add(
        "repeated elements with attributes",
        group.clone(),
        same("<Name a=\"\"/>"),
    );
    add("repeated times", group.clone(), same("<Times/>"));
    add(
        "repeated lists of versions",
        entry.clone(),
        same("<History><Entry/></History>"),
    );
    add(
        "repeated lists of items",
        entry.clone(),
        same("<CustomData><Item/></CustomData>"),
    );
    add(
        "repeated lists of associations",
        entry.clone(),
        same("<AutoType><Association/></AutoType>"),
    );
    add(
        "repeated lists of icons",
        with_meta("@"),
        same("<CustomIcons><Icon/></CustomIcons>"),
    );
    add("unknown elements", group.clone(), same("<a/>"));
    add("nested unknown elements", group.clone(), same("<a>"));
    add("end tags", group.clone(), same("</a>"));
    add(
        "attributes",
        with_group("<Name @/>"),
        Box::new(|number| format!("a{number}='' ")),
    );
    add(
        "attributes with one name",
        with_group("<Name @/>"),
        same("a='' "),
    );
    add("a long name", with_group("<@/>"), same("a"));
    add(
        "a long name of an attribute",
        with_group("<Name @=''/>"),
        same("a"),
    );
    add("a long value of an attribute", value.clone(), same("\t"));
    add("a long text", name.clone(), same("a"));
    add("a long text of line ends", name.clone(), same("\r"));
    add(
        "a long tag that does not end",
        with_group("<Name @"),
        same(" "),
    );
    add("references", name.clone(), same("&#65;"));
    add("references in an attribute", value, same("&#65;"));
    add(
        "a reference that does not end",
        with_group("<Name>&@</Name>"),
        same("a"),
    );
    add("many ampersands", name.clone(), same("&"));
    add("sections", name, same("<![CDATA[]]>"));
    add("comments", group.clone(), same("<!---->"));
    add("a comment of dashes", with_group("<!--@-->"), same("-"));
    add("instructions", group.clone(), same("<?a?>"));
    add("pieces of unknown text", group.clone(), same("x<!---->"));
    add("white space", group, same(" \n"));
    add(
        "white space behind the end",
        with_group("") + "@",
        same("\n"),
    );
    add(
        "definitions",
        "<!DOCTYPE a [@]>".to_owned() + &with_group(""),
        same("<!ENTITY a \"&a;&a;\">"),
    );
    add(
        "a definition that does not end",
        "<!DOCTYPE a [@".to_owned(),
        same("<!ENTITY a \""),
    );
    add("brackets", "@".to_owned(), same("<"));
    add(
        "a value with white space",
        with_meta("<CustomIcons><Icon><Data>@</Data></Icon></CustomIcons>"),
        same("A \n\t"),
    );
    // Each is unpacked to as much as the whole document.
    let bomb = STANDARD.encode(forge::gzip(&vec![0; size]));
    add(
        "bombs",
        with_meta("<Binaries>@</Binaries>"),
        Box::new(move |number| {
            format!("<Binary ID=\"{number}\" Compressed=\"True\">{bomb}</Binary>")
        }),
    );
    kinds
}

impl Kind {
    /// The document, made without a second copy of it: the memory for the
    /// tests should not hide what the program needs.
    fn document(&self, size: usize) -> Vec<u8> {
        let (head, tail) = self.frame.split_once('@').unwrap();
        let mut out = Vec::with_capacity(size + (2 << 20));
        out.extend_from_slice(head.as_bytes());
        let mut number = 0;
        while out.len() < size {
            out.extend_from_slice((self.part)(number).as_bytes());
            number += 1;
        }
        out.extend_from_slice(tail.as_bytes());
        out
    }
}

/// Reads a large document and writes it again. Returns what happened.
fn there_and_back(harness: &mut Harness, document: Vec<u8>) -> &'static str {
    match harness.read(document) {
        Ok((database, _)) => match xml::write(&database, &Limits::DESKTOP) {
            Ok(_) => "opened",
            Err(error) => error.code(),
        },
        Err(error) => error.code(),
    }
}

/// How long this thread has computed. The time that has passed would count what
/// other programs do as well: a computer that is busy with them can take many
/// times as long. Where the system does not tell it, that has to do.
fn computed(start: Instant) -> Duration {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let told = told.and_then(|text| text.split_whitespace().next()?.parse().ok());
    told.map_or_else(|| start.elapsed(), Duration::from_nanos)
}

/// The time grows with the size and not faster. Every document is a few
/// hundred KiB, for which something quadratic already takes minutes.
#[test]
fn very_much_of_one_thing() {
    const SIZE: usize = 400_000;
    let mut harness = Harness::new();
    let mut codes = BTreeSet::new();
    for kind in kinds(SIZE) {
        let document = kind.document(SIZE);
        let start = Instant::now();
        let before = computed(start);
        codes.insert(there_and_back(&mut harness, document));
        let elapsed = computed(start).saturating_sub(before);
        assert!(
            elapsed < Duration::from_secs(5),
            "{}: {elapsed:?}",
            kind.name
        );
    }
    for code in ["opened", "limit-exceeded", "damaged-xml"] {
        assert!(codes.contains(code), "{codes:?}");
    }
}

/// Memory for a child process: the largest document, the largest content, and
/// what is needed besides them.
const ADDRESS_SPACE: u64 = 2 << 30;
const ATTEMPT: &str = "hostile::hostile_attempt";

/// The child process: reads and writes one document and says how it went.
#[test]
#[ignore = "started by another test"]
fn hostile_attempt() {
    let Ok(path) = std::env::var(FILE_VARIABLE) else {
        return;
    };
    let order = std::fs::read_to_string(path).unwrap();
    let (size, name) = order.split_once(' ').unwrap();
    let size = size.parse::<usize>().unwrap() << 20;
    let kinds = kinds(size);
    let kind = kinds.iter().find(|kind| kind.name == name).unwrap();
    let document = kind.document(size);
    report(there_and_back(&mut Harness::new(), document));
}

/// Every kind with sizes up to the largest payload, each in a process of its
/// own.
#[test]
#[ignore = "takes minutes; needs prlimit and an optimised build"]
fn hostile_documents_in_processes_of_their_own() {
    let mut bad = Vec::new();
    println!("\nname, MiB: result, MiB of memory, seconds");
    for kind in kinds(1) {
        for size in [8, 64, 500] {
            let path = scratch_file("order");
            std::fs::write(&path, format!("{size} {}", kind.name)).unwrap();
            let attempt = attempt(ATTEMPT, &path, ADDRESS_SPACE);
            let line = format!(
                "{}, {size}: {}, {}, {:.1}",
                kind.name, attempt.code, attempt.peak, attempt.seconds
            );
            println!("{line}");
            if attempt.code.chars().any(char::is_uppercase) {
                bad.push(line);
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A limit that is reached says which one it is.
#[test]
fn the_limits_have_names() {
    let mut harness = Harness::new();
    let large = |name: &str| {
        let kinds = kinds(1 << 20);
        let kind = kinds.iter().find(|kind| kind.name == name).unwrap();
        kind.document(1 << 20)
    };
    let mut limit = |name: &str| match harness.read(large(name)) {
        Err(Error::LimitExceeded { limit, .. }) => limit,
        other => panic!("{name}: {:?}", other.map(|_| ())),
    };
    assert_eq!(limit("nested groups"), LimitKind::GroupDepth);
    assert_eq!(limit("nested unknown elements"), LimitKind::ElementDepth);
    let (_, remarks) = harness.read(large("attachments without content")).unwrap();
    assert!(remarks.attachments_without_content > 1000);
}
