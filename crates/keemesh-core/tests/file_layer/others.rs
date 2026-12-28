//! What other readers find in a file: `keepassxc-cli` and the crate
//! `keepass`.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};

use crate::{
    cli::Cli,
    compare::Binary,
    support::{Plain, TestKey},
    xml::Node,
};

/// Fields and attachments of an entry.
pub(crate) type Entry = (BTreeMap<String, String>, BTreeMap<String, Vec<u8>>);

/// All entries outside of a history by their UUID.
pub(crate) fn entries(content: &Plain) -> BTreeMap<Vec<u8>, Entry> {
    fn walk(node: &Node, attachments: &[Binary], out: &mut BTreeMap<Vec<u8>, Entry>) {
        for child in &node.children {
            if child.name == "Group" || child.name == "Root" {
                walk(child, attachments, out);
            }
            if child.name != "Entry" {
                continue;
            }
            let mut entry = Entry::default();
            for part in &child.children {
                let (key, value) = (part.child_text("Key"), part.child("Value"));
                if part.name == "String" {
                    entry.0.insert(key.into(), value.unwrap().text.clone());
                } else if part.name == "Binary" {
                    let index = value.and_then(|value| value.attr("Ref")).unwrap();
                    let index: usize = index.parse().unwrap();
                    entry.1.insert(key.into(), attachments[index].1.clone());
                }
            }
            let id = STANDARD.decode(child.child_text("UUID")).unwrap();
            assert!(out.insert(id, entry).is_none(), "every UUID is there once");
        }
    }
    let mut out = BTreeMap::new();
    walk(&content.document, &content.attachments, &mut out);
    out
}

/// What the crate `keepass` finds in a file.
pub(crate) fn entries_of_the_crate(data: &[u8], key: &TestKey) -> BTreeMap<Vec<u8>, Entry> {
    fn walk(group: &keepass::db::GroupRef<'_>, out: &mut BTreeMap<Vec<u8>, Entry>) {
        for entry in group.entries() {
            let fields = entry.fields.iter();
            let fields = fields.map(|(key, value)| (key.clone(), value.get().clone()));
            let attachments = entry.attachments_named();
            let attachments =
                attachments.map(|(name, file)| (name.to_owned(), file.data.get().clone()));
            let found = (fields.collect(), attachments.collect());
            out.insert(entry.id().uuid().as_bytes().to_vec(), found);
        }
        for group in group.groups() {
            walk(&group, out);
        }
    }
    let mut database_key = keepass::DatabaseKey::new();
    if let Some(password) = &key.password {
        database_key = database_key.with_password(password);
    }
    if let Some(mut content) = key.key_file.as_deref() {
        database_key = database_key.with_keyfile(&mut content).expect("a key file");
    }
    let database = keepass::Database::parse(data, database_key).expect("the crate opens it");
    let mut out = BTreeMap::new();
    walk(&database.root(), &mut out);
    out
}

/// The other program and what it reads in the file that was there before.
/// Its export has an order of its own, so only two exports can be compared.
pub(crate) struct Reference {
    pub(crate) cli: Cli,
    pub(crate) export: Vec<u8>,
}

impl Reference {
    pub(crate) fn new(original: &[u8], key: &TestKey) -> Option<Self> {
        let cli = Cli::find()?;
        let export = cli.export_data(original, key).expect("an export");
        Some(Reference { cli, export })
    }
}
