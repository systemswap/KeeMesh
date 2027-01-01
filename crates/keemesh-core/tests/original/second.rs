//! What `keepassxc-cli` makes of a document of this program.
//!
//! [`lost`] names everything that says something, that the format knows, and
//! that the other program does not have or has with another content. The ways
//! in which it is known to differ are written down here, nowhere else
//! (TEST-03).

use std::collections::BTreeMap;

use crate::{
    judge::{in_xml, is_known},
    xml::Node,
};

/// The UUID of zeros, which means "none".
const ZERO: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

/// Elements that name another object. If there is no such object, it writes
/// zeros, or leaves out the group before the last move.
const REFERENCES: [&str; 6] = [
    "RecycleBinUUID",
    "EntryTemplatesGroup",
    "LastSelectedGroup",
    "LastTopVisibleGroup",
    "LastTopVisibleEntry",
    "PreviousParentGroup",
];

/// The text in a form in which both can be compared.
fn text(node: &Node) -> String {
    let text = node.text.replace("\r\n", "\n").replace('\r', "\n");
    // It writes no control characters into XML, not even those that XML allows.
    let is_control = |c| matches!(c, '\u{7F}'..='\u{84}' | '\u{86}'..='\u{9F}');
    let text = text.replace(|c| !in_xml(c) || is_control(c), "");
    // It takes this character at the start for a mark of the encoding.
    let text = text.trim_start_matches('\u{FEFF}');
    if node.name == "Tags" {
        // It separates them at tabs as well.
        let tags = text.split([';', ',', '\t']);
        let tags = tags.map(|tag| tag.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}'));
        let mut tags: Vec<&str> = tags.collect();
        tags.sort_unstable();
        tags.dedup();
        tags.retain(|tag| !tag.is_empty());
        return tags.join(";");
    }
    let lower = text.to_ascii_lowercase();
    if ["true", "false", "null"].contains(&lower.as_str()) {
        return lower;
    }
    text.into()
}

/// What tells an element from others with the same name.
fn mark(node: &Node) -> Option<String> {
    match node.name.as_str() {
        "String" | "Binary" | "Item" => node.child("Key").map(text),
        "Group" | "Icon" | "DeletedObject" => node.child("UUID").map(text),
        "Association" => {
            let part = |name: &str| node.child(name).map(text).unwrap_or_default();
            Some([part("Window"), part("KeystrokeSequence")].join("\n"))
        }
        _ => None,
    }
}

/// Whether the other program is known to leave out or replace this element.
fn is_left_out(parent: &Node, child: &Node) -> bool {
    let has = |name: &str| parent.child(name).is_some_and(|other| other.text != ZERO);
    match child.name.as_str() {
        "Generator" | "MasterKeyChangeForceOnce" => true,
        // It knows either a standard icon or one of its own.
        "IconID" => has("CustomIconUUID") || child.text.parse::<u32>().is_ok_and(|n| n > 68),
        "QualityCheck" => text(child) == "true",
        "CustomIconUUID" => child.text == ZERO,
        _ => child.text.is_empty() && child.children.is_empty(),
    }
}

/// Everything in `ours` that `theirs` does not have: a document of
/// [`crate::judge::document`], or an export, which has no contents of attachments.
pub(crate) fn lost(ours: &Node, theirs: &Node) -> Vec<String> {
    let mut out = Vec::new();
    walk(ours, theirs, "", &mut out);
    out
}

fn walk(ours: &Node, theirs: &Node, path: &str, out: &mut Vec<String>) {
    let path = format!("{path}/{}", ours.name);
    let (left, right) = (text(ours), text(theirs));
    let is_nothing = REFERENCES.contains(&ours.name.as_str()) && right == ZERO;
    if left != right && !is_nothing {
        out.push(format!("{path}: {left:?} {right:?}"));
    }
    let is_protected = theirs.flag("Protected") || theirs.flag("ProtectInMemory");
    if path.ends_with("/String/Value") && ours.flag("Protected") != is_protected {
        out.push(format!("{path}: the protection"));
    }
    let mut places = BTreeMap::new();
    for child in &ours.children {
        if !is_known(&ours.name, &child.name) || is_left_out(ours, child) {
            continue;
        }
        let same = || theirs.children.iter().filter(|c| c.name == child.name);
        let id = child.child_text("UUID");
        let found = if let Some(own) = mark(child) {
            same().find(|other| mark(other).as_ref() == Some(&own))
        } else if child.name == "Entry" && ours.name != "History" {
            same().find(|other| other.child_text("UUID") == id)
        } else {
            let place: &mut usize = places.entry(child.name.as_str()).or_default();
            *place += 1;
            same().nth(*place - 1)
        };
        match found {
            Some(other) if child.name == "Binary" => {
                let hash = |node: &Node| {
                    let value = node.child_text("Value").split(' ').next();
                    value.unwrap_or_default().to_owned()
                };
                if !hash(other).is_empty() && hash(other) != hash(child) {
                    out.push(format!("{path}: the content of {:?}", mark(child)));
                }
            }
            Some(other) => walk(child, other, &path, out),
            None if child.name == "PreviousParentGroup" => {}
            None => out.push(format!("{path}: no {} {:?}", child.name, mark(child))),
        }
    }
}
