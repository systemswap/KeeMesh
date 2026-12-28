//! Reads and writes documents that the tests spell out.
//!
//! A value in double brackets, `[[secret]]`, is a protected one. It is
//! encrypted on the way in and decrypted on the way out, so the tests show
//! readable documents.

use std::sync::LazyLock;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Result,
    crypto::{AesKdf, InnerStream, KdfParams, NewInnerKey, NoControl},
    kdbx::{
        Attachment, Compression, Content, Limits, LockedFile, Settings, TransformedKey,
        UnlockedFile, save,
    },
    model::{Database, Entry, Group},
    secret::SecretBytes,
    xml::{self, Remarks},
};

use crate::support::default_key;

/// Settings with a key derivation that costs nothing, and the key for them.
pub(crate) static CHEAP: LazyLock<(Settings, TransformedKey)> = LazyLock::new(|| {
    let mut settings = Settings::for_new_database().unwrap();
    settings.compression = Compression::None;
    settings.kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 1,
    });
    let key = settings.renew_key(&default_key().composite(), &NoControl);
    (settings, key.unwrap())
});

/// Identifiers of the objects in the documents below.
pub(crate) const TOP: &str = "dG9wLWdyb3VwLS0tLS0tMQ==";
pub(crate) const INNER: &str = "aW5uZXItZ3JvdXAtLS0tMQ==";
pub(crate) const ENTRY: &str = "ZW50cnktLS0tLS0tLS0tMQ==";
pub(crate) const OTHER: &str = "b3RoZXItb2JqZWN0LS0tMQ==";
pub(crate) const ZERO: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

/// A document with this content of `Meta`.
pub(crate) fn with_meta(meta: &str) -> String {
    format!(
        "<KeePassFile><Meta>{meta}</Meta><Root><Group><UUID>{TOP}</UUID></Group></Root>\
         </KeePassFile>"
    )
}

/// A document with this content of the topmost group.
pub(crate) fn with_top(group: &str) -> String {
    format!(
        "<KeePassFile><Meta></Meta><Root><Group><UUID>{TOP}</UUID>{group}</Group></Root>\
         </KeePassFile>"
    )
}

/// A document with a group in the topmost one with this content.
pub(crate) fn with_group(group: &str) -> String {
    with_top(&format!("<Group><UUID>{INNER}</UUID>{group}</Group>"))
}

/// A document with an entry in the topmost group with this content.
pub(crate) fn with_entry(entry: &str) -> String {
    with_top(&format!("<Entry><UUID>{ENTRY}</UUID>{entry}</Entry>"))
}

/// Encrypts the values in double brackets.
pub(crate) fn protect(document: &str, stream: &mut InnerStream) -> String {
    let mut parts = document.split("[[");
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let (secret, rest) = part.split_once("]]").expect("closing brackets");
        let mut secret = secret.as_bytes().to_vec();
        stream.apply(&mut secret).unwrap();
        out.push_str(&STANDARD.encode(secret));
        out.push_str(rest);
    }
    out
}

/// Decrypts the values that are marked as protected and shows them in double
/// brackets.
pub(crate) fn reveal(document: &str, stream: &mut InnerStream) -> String {
    const MARK: &str = " Protected=\"True\"";
    let mut parts = document.split(MARK);
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let (tag, rest) = part.split_once('>').expect("the end of the tag");
        let (value, rest) = rest.split_once('<').expect("the end of the element");
        let mut value = STANDARD.decode(value).expect("Base64");
        stream.apply(&mut value).unwrap();
        let value = String::from_utf8(value).expect("UTF-8");
        out.push_str(&format!("{MARK}{tag}>[[{value}]]<{rest}"));
    }
    out
}

/// Puts a document into a file and opens it, up to the document.
pub(crate) fn unlocked(document: &str, attachments: &[Attachment]) -> UnlockedFile {
    let inner_key = NewInnerKey::generate().unwrap();
    let document = protect(document, &mut inner_key.stream().unwrap());
    unlocked_bytes(document.as_bytes(), attachments, inner_key)
}

/// Like [`unlocked`] for a document with values that are encrypted already.
pub(crate) fn unlocked_bytes(
    document: &[u8],
    attachments: &[Attachment],
    inner_key: NewInnerKey,
) -> UnlockedFile {
    let (settings, key) = &*CHEAP;
    let content = Content {
        xml: document,
        attachments,
        inner_key,
    };
    let file = save(content, settings, key, &Limits::DESKTOP).unwrap();
    let locked = LockedFile::read(&file, &Limits::DESKTOP).unwrap();
    locked.open(key).unwrap()
}

/// Reads a document together with contents of attachments.
pub(crate) fn read_with(document: &str, attachments: &[Attachment]) -> Result<(Database, Remarks)> {
    xml::read(&unlocked(document, attachments).payload, &Limits::DESKTOP)
}

/// Reads a document.
pub(crate) fn read(document: &str) -> Result<(Database, Remarks)> {
    read_with(document, &[])
}

/// Reads a document that has nothing unusual.
pub(crate) fn read_plain(document: &str) -> Database {
    let (database, remarks) = read(document).unwrap_or_else(|error| {
        panic!("{error}: {document}");
    });
    assert_eq!(remarks, Remarks::default(), "{document}");
    database
}

/// Writes a database. Returns the document in readable form.
pub(crate) fn write_with(database: &Database) -> (String, Vec<Attachment>) {
    let document = xml::write(database, &Limits::DESKTOP).unwrap();
    let text = str::from_utf8(document.xml.expose()).unwrap();
    let text = reveal(text, &mut document.inner_key.stream().unwrap());
    (text, document.attachments)
}

/// Writes a database without attachments.
pub(crate) fn write(database: &Database) -> String {
    let (document, attachments) = write_with(database);
    assert!(attachments.is_empty());
    document
}

/// What stands between two texts that occur once.
pub(crate) fn between<'a>(document: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = document
        .split_once(start)
        .unwrap_or_else(|| panic!("no {start} in {document}"));
    let (found, _) = rest
        .rsplit_once(end)
        .unwrap_or_else(|| panic!("no {end} in {document}"));
    found
}

/// The content of `Meta` in a written document, without the name of this
/// program.
pub(crate) fn meta_of(document: &str) -> &str {
    between(document, "<Meta><Generator>KeeMesh</Generator>", "</Meta>")
}

/// The content of the topmost group behind its identifier.
pub(crate) fn top_of(document: &str) -> &str {
    let start = format!("<Root><Group><UUID>{TOP}</UUID>");
    between(document, &start, "</Group></Root>")
}

/// The content of the group from [`with_group`] behind its identifier.
pub(crate) fn group_of(document: &str) -> &str {
    let start = format!("<Group><UUID>{INNER}</UUID>");
    between(top_of(document), &start, "</Group>")
}

/// The content of the entry from [`with_entry`] behind its identifier.
pub(crate) fn entry_of(document: &str) -> &str {
    let start = format!("<Entry><UUID>{ENTRY}</UUID>");
    between(top_of(document), &start, "</Entry>")
}

/// The group from [`with_group`].
pub(crate) fn inner_group(database: &Database) -> &Group {
    &database.root.groups[0]
}

/// The entry from [`with_entry`].
pub(crate) fn only_entry(database: &Database) -> &Entry {
    &database.root.entries[0]
}

pub(crate) fn content(text: &str, protected: bool) -> Attachment {
    Attachment::new(SecretBytes::from(text.as_bytes().to_vec()), protected)
}
