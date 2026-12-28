//! Brings two decrypted documents into the same form and finds the first
//! difference.
//!
//! The same content looks different in KDBX 3.1, in KDBX 4 and in an export:
//! times are written in another way, and attachments lie elsewhere.

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use crate::{
    forge::gunzip,
    xml::{self, Node},
};

/// Whether the attachment should be protected in memory, and its content.
pub(crate) type Binary = (bool, Vec<u8>);

pub(crate) fn is_time(name: &str) -> bool {
    matches!(
        name,
        "CreationTime"
            | "LastModificationTime"
            | "LastAccessTime"
            | "ExpiryTime"
            | "DeletionTime"
            | "LocationChanged"
            | "SettingsChanged"
            | "DatabaseNameChanged"
            | "DatabaseDescriptionChanged"
            | "DefaultUserNameChanged"
            | "MasterKeyChanged"
            | "RecycleBinChanged"
            | "EntryTemplatesGroupChanged"
    )
}

/// Seconds since the start of the year 1 for a time such as
/// `2020-01-02T03:04:05Z`.
fn seconds(text: &str) -> Option<i64> {
    let number = |range: core::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    if text.len() != 20 || !text.ends_with('Z') {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    // Days in the proleptic Gregorian calendar, with a year that starts in
    // March so that the leap day is its last one.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 306;
    Some(days * 86_400 + number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?)
}

/// Writes the times of a document of KDBX 3.1 or an export as KDBX 4 stores
/// them.
pub(crate) fn times_to_kdbx_4(tree: &mut Node) {
    tree.visit_mut(&mut |node| {
        if is_time(&node.name)
            && let Some(seconds) = seconds(&node.text)
        {
            node.text = STANDARD.encode(seconds.to_le_bytes());
        }
    });
}

/// Removes the attachments from a document of KDBX 3.1 or an export and
/// returns them in the order of their numbers.
pub(crate) fn take_binaries(tree: &mut Node) -> Vec<Binary> {
    let mut out = Vec::new();
    tree.visit_mut(&mut |node| {
        if node.name != "Meta" {
            return;
        }
        for binary in node.child("Binaries").iter().flat_map(|all| &all.children) {
            let mut data = STANDARD.decode(binary.text.trim()).expect("Base64");
            if binary.flag("Compressed") && !data.is_empty() {
                data = gunzip(&data);
            }
            let id: usize = binary.attr("ID").and_then(|id| id.parse().ok()).unwrap();
            assert_eq!(id, out.len(), "the numbers have no gaps");
            let protected = binary.flag("Protected") || binary.flag("ProtectInMemory");
            out.push((protected, data));
        }
        node.children.retain(|child| child.name != "Binaries");
    });
    out
}

/// Removes everything that only depends on the form of the document.
pub(crate) fn normalise(mut tree: Node) -> Node {
    times_to_kdbx_4(&mut tree);
    tree.visit_mut(&mut |node| {
        // The hash belongs to a file and not to its content.
        node.children
            .retain(|child| child.name != "HeaderHash" && child.name != "Binaries");
        // A set without an order. The other program writes it in another one
        // every time, and two items are renewed whenever it writes, even in an
        // export.
        if node.name == "CustomData" {
            node.children.retain(|item| {
                !["_LAST_MODIFIED", "KPXC_RANDOM_SLUG"].contains(&item.child_text("Key"))
            });
            node.children
                .sort_by(|a, b| a.child_text("Key").cmp(b.child_text("Key")));
        }
        // An export names the flag for protected values differently.
        for (name, value) in &mut node.attrs {
            if name == "ProtectInMemory" {
                *name = "Protected".into();
            }
            if name == "Protected" {
                value.make_ascii_lowercase();
            }
        }
        node.attrs
            .retain(|(name, value)| !(name == "Protected" && value == "false"));
        node.attrs.sort();
    });
    // After the items above are gone.
    tree.visit_mut(&mut |node| {
        node.children
            .retain(|child| child.name != "CustomData" || !child.children.is_empty());
    });
    tree
}

/// Fails if a document is not the one that `keepassxc-cli` has exported. The
/// export numbers the attachments anew and, for KDBX 4, leaves out their
/// contents, so the numbers are not compared; the attachments have tests of
/// their own.
pub(crate) fn assert_same_as_export(what: &str, document: &Node, export: &[u8]) {
    let export = without_numbers(xml::parse(export));
    assert_same(what, &without_numbers(document.clone()), &export);
}

fn without_numbers(tree: Node) -> Node {
    let mut tree = normalise(tree);
    tree.visit_mut(&mut |node| node.attrs.retain(|(name, _)| name != "Ref"));
    tree
}

/// Fails if two exports of `keepassxc-cli` say something else. Two times are
/// left out: the one for the last change of the settings, which only KDBX 4
/// has, and those of custom data, where the tool puts the time of the export
/// if there is none.
pub(crate) fn assert_same_exports(what: &str, left: &[u8], right: &[u8]) {
    let prepare = |export: &[u8]| {
        let mut tree = without_numbers(xml::parse(export));
        tree.visit_mut(&mut |node| {
            let is_item = node.name == "Item";
            node.children.retain(|child| {
                child.name != "SettingsChanged"
                    && !(is_item && child.name == "LastModificationTime")
            });
        });
        tree
    };
    assert_same(what, &prepare(left), &prepare(right));
}

/// Fails with the path of the first difference.
pub(crate) fn assert_same(what: &str, left: &Node, right: &Node) {
    if let Some(difference) = first_difference(left, right) {
        panic!("{what}: {difference}");
    }
}

pub(crate) fn first_difference(left: &Node, right: &Node) -> Option<String> {
    let name = &left.name;
    if left.name != right.name {
        return Some(format!("<{name}> became <{}>", right.name));
    }
    if left.attrs != right.attrs {
        return Some(format!("<{name}> {:?} {:?}", left.attrs, right.attrs));
    }
    if left.text != right.text {
        let short = |text: &str| text.chars().take(60).collect::<String>();
        let (left, right) = (short(&left.text), short(&right.text));
        return Some(format!("<{name}> {left:?} {right:?}"));
    }
    let names = |node: &Node| {
        let names = node.children.iter().map(|child| child.name.as_str());
        names.collect::<Vec<_>>().join(" ")
    };
    if left.children.len() != right.children.len() {
        return Some(format!(
            "<{name}> has [{}] and [{}]",
            names(left),
            names(right)
        ));
    }
    let children = left.children.iter().zip(&right.children);
    children
        .filter_map(|(left, right)| first_difference(left, right))
        .map(|difference| format!("{name}/{difference}"))
        .next()
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let hash = Sha256::digest(data);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn times_are_counted_from_the_year_one() {
    assert_eq!(seconds("0001-01-01T00:00:00Z"), Some(0));
    assert_eq!(seconds("0001-12-31T23:59:59Z"), Some(365 * 86_400 - 1));
    // 719162 days before the start of 1970.
    assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(719_162 * 86_400));
    assert_eq!(
        seconds("2020-02-29T12:30:01Z"),
        Some((719_162 + 18_321) * 86_400 + 45_001)
    );
}
