//! What the original makes of a document of this program.
//!
//! [`Judge::expect`] changes our document in the way the original does when
//! it reads it and writes it again, rule by rule. The result has to be what
//! the original really exports or saves. A difference without a rule is an
//! error of this program or something new about the original.

use std::collections::BTreeSet;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::model::Time;

use crate::{
    compare::{self, sha256_hex, take_binaries},
    support::{self, TestKey, unlock},
    tool::Span,
    xml::{self, Node},
};

/// The UUID of zeros, which means "none".
const ZERO: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

/// Stands for the time at which the original was started.
pub(crate) const NOW: &str = "the start of the original";

/// Everything in which the original is known to differ. There is nothing else
/// (KDBX-05, KDBX-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    /// It writes its own name as that of the program.
    Generator,
    /// It writes a value where we leave open that there is none: its default,
    /// and for a time the start of the program.
    Default,
    /// It leaves out what says nothing: a default that only exists since
    /// KDBX 4.1, an empty list, a reference to nothing.
    LeftOut,
    /// It always protects the password and never another standard field,
    /// whatever the settings and the marks say. It reads every other text that
    /// is protected, but only protects the values of fields itself.
    Protection,
    /// It replaces the number of a standard icon that it does not have.
    Icon,
    /// It shows the topmost group expanded.
    TopExpanded,
    /// It has an order of its own for fields, attachments, custom data and
    /// tags: by name, in the way of the language of the computer.
    Order,
    /// It separates tags with semicolons and removes what is around them and
    /// what is there twice.
    Tags,
    /// It writes KDBX 4.0 if neither a group nor the current version of an
    /// entry needs more, and drops what that version cannot hold: the group
    /// before the last move, and in earlier versions of an entry also that
    /// the password is not checked.
    OnlyIn41,
    /// It drops elements and attributes that it does not know.
    Unknown,
    /// It turns a carriage return into the line end of the system where it
    /// writes readable text. Where a readable text has nothing but white
    /// space, it does not even read it.
    CarriageReturn,
    /// It drops characters that XML cannot hold where it writes readable
    /// text.
    Characters,
    /// Its export does not say which attachments are protected.
    AttachmentMark,
}

/// How the original has written what it read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum As {
    /// A readable document.
    Export,
    /// A database.
    File,
}

/// Follows the hash of an attachment that is protected.
const PROTECTED_DATA: &str = " protected";

/// Standard fields of an entry.
const STANDARD_FIELDS: [&str; 5] = ["Title", "UserName", "Password", "URL", "Notes"];

/// Elements that the original always writes, and their value if there is none.
const META: &[(&str, &str)] = &[
    ("SettingsChanged", NOW),
    ("DatabaseName", ""),
    ("DatabaseNameChanged", NOW),
    ("DatabaseDescription", ""),
    ("DatabaseDescriptionChanged", NOW),
    ("DefaultUserName", ""),
    ("DefaultUserNameChanged", NOW),
    ("MaintenanceHistoryDays", "365"),
    ("Color", ""),
    ("MasterKeyChanged", NOW),
    ("MasterKeyChangeRec", "-1"),
    ("MasterKeyChangeForce", "-1"),
    ("MemoryProtection", ""),
    ("RecycleBinEnabled", "True"),
    ("RecycleBinUUID", ZERO),
    ("RecycleBinChanged", NOW),
    ("EntryTemplatesGroup", ZERO),
    ("EntryTemplatesGroupChanged", NOW),
    ("HistoryMaxItems", "10"),
    ("HistoryMaxSize", "6291456"),
    ("LastSelectedGroup", ZERO),
    ("LastTopVisibleGroup", ZERO),
    ("CustomData", ""),
];
const PROTECTION: &[(&str, &str)] = &[
    ("ProtectTitle", "False"),
    ("ProtectUserName", "False"),
    ("ProtectPassword", "True"),
    ("ProtectURL", "False"),
    ("ProtectNotes", "False"),
];
const GROUP: &[(&str, &str)] = &[
    ("Name", ""),
    ("Notes", ""),
    ("IconID", "48"),
    ("Times", ""),
    ("IsExpanded", "True"),
    ("DefaultAutoTypeSequence", ""),
    ("EnableAutoType", "Null"),
    ("EnableSearching", "Null"),
    ("LastTopVisibleEntry", ZERO),
];
const ENTRY: &[(&str, &str)] = &[
    ("IconID", "0"),
    ("ForegroundColor", ""),
    ("BackgroundColor", ""),
    ("OverrideURL", ""),
    ("Tags", ""),
    ("Times", ""),
    ("AutoType", ""),
];
const TIMES: &[(&str, &str)] = &[
    ("CreationTime", NOW),
    ("LastModificationTime", NOW),
    ("LastAccessTime", NOW),
    ("ExpiryTime", NOW),
    ("Expires", "False"),
    ("UsageCount", "0"),
    ("LocationChanged", NOW),
];
const AUTO_TYPE: &[(&str, &str)] = &[("Enabled", "True"), ("DataTransferObfuscation", "0")];
const ASSOCIATION: &[(&str, &str)] = &[("Window", ""), ("KeystrokeSequence", "")];

/// Elements that the original leaves out if they have this value: the parent,
/// the element, the value.
const LEFT_OUT: &[(&str, &str, &str)] = &[
    ("Meta", "MasterKeyChangeForceOnce", "False"),
    ("Meta", "CustomIcons", ""),
    ("Icon", "Name", ""),
    ("Group", "CustomIconUUID", ZERO),
    ("Group", "PreviousParentGroup", ZERO),
    ("Group", "Tags", ""),
    ("Group", "CustomData", ""),
    ("Entry", "CustomIconUUID", ZERO),
    ("Entry", "QualityCheck", "True"),
    ("Entry", "PreviousParentGroup", ZERO),
    ("Entry", "CustomData", ""),
    ("AutoType", "DefaultSequence", ""),
];

/// All elements that the format has below another one.
fn known(parent: &str) -> &'static [&'static str] {
    match parent {
        "KeePassFile" => &["Meta", "Root"],
        "Meta" => &[
            "Generator",
            "MasterKeyChangeForceOnce",
            "CustomIcons",
            "Binaries",
            "HeaderHash",
        ],
        "CustomIcons" => &["Icon"],
        "Icon" => &["UUID", "Data", "Name", "LastModificationTime"],
        "CustomData" => &["Item"],
        "Item" => &["Key", "Value", "LastModificationTime"],
        "Root" => &["Group", "DeletedObjects"],
        "DeletedObjects" => &["DeletedObject"],
        "DeletedObject" => &["UUID", "DeletionTime"],
        "Group" => &[
            "UUID",
            "CustomIconUUID",
            "PreviousParentGroup",
            "Tags",
            "CustomData",
            "Entry",
            "Group",
        ],
        "Entry" => &[
            "UUID",
            "CustomIconUUID",
            "QualityCheck",
            "PreviousParentGroup",
            "String",
            "Binary",
            "CustomData",
            "History",
        ],
        "String" | "Binary" => &["Key", "Value"],
        "AutoType" => &["DefaultSequence", "Association"],
        "History" => &["Entry"],
        _ => &[],
    }
}

/// The elements that the original always writes below another one.
fn always(parent: &str) -> &'static [(&'static str, &'static str)] {
    match parent {
        "Meta" => META,
        "MemoryProtection" => PROTECTION,
        "Group" => GROUP,
        "Entry" => ENTRY,
        "Times" => TIMES,
        "AutoType" => AUTO_TYPE,
        "Association" => ASSOCIATION,
        _ => &[],
    }
}

/// Whether the format has this element below the other one.
pub(crate) fn is_known(parent: &str, name: &str) -> bool {
    known(parent).contains(&name) || always(parent).iter().any(|(other, _)| *other == name)
}

fn element(name: &str, text: &str) -> Node {
    Node {
        name: name.into(),
        text: text.into(),
        ..Node::default()
    }
}

/// The document of a file with everything in place: protected values
/// readable, contents of attachments where they belong, one form for times
/// and marks. Reading the bytes is the work of this program, the document is
/// taken as it is.
pub(crate) fn document(data: &[u8], key: &TestKey) -> Node {
    let (file, _) = unlock(data, key).unwrap_or_else(|error| panic!("{error}"));
    let mut tree = support::decrypted(&file);
    let attachments = support::take_attachments(&file, &mut tree);
    canonical(tree, &attachments)
}

/// The same for an export of the original.
pub(crate) fn exported(export: &[u8]) -> Node {
    let mut tree = xml::parse(export);
    let attachments = take_binaries(&mut tree);
    canonical(tree, &attachments)
}

/// Takes the time of the last change of the settings from the original if it
/// is missing: KDBX 3.1 does not have it, and the original invents it every
/// time. Says whether it was missing.
pub(crate) fn take_settings_changed(ours: &mut Node, theirs: &Node) -> bool {
    let name = "SettingsChanged";
    let meta = child_mut(ours, "Meta").expect("the settings");
    let is_missing = meta.child(name).is_none();
    if is_missing {
        let theirs = theirs.child("Meta").expect("the settings");
        meta.children.extend(theirs.child(name).cloned());
    }
    is_missing
}

fn canonical(mut tree: Node, attachments: &[compare::Binary]) -> Node {
    compare::times_to_kdbx_4(&mut tree);
    tree.visit_mut(&mut |node| {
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
        if node.name == "Meta" {
            node.children
                .retain(|child| !["HeaderHash", "Binaries"].contains(&child.name.as_str()));
        }
        if node.name == "Binary" {
            let value = node.children.iter_mut().find(|c| c.name == "Value");
            let value = value.expect("a value");
            let number = value.attr("Ref").expect("a number");
            let (protected, data) = &attachments[number.parse::<usize>().unwrap()];
            let mark = if *protected { PROTECTED_DATA } else { "" };
            value.text = sha256_hex(data) + mark;
            value.attrs.retain(|(name, _)| name != "Ref");
        }
        // The order of different elements means nothing, that of equal ones
        // stays.
        node.children.sort_by(|a, b| a.name.cmp(&b.name));
    });
    tree
}

/// Applies the rules and remembers which ones were needed.
#[derive(Default)]
pub(crate) struct Judge {
    pub(crate) used: BTreeSet<Rule>,
}

impl Judge {
    /// What the original exports or saves for one of our documents.
    pub(crate) fn expect(&mut self, ours: &Node) -> Node {
        let mut tree = ours.clone();
        tree.visit_mut(&mut |node| {
            let is_blank = node.text.bytes().all(|byte| b" \t\r\n".contains(&byte));
            if is_blank && !node.flag("Protected") {
                let text = node.text.replace('\r', "");
                self.change(&mut node.text, text, Rule::CarriageReturn);
            }
        });
        self.walk(&mut tree, "");
        let root = child_mut(&mut tree, "Root").expect("a root");
        if root.child("DeletedObjects").is_none() {
            self.used.insert(Rule::Default);
            root.children.push(element("DeletedObjects", ""));
        }
        let top = child_mut(root, "Group").expect("the topmost group");
        self.set(top, "IsExpanded", "True", Rule::TopExpanded);
        let meta = child_mut(&mut tree, "Meta").expect("the settings");
        self.set(meta, "Generator", "KeePass", Rule::Generator);
        if !needs_4_1(&tree) {
            tree.visit_mut(&mut |node| {
                self.drop(node, Rule::OnlyIn41, |child| {
                    ["PreviousParentGroup", "QualityCheck"].contains(&child.name.as_str())
                });
            });
        }
        tree.visit_mut(&mut |node| node.children.sort_by(|a, b| a.name.cmp(&b.name)));
        tree
    }

    /// Fails if `found`, which the original has written in this time, is
    /// something else.
    pub(crate) fn compare(&mut self, what: &str, ours: &Node, found: (As, &Node), span: Span) {
        if let Some(difference) = self.difference(ours, found, span) {
            panic!("{what}: {difference}");
        }
    }

    /// The first difference between what is expected and what the original
    /// has written in this time.
    pub(crate) fn difference(
        &mut self,
        ours: &Node,
        found: (As, &Node),
        span: Span,
    ) -> Option<String> {
        let (form, found) = found;
        let mut expected = self.expect(ours);
        if form == As::Export {
            expected.visit_mut(&mut |node| {
                if node.name == "Binary" {
                    let value = child_mut(node, "Value").expect("a value");
                    let hash = value.text.replace(PROTECTED_DATA, "");
                    self.change(&mut value.text, hash, Rule::AttachmentMark);
                }
            });
        }
        let mut found = found.clone();
        let is_readable = |node: &Node| form == As::Export || !node.flag("Protected");
        for tree in [&mut expected, &mut found] {
            tree.visit_mut(&mut |node| {
                if is_readable(node) && node.text.contains('\r') {
                    node.text = node.text.replace("\r\n", "\n").replace('\r', "\n");
                    self.used.insert(Rule::CarriageReturn);
                }
            });
        }
        expected.visit_mut(&mut |node| {
            if is_readable(node) {
                let text = node.text.replace(|c| !in_xml(c), "");
                self.change(&mut node.text, text, Rule::Characters);
            }
        });
        let names = |tree: &Node| {
            let mut names = Vec::new();
            tree.all("Key", &mut names);
            tree.all("Tags", &mut names);
            names
                .iter()
                .map(|name| name.text.clone())
                .collect::<Vec<_>>()
        };
        if names(&expected) != names(&found) {
            self.used.insert(Rule::Order);
        }
        by_name(&mut expected);
        by_name(&mut found);
        settle_now(&mut expected, &found, span);
        compare::first_difference(&expected, &found)
    }

    fn drop(&mut self, node: &mut Node, rule: Rule, is_gone: impl Fn(&Node) -> bool) {
        let before = node.children.len();
        node.children.retain(|child| !is_gone(child));
        if node.children.len() < before {
            self.used.insert(rule);
        }
    }

    fn change(&mut self, text: &mut String, new: String, rule: Rule) {
        if *text != new {
            *text = new;
            self.used.insert(rule);
        }
    }

    fn set(&mut self, node: &mut Node, name: &str, value: &str, rule: Rule) {
        let child = child_mut(node, name).unwrap_or_else(|| panic!("no {name}"));
        self.change(&mut child.text, value.into(), rule);
    }

    fn walk(&mut self, node: &mut Node, parent: &str) {
        let name = node.name.clone();
        let (own, more) = (known(&name), always(&name));
        self.drop(node, Rule::Unknown, |child| {
            !own.contains(&child.name.as_str()) && more.iter().all(|(name, _)| *name != child.name)
        });
        for (name, default) in more {
            if node.child(name).is_none() {
                node.children.push(element(name, default));
                self.used.insert(Rule::Default);
            }
        }
        match name.as_str() {
            "MemoryProtection" => {
                for (name, default) in PROTECTION {
                    self.set(node, name, default, Rule::Protection);
                }
            }
            "Entry" => self.entry(node, parent == "History"),
            "Group" => self.icon(node, "48"),
            _ => {}
        }
        let attributes = node.attrs.len();
        node.attrs.retain(|(name, _)| name == "Protected");
        if node.attrs.len() < attributes {
            self.used.insert(Rule::Unknown);
        }
        // `entry` has dealt with the standard fields.
        if node.flag("Protected") && (parent, name.as_str()) != ("String", "Value") {
            node.attrs.clear();
            self.used.insert(Rule::Protection);
        }
        for child in &mut node.children {
            self.walk(child, &name);
        }
        self.drop(node, Rule::LeftOut, |child| {
            LEFT_OUT.iter().any(|(parent, element, value)| {
                *parent == name
                    && child.name == *element
                    && child.text == *value
                    && child.children.is_empty()
            })
        });
        if name == "Tags" {
            self.tags(node);
        }
    }

    fn entry(&mut self, node: &mut Node, is_version: bool) {
        self.icon(node, "0");
        if !is_version && node.child("History").is_none() {
            node.children.push(element("History", ""));
            self.used.insert(Rule::Default);
        }
        for field in node.children.iter_mut().filter(|c| c.name == "String") {
            let key = field.child_text("Key").to_owned();
            if !STANDARD_FIELDS.contains(&key.as_str()) {
                continue;
            }
            let value = child_mut(field, "Value").expect("a value");
            let is_password = key == "Password";
            if value.flag("Protected") != is_password {
                value.attrs.retain(|(name, _)| name != "Protected");
                if is_password {
                    value.attrs.push(("Protected".into(), "true".into()));
                }
                self.used.insert(Rule::Protection);
            }
        }
    }

    fn icon(&mut self, node: &mut Node, default: &str) {
        let icon = child_mut(node, "IconID").expect("an icon");
        if icon.text.parse::<u32>().is_ok_and(|number| number > 68) {
            icon.text = default.into();
            self.used.insert(Rule::Icon);
        }
    }

    fn tags(&mut self, node: &mut Node) {
        let mut tags: Vec<&str> = Vec::new();
        for tag in node.text.split([';', ',']).map(str::trim) {
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let tags = tags.join(";");
        self.change(&mut node.text, tags, Rule::Tags);
    }
}

/// Whether XML 1.0 can hold this character.
pub(crate) fn in_xml(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{FFFD}' | '\u{10000}'..)
}

/// Puts everything that has a name into the order of the names.
fn by_name(tree: &mut Node) {
    tree.visit_mut(&mut |node| {
        if node.name == "Tags" {
            let mut tags: Vec<&str> = node.text.split(';').collect();
            tags.sort_unstable();
            node.text = tags.join(";");
        }
        let name = |child: &Node| child.child("Key").map(|key| key.text.clone());
        node.children
            .sort_by(|a, b| (&a.name, name(a)).cmp(&(&b.name, name(b))));
    });
}

pub(crate) fn child_mut<'a>(node: &'a mut Node, name: &str) -> Option<&'a mut Node> {
    node.children.iter_mut().find(|child| child.name == name)
}

/// Whether the original writes this content as KDBX 4.1 (KDBX-01).
fn needs_4_1(tree: &Node) -> bool {
    let has = |node: &Node, name: &str| node.child(name).is_some();
    let meta = tree.child("Meta").expect("the settings");
    let below = |name: &str| meta.child(name).map_or(&[][..], |list| &list.children);
    let of_icon = |icon: &Node| has(icon, "Name") || has(icon, "LastModificationTime");
    let mut groups = Vec::new();
    tree.all("Group", &mut groups);
    below("CustomIcons").iter().any(of_icon)
        || below("CustomData")
            .iter()
            .any(|item| has(item, "LastModificationTime"))
        || groups.iter().any(|group| {
            // Not the versions in the history of an entry.
            let mut children = group.children.iter();
            has(group, "Tags")
                || children.any(|child| child.name == "Entry" && has(child, "QualityCheck"))
        })
}

/// Fails if the original does not write our content with the version that we
/// chose for it (KDBX-01). `tree` is the document of our file.
///
/// There is one difference. To the original, an earlier version of an entry
/// whose password is not checked is no reason for KDBX 4.1: it writes 4.0 and
/// drops the setting. This program keeps it, in a file that has a place for
/// it.
pub(crate) fn compare_versions(what: &str, tree: &Node, ours: &[u8], theirs: &[u8]) {
    // The version is behind the two signatures, the lower half first.
    let (ours, theirs) = ((ours[10], ours[8]), (theirs[10], theirs[8]));
    if (ours, theirs) == ((4, 1), (4, 0)) && !needs_4_1(&Judge::default().expect(tree)) {
        let mut marks = Vec::new();
        tree.all("QualityCheck", &mut marks);
        let is_off = |mark: &&Node| mark.text.eq_ignore_ascii_case("false");
        assert!(marks.iter().any(is_off), "{what}: 4.1 without a reason");
    } else {
        assert_eq!(ours, theirs, "{what}: the version");
    }
}

/// The time in a document.
pub(crate) fn time(text: &str) -> Option<Time> {
    let bytes = STANDARD.decode(text).ok()?;
    Some(Time::from_seconds(i64::from_le_bytes(
        bytes.try_into().ok()?,
    )))
}

/// Replaces every time of the call by the same one.
pub(crate) fn set_time(tree: &mut Node, span: Span, now: Time) {
    tree.visit_mut(&mut |node| {
        if time(&node.text).is_some_and(|time| span.contains(time)) {
            node.text = STANDARD.encode(now.seconds().to_le_bytes());
        }
    });
}

/// Accepts every time of the call where the start of the original is
/// expected.
fn settle_now(expected: &mut Node, found: &Node, span: Span) {
    if expected.text == NOW && time(&found.text).is_some_and(|time| span.contains(time)) {
        expected.text.clone_from(&found.text);
    }
    for (expected, found) in expected.children.iter_mut().zip(&found.children) {
        settle_now(expected, found, span);
    }
}
