//! Random documents, made of the names of the format, values that are easily
//! misunderstood, and content that nobody knows.
//!
//! The random databases of the other tests are what this program would write.
//! These documents are what others might write: elements that occur again,
//! marks and attributes anywhere, values that nobody can read, texts between
//! the elements, objects without an identifier. Whatever can be read has to
//! survive a save, and a save must not change what it means. The numbers are
//! the same in every run.

use std::collections::BTreeMap;

use keemesh_core::{
    Error,
    edit::is_same_content,
    file,
    kdbx::{Attachment, Limits, LockedFile},
    model::Database,
};

use crate::{
    doc::{CHEAP, ENTRY, INNER, OTHER, TOP, ZERO, content, read_with},
    models::Maker,
    random::expected,
};

/// Values for every element. Those in brackets are protected.
const VALUES: [&str; 64] = [
    "",
    " ",
    "  x ",
    "\n",
    "\t",
    "&#13;",
    "&#13;&#10;",
    "True",
    "False",
    "TRUE",
    "Null",
    "null",
    "0",
    "1",
    "-1",
    "+5",
    "007",
    "69",
    "2147483647",
    "2147483648",
    "-2147483649",
    "18446744073709551615",
    "18446744073709551616",
    "99999999999999999999999",
    "AAAAAAAAAAA=",
    "//////////8=",
    "AAAAAAAAAIA=",
    "/////////38=",
    "GDZX2w4AAAA=",
    "GDZX2w4AAAAAAA==",
    "GDZX",
    "2020-01-01T00:00:00Z",
    "2020-01-01T00:00:00+02:00",
    "0001-01-01T00:00:00Z",
    "9999-12-31T23:59:59Z",
    TOP,
    ENTRY,
    OTHER,
    ZERO,
    " AAAAAAAAAAAAAAAAAAAAAA== ",
    "#FF0000",
    "#ff0000",
    "red",
    "#12",
    "a,b;c;;a",
    "Title",
    "Password",
    "otp",
    "a&amp;b",
    "]]&gt;",
    "<![CDATA[<b> ]]>",
    "a<!-- c -->b",
    "<?pi x?>x",
    "\u{85}\u{2028}",
    "\u{FEFF}x",
    "\u{1F600}",
    "[[]]",
    "[[secret]]",
    "[[ \r\n\t ]]",
    "[[\0&#0;<x>\u{1}]]",
    "[[AAAAAAAAAAAAAAAAAAAAAA==]]",
    "[[ZW50cnktLS0tLS0tLS0tMQ==]]",
    "[[True]]",
    "[[5]]",
];

/// Attributes with their values. No element has two with the same name. The
/// numbers 0 and 1 belong to contents of the file, 1000 to none.
const ATTRIBUTES: [&str; 17] = [
    "a=\"1\"",
    "a=\"2\"",
    "a='x&#10;y'",
    "b=\"\"",
    "c=\"&#13;&lt;&quot;'\"",
    "c = '\"'",
    "xsi:nil=\"true\"",
    "ID=\"0\"",
    "Compressed=\"False\"",
    "Protected=\"False\"",
    "ProtectInMemory=\"True\"",
    "Ref=\"0\"",
    "Ref=\"1\"",
    "Ref=\"01\"",
    "Ref=\"5\"",
    "Ref=\"1000\"",
    "Ref=\"x\"",
];

const BETWEEN: [&str; 7] = [
    " ",
    "\n",
    "stray",
    "<!-- x -->",
    "<![CDATA[ ]]>",
    "&#32;",
    "\u{A0}",
];

/// What can stand in an element that has elements inside it. Names that are
/// there several times are chosen more often.
fn children(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "Meta" => &[
            "SettingsChanged",
            "DatabaseName",
            "DatabaseNameChanged",
            "DatabaseDescription",
            "DefaultUserName",
            "MaintenanceHistoryDays",
            "Color",
            "MasterKeyChanged",
            "MasterKeyChangeRec",
            "MasterKeyChangeForceOnce",
            "MemoryProtection",
            "CustomIcons",
            "RecycleBinEnabled",
            "RecycleBinUUID",
            "EntryTemplatesGroup",
            "HistoryMaxItems",
            "HistoryMaxSize",
            "LastSelectedGroup",
            "Binaries",
            "CustomData",
            "HeaderHash",
            "New",
        ],
        "Group" => &[
            "UUID",
            "Name",
            "Notes",
            "IconID",
            "CustomIconUUID",
            "Times",
            "IsExpanded",
            "DefaultAutoTypeSequence",
            "EnableAutoType",
            "EnableSearching",
            "LastTopVisibleEntry",
            "PreviousParentGroup",
            "Tags",
            "CustomData",
            "Entry",
            "Entry",
            "Entry",
            "Group",
            "New",
        ],
        "Entry" => &[
            "UUID",
            "IconID",
            "CustomIconUUID",
            "ForegroundColor",
            "BackgroundColor",
            "OverrideURL",
            "QualityCheck",
            "Tags",
            "PreviousParentGroup",
            "Times",
            "String",
            "String",
            "String",
            "Binary",
            "Binary",
            "AutoType",
            "CustomData",
            "History",
            "New",
        ],
        "Times" => &[
            "CreationTime",
            "LastModificationTime",
            "LastAccessTime",
            "ExpiryTime",
            "Expires",
            "UsageCount",
            "LocationChanged",
            "New",
        ],
        "AutoType" => &[
            "Enabled",
            "DataTransferObfuscation",
            "DefaultSequence",
            "Association",
            "New",
        ],
        "Association" => &["Window", "KeystrokeSequence", "New"],
        "MemoryProtection" => &[
            "ProtectTitle",
            "ProtectUserName",
            "ProtectPassword",
            "ProtectURL",
            "ProtectNotes",
            "New",
        ],
        "CustomIcons" => &["Icon", "New"],
        "Icon" => &["UUID", "Data", "Name", "LastModificationTime", "New"],
        "CustomData" => &["Item", "New"],
        "Item" => &["Key", "Value", "LastModificationTime", "New"],
        "History" => &["Entry", "Entry", "New"],
        "DeletedObjects" => &["DeletedObject", "New"],
        "DeletedObject" | "String" | "Binary" => &["New"],
        "New" => &["New", "Value", "Value", "String", "Entry", "Times", "UUID"],
        _ => return None,
    })
}

struct Document {
    maker: Maker,
    text: String,
}

impl Document {
    /// The text of a document and two contents of attachments.
    fn random(seed: u64) -> (String, [Attachment; 2]) {
        let mut document = Document {
            maker: Maker::new(seed, true),
            text: "<KeePassFile xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">".into(),
        };
        document.element("Meta", 0);
        document.text.push_str("<Root>");
        document.element("Group", 0);
        for _ in 0..document.maker.below(3) {
            document.element("DeletedObjects", 0);
        }
        document.text.push_str("</Root></KeePassFile>");
        let contents = [content("first", false), content("second", true)];
        (document.text, contents)
    }

    fn one_of(&mut self, all: &[&'static str]) -> &'static str {
        all[self.maker.below(all.len())]
    }

    fn attributes(&mut self) -> String {
        let mut found: BTreeMap<&str, &str> = BTreeMap::new();
        if self.maker.below(5) == 0 {
            for _ in 0..=self.maker.below(3) {
                let attribute = self.one_of(&ATTRIBUTES);
                let (name, _) = attribute.split_once('=').unwrap();
                found.insert(name.trim(), attribute);
            }
        }
        let all = found.into_values();
        all.map(|attribute| format!(" {attribute}")).collect()
    }

    /// An element with a value. A mark in the attributes says something else
    /// than the brackets, which would be an error.
    fn value(&mut self, name: &str, attributes: &str) {
        let value = match name {
            "UUID" if self.maker.below(30) != 0 => {
                self.one_of(&[ENTRY, OTHER, INNER, TOP, ZERO, ""])
            }
            _ => self.one_of(&VALUES),
        };
        let mut attributes = attributes.to_owned();
        if value.starts_with("[[") {
            attributes = attributes.replace(" Protected=\"False\"", "");
            attributes.push_str(" Protected=\"True\"");
        }
        let element = format!("<{name}{attributes}>{value}</{name}>");
        self.text.push_str(&element);
    }

    fn element(&mut self, name: &str, depth: usize) {
        let attributes = self.attributes();
        let children = children(name).filter(|_| depth < 14);
        let is_value = name == "New" && self.maker.below(2) == 0;
        let Some(children) = children.filter(|_| !is_value) else {
            return self.value(name, &attributes);
        };
        // On an object the mark means nothing. These are never in content that
        // nobody knows, where it would mean that the element is a secret.
        let is_object = matches!(
            name,
            "Meta" | "MemoryProtection" | "CustomIcons" | "Icon" | "Group" | "DeletedObjects"
        );
        let is_marked = is_object && self.maker.below(20) == 0;
        let attributes = if is_marked {
            attributes.replace(" Protected=\"False\"", "") + " Protected=\"True\""
        } else {
            attributes
        };
        self.text.push_str(&format!("<{name}{attributes}>"));
        let mut most = 7;
        // The parts without which nobody could read it.
        match name {
            "String" => {
                self.value("Key", "");
                self.value("Value", "");
                most = 2;
            }
            "Binary" => {
                self.value("Key", "");
                let content = self.one_of(&[
                    "<Value Ref=\"0\"></Value>",
                    "<Value Ref=\"1\"/>",
                    "<Value Ref=\"5\"/>",
                    "<Value Ref=\"1000\"/>",
                    "<Value>YWJj</Value>",
                    "<Value></Value>",
                ]);
                self.text.push_str(content);
                most = 2;
            }
            "DeletedObject" => {
                self.value("UUID", "");
                self.value("DeletionTime", "");
                most = 2;
            }
            _ => {}
        }
        for _ in 0..self.maker.below(most) {
            match self.one_of(children) {
                "Binaries" => self
                    .text
                    .push_str("<Binaries><Binary ID=\"5\">Zml2ZQ==</Binary></Binaries>"),
                child => self.element(child, depth + 1),
            }
            if self.maker.below(12) == 0 {
                let between = self.one_of(&BETWEEN);
                self.text.push_str(between);
            }
        }
        self.text.push_str(&format!("</{name}>"));
    }
}

/// The database after saving and opening.
fn again(database: &Database) -> Result<Database, Error> {
    let (settings, key) = &*CHEAP;
    let data = file::save(database, settings, key, &Limits::DESKTOP)?;
    let locked = LockedFile::read(&data, &Limits::DESKTOP)?;
    Ok(file::open(&locked, key, &Limits::DESKTOP)?.database)
}

/// Every document that can be read can be saved and opened again.
///
/// Three things differ after the first save, and none of them is content: the
/// name of the program that has written the file, the mark of a standard field
/// that the settings of the database want to be protected, and the mark of a
/// value with characters that XML cannot hold. After the second save nothing
/// differs any more.
fn try_documents(seeds: core::ops::Range<u64>) {
    let total = usize::try_from(seeds.end - seeds.start).unwrap();
    let mut read = 0;
    let mut refused: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in seeds {
        let (document, contents) = Document::random(seed);
        let first = match read_with(&document, &contents) {
            Ok((first, _)) => first,
            Err(error) => {
                *refused.entry(error.code()).or_default() += 1;
                continue;
            }
        };
        read += 1;
        let (same, _) = read_with(&document, &contents).unwrap();
        assert!(first == same, "{seed}: two openings differ\n{document}");
        let second = again(&first).unwrap_or_else(|error| panic!("{seed}: {error}\n{document}"));
        assert!(second == expected(&first), "{seed}: changed\n{document}");
        assert_eq!(first.entries().count(), second.entries().count());
        for (entry, saved) in first.entries().zip(second.entries()) {
            assert_eq!(entry.versions().count(), saved.versions().count());
            for (version, saved) in entry.versions().zip(saved.versions()) {
                let is_same = is_same_content(version, saved).unwrap();
                assert!(is_same, "{seed}: other content\n{document}");
            }
        }
        let third = again(&second).unwrap();
        assert!(third == second, "{seed}: changed again\n{document}");
    }
    println!("{read} documents were read, refused: {refused:?}");
    assert!(read * 10 > total * 8, "too few can be read: {refused:?}");
    // An identifier that nobody can read, which is no reason to guess one.
    assert!(refused.keys().all(|code| *code == "document-uuid"));
}

#[test]
fn random_documents_survive_a_save() {
    try_documents(0..1500);
}

#[test]
#[ignore = "takes minutes"]
fn many_random_documents_survive_a_save() {
    try_documents(1500..200_000 + 1500);
}
