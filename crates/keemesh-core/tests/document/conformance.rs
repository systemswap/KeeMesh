//! The document against the schema of the format, `KDBX_XML.xsd`.
//!
//! `conformance.tsv` has a line for every element, every attribute and every
//! rule of the schema. It says which version of the format a file needs for it
//! and names the tests that prove it for reading and for writing. An element
//! that is used in two places has two lines. Where the schema itself comes
//! from is described in `schema.rs`.

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::{
    kdbx::{FormatVersion, Limits},
    xml as product,
};

use crate::{
    doc::{read_with, unlocked},
    roundtrip::SAVED,
    samples::CORPUS,
    schema::{assert_valid, has_xmllint, schema, violations},
    xml::{self, Node},
};

const TABLE: &str = include_str!("conformance.tsv");

/// A line of the table: type, how often, version, test for reading, test for
/// writing.
type Row = [&'static str; 5];

/// The lines by the path of the element.
fn rows() -> BTreeMap<&'static str, Row> {
    let mut rows = BTreeMap::new();
    for line in TABLE.lines().filter(|line| !line.starts_with('#')) {
        let parts: Vec<&str> = line.split('\t').collect();
        let [path, kind, occurs, version, read, write] = parts[..] else {
            panic!("not six columns: {line}");
        };
        let before = rows.insert(path, [kind, occurs, version, read, write]);
        assert!(before.is_none(), "twice: {path}");
    }
    rows
}

/// The elements, attributes and rules that a schema declares, each with its
/// type and how often it can occur.
struct Declared<'a> {
    schema: &'a Node,
    out: BTreeMap<String, (String, String)>,
}

impl Declared<'_> {
    fn find(&self, kind: &str, name: &str) -> &Node {
        let all = self.schema.children.iter();
        all.filter(|node| node.name == kind)
            .find(|node| node.attr("name") == Some(name))
            .unwrap_or_else(|| panic!("{kind} {name}"))
    }

    fn add(&mut self, path: &str, kind: &str, occurs: &str) {
        let before = self.out.insert(path.into(), (kind.into(), occurs.into()));
        assert!(before.is_none(), "declared twice: {path}");
    }

    fn walk(&mut self, node: &Node, path: &str) {
        for child in &node.children {
            let name = child.attr("name").unwrap_or_default();
            let below = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}/{name}")
            };
            match child.name.as_str() {
                "xs:element" => {
                    let least = child.attr("minOccurs").unwrap_or("1");
                    let most = child.attr("maxOccurs").unwrap_or("1");
                    let occurs = match (least, most) {
                        ("1", "1") => "1",
                        ("0", "1") => "0..1",
                        ("0", "unbounded") => "0..n",
                        other => panic!("{below}: {other:?}"),
                    };
                    self.add(&below, child.attr("type").unwrap_or("-"), occurs);
                    self.walk(child, &below);
                }
                "xs:attribute" => {
                    let occurs = match child.attr("use") {
                        Some("required") => "1",
                        _ => "0..1",
                    };
                    let below = format!("{path}/@{name}");
                    self.add(&below, child.attr("type").unwrap(), occurs);
                }
                "xs:group" | "xs:attributeGroup" => {
                    let used = self.find(&child.name, child.attr("ref").unwrap()).clone();
                    self.walk(&used, path);
                }
                "xs:key" | "xs:keyref" => self.add(name, &child.name, "-"),
                _ => self.walk(child, path),
            }
        }
    }
}

fn declared(schema: &Node) -> BTreeMap<String, (String, String)> {
    let mut declared = Declared {
        schema,
        out: BTreeMap::new(),
    };
    for node in &schema.children {
        match node.name.as_str() {
            "xs:element" => {
                let top = Node {
                    children: vec![node.clone()],
                    ..Node::default()
                };
                declared.walk(&top, "");
            }
            "xs:complexType" => declared.walk(node, node.attr("name").unwrap()),
            // Followed where they are used, or only the form of a value.
            "xs:group" | "xs:attributeGroup" | "xs:simpleType" | "xs:annotation" => {}
            other => panic!("the schema has something new: {other}"),
        }
    }
    declared.out
}

/// The table has exactly the lines of the schema.
#[test]
fn the_table_is_complete() {
    let rows = rows();
    let count = |filter: &dyn Fn(&str) -> bool| rows.keys().filter(|path| filter(path)).count();
    let is_rule = |path: &str| rows[path][1] == "-";
    assert_eq!(count(&|path| path.contains('@')), 6);
    assert_eq!(count(&is_rule), 4);
    assert_eq!(count(&|path| !path.contains('@') && !is_rule(path)), 103);

    let Some(path) = schema() else { return };
    let schema = xml::parse(&std::fs::read(path).expect("the schema"));
    let expected = declared(&schema);
    let found: BTreeMap<String, (String, String)> = rows
        .iter()
        .map(|(path, row)| ((*path).into(), (row[0].into(), row[1].into())))
        .collect();
    for (path, declaration) in &expected {
        assert_eq!(found.get(path), Some(declaration), "{path}");
    }
    assert_eq!(found.len(), expected.len());
}

/// The text of a test in the files of this folder.
fn source_of(test: &str) -> &'static str {
    let (module, name) = test.split_once("::").expect("module and name");
    let source = match module {
        "elements" => include_str!("elements.rs"),
        "keep" => include_str!("keep.rs"),
        "refuse" => include_str!("refuse.rs"),
        other => panic!("the module {other}"),
    };
    let start = format!("#[test]\nfn {name}() {{\n");
    let (_, body) = source
        .split_once(&start)
        .unwrap_or_else(|| panic!("there is no test {test}"));
    body.split_once("\n}\n").expect("the end of the test").0
}

/// Every line names two tests that exist and that have the element or the
/// attribute in their text.
#[test]
fn every_line_has_its_tests() {
    for (path, [_, occurs, _, read, write]) in rows() {
        for test in [read, write] {
            let source = source_of(test);
            let name = path.rsplit('/').next().unwrap();
            let is_named = match name.strip_prefix('@') {
                Some(name) => source.contains(&format!("{name}=")),
                None => {
                    source.contains(&format!("<{name}")) || source.contains(&format!("</{name}>"))
                }
            };
            assert!(is_named || occurs == "-", "{path} is not in {test}");
        }
    }
}

/// The line of an element and what the paths of its children begin with.
/// `None` is unknown content.
fn place(rows: &BTreeMap<&str, Row>, node: &Node, prefix: &str) -> Option<(String, String)> {
    let path = if prefix.is_empty() {
        node.name.clone()
    } else {
        format!("{prefix}/{}", node.name)
    };
    let row = rows.get(path.as_str())?;
    // Below an element with a named type the paths begin with that type.
    let is_named = rows
        .keys()
        .any(|path| path.split('/').next() == Some(row[0]));
    let below = if is_named {
        row[0].to_owned()
    } else {
        path.clone()
    };
    Some((path, below))
}

/// Which lines of the table a document uses.
fn uses(rows: &BTreeMap<&str, Row>, node: &Node, prefix: &str, out: &mut BTreeSet<String>) {
    let Some((path, below)) = place(rows, node, prefix) else {
        return;
    };
    for (name, _) in &node.attrs {
        out.insert(format!("{below}/@{name}"));
    }
    for child in &node.children {
        uses(rows, child, &below, out);
    }
    out.insert(path);
}

/// Removes the elements of these lines.
fn remove(rows: &BTreeMap<&str, Row>, node: &mut Node, prefix: &str, lines: &BTreeSet<&str>) {
    let Some((_, below)) = place(rows, node, prefix) else {
        return;
    };
    node.children.retain(|child| {
        place(rows, child, &below).is_none_or(|(path, _)| !lines.contains(path.as_str()))
    });
    for child in &mut node.children {
        remove(rows, child, &below, lines);
    }
}

/// Everything that came after KDBX 4.0, each once. The previous group of a
/// moved object is no reason for a newer version.
const NEWER: &str = "<KeePassFile><Meta>\
     <CustomIcons><Icon><UUID>aWNvbi0tLS0tLS0tLS0tMQ==</UUID><Data>AAAA</Data>\
     <Name>Example</Name><LastModificationTime>AAAAAAAAAAA=</LastModificationTime>\
     </Icon></CustomIcons><CustomData><Item><Key>Example</Key><Value>1</Value>\
     <LastModificationTime>AAAAAAAAAAA=</LastModificationTime></Item></CustomData></Meta>\
     <Root><Group><UUID>dG9wLWdyb3VwLS0tLS0tMQ==</UUID><Tags>example</Tags>\
     <PreviousParentGroup>dG9wLWdyb3VwLS0tLS0tMQ==</PreviousParentGroup>\
     <Entry><UUID>ZW50cnktLS0tLS0tLS0tMQ==</UUID><QualityCheck>False</QualityCheck>\
     <PreviousParentGroup>dG9wLWdyb3VwLS0tLS0tMQ==</PreviousParentGroup>\
     </Entry></Group></Root></KeePassFile>";

/// Every element that asks for a newer version of the format does so alone,
/// and without all of them the lowest version is enough (KDBX-01). A file with
/// too low a number would claim that older programs understand all of it.
#[test]
fn every_line_gets_the_version_it_asks_for() {
    let rows = rows();
    let whole = xml::parse(NEWER.as_bytes());
    let mut used = BTreeSet::new();
    uses(&rows, &whole, "", &mut used);
    let newer: BTreeSet<&str> = rows
        .iter()
        .filter(|(_, row)| row[2] != "4.0")
        .map(|(path, _)| *path)
        .collect();
    let version_without = |lines: &BTreeSet<&str>| {
        let mut document = whole.clone();
        remove(&rows, &mut document, "", lines);
        let document = String::from_utf8(xml::write(&document)).unwrap();
        let (database, remarks) = read_with(&document, &[]).unwrap();
        assert_eq!(remarks.unknown_content, 0);
        product::version_for(&database, FormatVersion::V4_0)
    };
    assert_eq!(version_without(&newer), FormatVersion::V4_0);
    for line in &newer {
        assert!(used.contains(*line), "{line} is not in the document");
        let mut others = newer.clone();
        others.remove(line);
        let version = version_without(&others);
        let version = format!("{}.{}", version.major, version.minor);
        assert_eq!(version, rows[line][2], "{line}");
    }
}

/// What no file of the corpus has. The demand for a new master key is gone as
/// soon as there is one, and the mark `ProtectInMemory` is only for documents
/// outside of a file.
const GENERATED: &str = "<KeePassFile><Meta>\
     <MasterKeyChangeForceOnce>True</MasterKeyChangeForceOnce></Meta>\
     <Root><Group><UUID>dG9wLWdyb3VwLS0tLS0tMQ==</UUID>\
     <Entry><UUID>ZW50cnktLS0tLS0tLS0tMQ==</UUID>\
     <String><Key>PIN</Key><Value ProtectInMemory=\"True\">0000</Value></String>\
     </Entry></Group></Root></KeePassFile>";

/// The files of the tests contain everything that the schema knows, and
/// everything is still there after a file was saved.
#[test]
fn every_line_occurs_in_a_document() {
    let rows = rows();
    let of = |documents: Vec<&[u8]>| {
        let mut out = BTreeSet::new();
        for document in documents {
            uses(&rows, &xml::parse(document), "", &mut out);
        }
        out
    };
    let missing = |expected: &BTreeSet<String>, found: &BTreeSet<String>| {
        let missing: Vec<String> = expected.symmetric_difference(found).cloned().collect();
        assert_eq!(missing, [""; 0]);
    };
    let mut expected: BTreeSet<String> = rows
        .iter()
        .filter(|(_, row)| row[1] != "-")
        .map(|(path, _)| (*path).to_owned())
        .collect();
    let corpus = CORPUS.iter().map(|opened| opened.file.payload.xml.expose());
    let generated = unlocked(GENERATED, &[]);
    let generated = [generated.payload.xml.expose()];
    missing(&expected, &of(corpus.chain(generated).collect()));

    // Only for files of KDBX 3.1 or for documents outside of a file.
    for gone in [
        "TMeta/HeaderHash",
        "TMeta/Binaries",
        "TMeta/Binaries/Binary",
        "TProtectedBinaryDef/@ID",
        "TProtectedBinaryDef/@Compressed",
        "TProtectedBinaryDef/@Protected",
        "TProtectedString/Value/@ProtectInMemory",
    ] {
        assert!(expected.remove(gone), "{gone}");
    }
    let saved = SAVED.iter().map(|saved| saved.file.payload.xml.expose());
    let generated = written(GENERATED);
    missing(&expected, &of(saved.chain([&generated[..]]).collect()));
}

/// A document as it is after it was read and written.
fn written(document: &str) -> Vec<u8> {
    let (database, _) = read_with(document, &[]).unwrap();
    let document = product::write(&database, &Limits::DESKTOP).unwrap();
    document.xml.expose().to_vec()
}

/// What is written from the files of the corpus is what the schema asks for.
/// Three kinds of content are not, and none of them is in the corpus: unknown
/// content, references to icons that are missing, and values that nobody can
/// read. They are kept because they were there before.
#[test]
fn written_documents_are_valid() {
    let documents: Vec<(String, Vec<u8>)> = SAVED
        .iter()
        .map(|saved| {
            let document = saved.file.payload.xml.expose().to_vec();
            (saved.original.sample.name.clone(), document)
        })
        .collect();
    assert_valid(&documents);
    assert_valid(&[("generated".into(), written(GENERATED))]);
}

/// The tool does find what is wrong.
#[test]
fn the_check_against_the_schema_works() {
    let Some(schema) = schema() else { return };
    let good = "<KeePassFile><Meta></Meta><Root><Group><UUID>dG9wLWdyb3VwLS0tLS0tMQ==</UUID>\
                </Group></Root></KeePassFile>";
    let of = |document: String| violations(&schema, &[("one".into(), document.into_bytes())]);
    assert_eq!(of(good.into()), "");
    for bad in [
        good.replace("</UUID>", "</UUID><New/>"),
        good.replace("</UUID>", "</UUID><IsExpanded>true</IsExpanded>"),
        good.replace("</UUID>", "</UUID><Notes/><Name/>"),
    ] {
        let said = of(bad.clone());
        assert!(
            !has_xmllint() || said.contains("Schemas validity error"),
            "{bad}: {said}"
        );
    }
}
