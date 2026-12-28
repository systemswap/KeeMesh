//! What most tests need: keys, opening, and the document in plain text.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Result,
    crypto::{InnerStream, NewInnerKey, NoControl},
    kdbx::{
        Attachment, Confirmed, Content, FormatVersion, Limits, LockedFile, Settings,
        TransformedKey, UnlockedFile, save,
    },
    key::{CompositeKey, KeyComponent, KeyFile, PasswordKey},
    secret::{SecretBytes, SecretText},
};

use crate::{
    compare::{self, Binary},
    xml::{self, Node},
};

/// The password of the files that tests build themselves.
pub(crate) const PASSWORD: &str = "Invented test passphrase ö€ 2";

/// A document that needs nothing newer than KDBX 3.1.
pub(crate) const CLASSIC: &str = include_str!("../../../../tests/corpus/source/classic.xml");

/// Password and content of a key file.
#[derive(Debug, Clone, Default)]
pub(crate) struct TestKey {
    pub(crate) password: Option<String>,
    pub(crate) key_file: Option<Vec<u8>>,
}

impl TestKey {
    pub(crate) fn password(password: &str) -> Self {
        TestKey {
            password: Some(password.into()),
            key_file: None,
        }
    }

    pub(crate) fn composite(&self) -> CompositeKey {
        let mut components: Vec<Box<dyn KeyComponent>> = Vec::new();
        if let Some(content) = &self.key_file {
            components.push(Box::new(KeyFile::parse(content).expect("a good key file")));
        }
        if let Some(password) = &self.password {
            let password = SecretText::from(password.clone());
            components.push(Box::new(PasswordKey::new(&password)));
        }
        CompositeKey::new(components).expect("a component")
    }
}

pub(crate) fn default_key() -> TestKey {
    TestKey::password(PASSWORD)
}

/// Opens a file with the desktop limits and without anybody to ask.
pub(crate) fn unlock(data: &[u8], key: &TestKey) -> Result<(UnlockedFile, TransformedKey)> {
    LockedFile::read(data, &Limits::DESKTOP)?.unlock(
        &key.composite(),
        &Confirmed::nothing(),
        &NoControl,
    )
}

/// The content of a file, independent of the version of the format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plain {
    /// The document as [`compare::normalise`] leaves it, with readable
    /// protected values.
    pub(crate) document: Node,
    pub(crate) attachments: Vec<Binary>,
}

/// The document of a file with readable protected values. They keep their
/// mark. A protected attachment stays in Base64.
pub(crate) fn decrypted(file: &UnlockedFile) -> Node {
    let mut stream = file.payload.inner_key.stream().expect("the key stream");
    let mut document = xml::parse(file.payload.xml.expose());
    document.visit_mut(&mut |node| {
        if node.flag("Protected") {
            let mut value = STANDARD.decode(node.text.trim()).expect("Base64");
            stream.apply(&mut value).expect("enough key stream");
            node.text = if node.name == "Binary" {
                STANDARD.encode(value)
            } else {
                String::from_utf8(value)
                    .unwrap_or_else(|error| format!("no text: {:?}", error.into_bytes()))
            };
        }
    });
    document
}

/// Takes the attachments out of a document of [`decrypted`] and adds those
/// that a file of KDBX 4 has outside of it.
pub(crate) fn take_attachments(file: &UnlockedFile, document: &mut Node) -> Vec<Binary> {
    let mut attachments = compare::take_binaries(document);
    let inner = file.payload.attachments.iter();
    attachments.extend(inner.map(|a| (a.is_protected(), a.data().expose().to_vec())));
    attachments
}

pub(crate) fn plain(file: &UnlockedFile) -> Plain {
    let mut document = decrypted(file);
    let attachments = take_attachments(file, &mut document);
    Plain {
        document: compare::normalise(document),
        attachments,
    }
}

/// Encrypts the protected values of a document of [`plain`].
pub(crate) fn protect(document: &Node, stream: &mut InnerStream) -> Vec<u8> {
    let mut document = document.clone();
    document.visit_mut(&mut |node| {
        if node.flag("Protected") {
            let mut value = node.text.clone().into_bytes();
            stream.apply(&mut value).expect("enough key stream");
            node.text = STANDARD.encode(value);
            node.attrs = vec![("Protected".into(), "True".into())];
        }
    });
    xml::write(&document)
}

/// Writes the content with these settings.
pub(crate) fn save_plain(
    content: &Plain,
    settings: &Settings,
    key: &TransformedKey,
) -> Result<Vec<u8>> {
    let inner_key = NewInnerKey::generate()?;
    let xml = protect(&content.document, &mut inner_key.stream()?);
    let attachments: Vec<Attachment> = content
        .attachments
        .iter()
        .map(|(protected, data)| Attachment::new(SecretBytes::from(data.clone()), *protected))
        .collect();
    let content = Content {
        xml: &xml,
        attachments: &attachments,
        inner_key,
    };
    save(content, settings, key, &Limits::DESKTOP)
}

/// The settings with which an opened file is saved: a version that can be
/// written, everything else as it was.
pub(crate) fn writable(settings: &Settings) -> Settings {
    let mut settings = settings.clone();
    if settings.version.major != 4 {
        settings.version = FormatVersion::V4_1;
    }
    settings
}

/// A path for a new file in the folder that Cargo provides for tests.
pub(crate) fn scratch_file(name: &str) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("file-layer-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder for test files");
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    folder.join(format!("{count}-{name}"))
}
