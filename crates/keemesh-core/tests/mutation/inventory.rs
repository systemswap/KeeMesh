//! What a document contains, without its order: the way to see that nothing
//! gets lost, also in documents that no program would write.
//!
//! Two documents are compared as lists of single facts such as "there is a
//! `Notes` with this text". The few things that the program changes on
//! purpose are named here, and nothing else.

use std::collections::BTreeMap;

use base64::{
    Engine,
    alphabet::STANDARD as ALPHABET,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig, general_purpose::STANDARD},
};
use keemesh_core::{crypto::InnerStream, kdbx::UnlockedFile, model::Time, xml::Remarks};

use crate::{
    compare,
    forge::gunzip,
    xml::{self, Node},
};

/// Elements with bytes in Base64. The same bytes can be written with spaces
/// and with meaningless bits in the last character.
const BYTES: [&str; 9] = [
    "UUID",
    "CustomIconUUID",
    "RecycleBinUUID",
    "EntryTemplatesGroup",
    "LastSelectedGroup",
    "LastTopVisibleGroup",
    "LastTopVisibleEntry",
    "PreviousParentGroup",
    "Data",
];

/// The identifier of zeros. It says that there is none.
const NONE: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &ALPHABET,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

/// Single facts and how often each of them holds.
pub(crate) type Facts = BTreeMap<String, usize>;

/// The same value in one spelling.
fn canonical(name: &str, text: &str) -> String {
    let trimmed = text.trim_matches([' ', '\t', '\r', '\n']);
    if compare::is_time(name)
        && let Some(time) = Time::parse_iso(trimmed)
    {
        return STANDARD.encode(time.seconds().to_le_bytes());
    }
    if (BYTES.contains(&name) || compare::is_time(name))
        && let Ok(bytes) = LENIENT.decode(dense(text))
    {
        return STANDARD.encode(bytes);
    }
    if let Ok(number) = trimmed.parse::<i128>() {
        return number.to_string();
    }
    if matches!(name, "EnableAutoType" | "EnableSearching") {
        return match trimmed.to_ascii_lowercase().as_str() {
            "null" => "Null".into(),
            "true" => "True".into(),
            "false" => "False".into(),
            _ => text.into(),
        };
    }
    text.into()
}

/// The contents of attachments by their numbers, as hashes.
type Contents = BTreeMap<u64, String>;

/// What is known on the way through a document.
struct Walk {
    stream: InnerStream,
    contents: Contents,
    facts: Facts,
}

/// The facts of an opened file.
pub(crate) fn of(file: &UnlockedFile) -> Facts {
    let attachments = file.payload.attachments.iter();
    let hashes = attachments.map(|content| compare::sha256_hex(content.data().expose()));
    let mut walk = Walk {
        stream: file.payload.inner_key.stream().unwrap(),
        contents: (0..).zip(hashes).collect(),
        facts: Facts::new(),
    };
    let mut document = xml::parse(file.payload.xml.expose());
    walk.decrypt(&mut document, "");
    walk.collect_contents(&document);
    walk.node(&document, &mut Vec::new());
    walk.facts
}

fn number(text: &str) -> Option<u64> {
    text.trim_matches([' ', '\t', '\r', '\n']).parse().ok()
}

fn dense(text: &str) -> String {
    text.split([' ', '\t', '\r', '\n']).collect()
}

/// The content of an attachment that is written in the document.
fn embedded(node: &Node) -> Option<Vec<u8>> {
    let data = LENIENT.decode(dense(&node.text)).ok()?;
    let is_packed = node.flag("Compressed") && !data.is_empty();
    Some(if is_packed { gunzip(&data) } else { data })
}

/// Whether an element names the content of an attachment: a `Value` without
/// elements inside it, somewhere in unknown content. In a text or an item of
/// custom data the format has a value of its own, and an attribute with a
/// number is nothing but an unknown attribute.
fn is_reference(node: &Node, path: &[&str]) -> bool {
    node.name == "Value" && node.children.is_empty() && !is_in_text_or_item(path)
}

fn is_in_text_or_item(path: &[&str]) -> bool {
    match path {
        [version @ .., "String"] => is_version(version),
        ["KeePassFile", "Meta", "CustomData", "Item"] => true,
        [object @ .., "CustomData", "Item"] => is_version(object) || is_group(object),
        _ => false,
    }
}

/// Whether the elements around a value are those of an attachment. In unknown
/// content the same names can stand for something else.
fn is_in_attachment(path: &[&str]) -> bool {
    matches!(path, [version @ .., "Binary"] if is_version(version))
}

/// Whether these are the elements down to a version of an entry.
fn is_version(path: &[&str]) -> bool {
    let current = path.strip_suffix(&["History", "Entry"]).unwrap_or(path);
    matches!(current, [group @ .., "Entry"] if is_group(group))
}

/// Whether these are the elements down to a group.
fn is_group(path: &[&str]) -> bool {
    matches!(path, ["KeePassFile", "Root", groups @ ..]
        if !groups.is_empty() && groups.iter().all(|name| *name == "Group"))
}

impl Walk {
    /// Makes the protected values readable. Bytes stay in Base64.
    fn decrypt(&mut self, node: &mut Node, parent: &str) {
        if node.flag("Protected") {
            let mut value = LENIENT.decode(dense(&node.text)).unwrap();
            self.stream.apply(&mut value).unwrap();
            let is_attachment = parent == "Binary" || node.name == "Binary";
            node.text = match String::from_utf8(value) {
                Ok(text) if !is_attachment => text,
                Ok(text) => STANDARD.encode(text),
                Err(error) => STANDARD.encode(error.into_bytes()),
            };
        }
        let name = node.name.clone();
        for child in &mut node.children {
            self.decrypt(child, &name);
        }
    }

    /// The list of contents in the document of KDBX 3.1.
    fn collect_contents(&mut self, document: &Node) {
        let metas = document.children.iter().filter(|node| node.name == "Meta");
        let lists = metas.flat_map(|meta| &meta.children);
        let lists = lists.filter(|node| node.name == "Binaries");
        for binary in lists.flat_map(|list| &list.children) {
            if let Some(id) = binary.attr("ID").and_then(number)
                && let Some(content) = embedded(binary)
            {
                self.contents.insert(id, compare::sha256_hex(&content));
            }
        }
    }

    fn add(&mut self, fact: String) {
        *self.facts.entry(fact).or_default() += 1;
    }

    /// `path` has the names of the elements around this one.
    fn node<'a>(&mut self, node: &'a Node, path: &mut Vec<&'a str>) {
        let name = node.name.as_str();
        let parent = path.last().copied().unwrap_or_default();
        // Belongs to a file and not to its content.
        if parent == "Meta" && matches!(name, "HeaderHash" | "Generator" | "Binaries") {
            return;
        }
        if matches!(
            name,
            "Group"
                | "Entry"
                | "Icon"
                | "Item"
                | "Association"
                | "DeletedObject"
                | "String"
                | "Binary"
        ) {
            self.add(format!("{parent}/{name}"));
        }
        if name == "Value" && is_in_attachment(path) {
            self.attachment(node);
            return;
        }
        let text = canonical(name, &node.text);
        // Whether an element without content is written depends on the
        // element. An object without an identifier gets a new one, and an
        // earlier version gets the one of its entry.
        let is_nothing = text == NONE
            && (name == "CustomIconUUID" || name == "UUID" && matches!(parent, "Entry" | "Group"));
        if !text.trim().is_empty() && !is_nothing {
            self.add(format!("{parent}/{name}: {text}"));
        }
        for (attribute, value) in &node.attrs {
            // The marks say how a text is stored, and the text is the same.
            // The settings of the database decide about them.
            if matches!(attribute.as_str(), "Protected" | "ProtectInMemory") {
                continue;
            }
            let value = match number(value) {
                Some(number) if attribute == "Ref" && is_reference(node, path) => {
                    self.referenced(number)
                }
                _ => value.clone(),
            };
            self.add(format!("{parent}/{name}/@{attribute}: {value}"));
        }
        path.push(name);
        for child in &node.children {
            self.node(child, path);
        }
        path.pop();
    }

    /// What a number of a content stands for in unknown content (K-073). The
    /// numbers are assigned anew at every save, the content stays the same. A
    /// number that leads nowhere has to lead nowhere afterwards.
    fn referenced(&self, number: u64) -> String {
        match self.contents.get(&number) {
            Some(hash) => format!("content {hash}"),
            None => "nowhere".into(),
        }
    }

    /// An attachment of an entry: the number leads to a content, or the
    /// content is here. A number that leads nowhere is no fact; the
    /// attachment itself is counted before.
    fn attachment(&mut self, node: &Node) {
        let content = embedded(node).filter(|content| !content.is_empty());
        let content = match content {
            Some(content) => Some(compare::sha256_hex(&content)),
            None => {
                let number = node.attr("Ref").and_then(number);
                number.and_then(|number| self.contents.get(&number).cloned())
            }
        };
        if let Some(hash) = content {
            self.add(format!("attachment {hash}"));
        }
        let known = ["Ref", "Protected", "ProtectInMemory", "Compressed"];
        for (attribute, value) in &node.attrs {
            if !known.contains(&attribute.as_str()) {
                self.add(format!("Binary/Value/@{attribute}: {value}"));
            }
        }
    }
}

/// What `before` has and `after` does not.
pub(crate) fn lost(before: &Facts, after: &Facts) -> Vec<String> {
    let mut lost = Vec::new();
    for (fact, count) in before {
        let left = after.get(fact).copied().unwrap_or_default();
        if left < *count {
            lost.push(format!("{} x {fact}", count - left));
        }
    }
    lost
}

/// Whether the program has said while reading that something will be gone
/// after the next save.
pub(crate) fn is_announced(remarks: &Remarks) -> bool {
    remarks.repeated_elements > 0
        || remarks.content_without_place > 0
        || remarks.unused_attachments > 0
}
