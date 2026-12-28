//! From the bytes of a file to a database and back.

use crate::{
    crypto::{Control, NoControl},
    error::{Error, Result},
    kdbx::{self, Content, Limits, LockedFile, Payload, Settings, TransformedKey},
    model::Database,
    xml,
};

pub use crate::signature::{SIGNATURE_LENGTH, is_database};

/// A file that was opened.
#[derive(Debug)]
pub struct Opened {
    /// The content.
    pub database: Database,
    /// Everything else that is needed to save the database again.
    pub settings: Settings,
    /// What the user or the caller should know about the file.
    pub remarks: Remarks,
}

/// Observations about a file that are no errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Remarks {
    /// About the file around the document.
    pub file: kdbx::Remarks,
    /// About the document.
    pub document: xml::Remarks,
}

/// Opens a file with a key that was derived for it, see
/// [`LockedFile::derive_key`].
///
/// # Errors
///
/// The errors of [`LockedFile::open`] and [`xml::read`].
pub fn open(file: &LockedFile<'_>, key: &TransformedKey, limits: &Limits) -> Result<Opened> {
    open_with(file, key, limits, &NoControl)
}

/// Like [`open`], and can be cancelled, see [`LockedFile::open_with`].
///
/// # Errors
///
/// Those of [`open`], and [`Error::Cancelled`].
pub fn open_with(
    file: &LockedFile<'_>,
    key: &TransformedKey,
    limits: &Limits,
    control: &dyn Control,
) -> Result<Opened> {
    let unlocked = file.open_with(key, control)?;
    let (database, document) = xml::read_with(&unlocked.payload, limits, control)?;
    Ok(Opened {
        database,
        settings: unlocked.settings,
        remarks: Remarks {
            file: unlocked.remarks,
            document,
        },
    })
}

/// Turns a database into the bytes of a file.
///
/// The file is always one of KDBX 4. The version in the settings only decides
/// whether a newer one is kept; otherwise [`xml::version_for`] chooses it by
/// the content. A database from a file of version 3 is converted that way
/// (KDBX-02), and its settings can be used again for the next save.
///
/// The key derivation does not run again: the key is the one with which the
/// file was opened, or one from [`Settings::renew_key`].
///
/// The result is proven before it is handed out: the file is opened again with
/// the same key and the same limits, and what is read from it gives the same
/// document and the same attachments once more. This takes about as long as
/// opening and writing the document. It takes memory for a second copy of the
/// database without the attachments, and for the new file twice, as it is and
/// decrypted.
///
/// # Errors
///
/// * [`Error::SaveNotProven`] if the new file does not stand this test,
/// * [`Error::HeaderNotProven`] if the settings come from a file of version
///   3 without the hash of its header. Its protected values may be wrong,
///   and a save would make that permanent. The user can still save the
///   database as a new one with the settings of a new database.
/// * [`Error::VersionNotWritable`] if the settings name a major version that
///   this program does not know,
/// * the errors of [`xml::write`] and [`kdbx::save`].
pub fn save(
    database: &Database,
    settings: &Settings,
    key: &TransformedKey,
    limits: &Limits,
) -> Result<Vec<u8>> {
    if !settings.is_header_proven() {
        return Err(Error::HeaderNotProven);
    }
    let version = settings.version;
    if !matches!(version.major, 3 | 4) {
        return Err(Error::VersionNotWritable {
            major: version.major,
            minor: version.minor,
        });
    }
    let settings = settings.for_version(xml::version_for(database, version))?;
    let document = xml::write(database, limits)?;
    let inner_key = document.inner_key.inner().copy()?;
    let content = Content {
        xml: document.xml.expose(),
        attachments: &document.attachments,
        inner_key: document.inner_key,
    };
    let file = kdbx::save(content, &settings, key, limits)?;
    let expected = Payload {
        xml: document.xml,
        attachments: document.attachments,
        inner_key,
    };
    prove(&file, &expected, key, limits)?;
    Ok(file)
}

/// Proves that a file can be opened again and holds what was to be saved.
///
/// Whatever is wrong, the error is always the same one: the file never leaves
/// this module, so nobody could do anything with its problems.
///
/// # Errors
///
/// [`Error::SaveNotProven`], and [`Error::OutOfMemory`] if there is no memory
/// for the proof.
fn prove(file: &[u8], expected: &Payload, key: &TransformedKey, limits: &Limits) -> Result<()> {
    match holds(file, expected, key, limits) {
        Ok(true) => Ok(()),
        Err(Error::OutOfMemory) => Err(Error::OutOfMemory),
        Ok(false) | Err(_) => Err(Error::SaveNotProven),
    }
}

/// Whether a file holds this payload, and whether the payload is a database
/// that can be read and written again without any change.
fn holds(file: &[u8], expected: &Payload, key: &TransformedKey, limits: &Limits) -> Result<bool> {
    let file = LockedFile::read(file, limits)?;
    let found = file.open_again(key, &expected.attachments)?.payload;
    if found.xml != expected.xml
        || found.attachments != expected.attachments
        || found.inner_key != expected.inner_key
    {
        return Ok(false);
    }
    // Both are the same, and one document is enough for the rest.
    drop(found);
    let (database, _) = xml::read(expected, limits)?;
    xml::is_content_of(&database, expected, limits)
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;
    use crate::{
        crypto::{AesKdf, KdfParams, NewInnerKey, NoControl},
        kdbx::{Attachment, LimitKind},
        key::{CompositeKey, KeyComponent, PasswordKey},
        model::{EntryVersion, Group},
        secret::{SecretBytes, SecretText},
    };

    /// Settings with a key derivation that costs nothing, and two keys for
    /// them. Only the first one is used for saving.
    static CHEAP: LazyLock<(Settings, [TransformedKey; 2])> = LazyLock::new(|| {
        let mut settings = Settings::for_new_database().unwrap();
        settings.kdf = KdfParams::Aes(AesKdf {
            salt: [0; 32],
            rounds: 1,
        });
        let mut key = |password: &str| {
            let password = PasswordKey::new(&SecretText::from(password.to_owned()));
            let parts: Vec<Box<dyn KeyComponent>> = vec![Box::new(password)];
            let key = CompositeKey::new(parts).unwrap();
            settings.renew_key(&key, &NoControl).unwrap()
        };
        // The settings belong to the last one.
        let wrong = key("wrong");
        let right = key("right");
        (settings, [right, wrong])
    });

    fn content(text: &str) -> Attachment {
        Attachment::new(SecretBytes::from(text.as_bytes().to_vec()), false)
    }

    fn database(title: &str) -> Database {
        let mut database = Database::new(Group::new("Top").unwrap());
        let mut version = EntryVersion::with_uuid(crate::model::Uuid::from_bytes([1; 16]));
        version.set_field("Title", title.into(), false);
        version.set_field("Password", "secret".into(), true);
        version.set_attachment("file", content("content"));
        let mut entry = crate::model::Entry::with_uuid(version.uuid);
        entry.current = version;
        database.root.entries.push(entry);
        database
    }

    /// A file with a payload, and the payload.
    fn file(document: xml::Document) -> (Vec<u8>, Payload) {
        let (settings, [key, _]) = &*CHEAP;
        let payload = Payload {
            xml: document.xml,
            attachments: document.attachments,
            inner_key: document.inner_key.inner().copy().unwrap(),
        };
        let content = Content {
            xml: payload.xml.expose(),
            attachments: &payload.attachments,
            inner_key: document.inner_key,
        };
        let file = kdbx::save(content, settings, key, &Limits::DESKTOP).unwrap();
        (file, payload)
    }

    /// A payload with a document that somebody else has written.
    fn written_by_others(xml: &str, attachments: Vec<Attachment>) -> xml::Document {
        xml::Document {
            xml: SecretBytes::from(xml.as_bytes().to_vec()),
            attachments,
            inner_key: NewInnerKey::generate().unwrap(),
        }
    }

    fn written(database: &Database) -> xml::Document {
        xml::write(database, &Limits::DESKTOP).unwrap()
    }

    fn proof(file: &[u8], expected: &Payload) -> Result<()> {
        prove(file, expected, &CHEAP.1[0], &Limits::DESKTOP)
    }

    #[test]
    fn what_was_saved_is_proven() {
        let (file, payload) = file(written(&database("a")));
        assert_eq!(proof(&file, &payload), Ok(()));
        let (settings, [key, _]) = &*CHEAP;
        let database = database("a");
        let saved = save(&database, settings, key, &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&saved, &Limits::DESKTOP).unwrap();
        let opened = open(&locked, key, &Limits::DESKTOP).unwrap();
        assert_eq!(opened.database.root, database.root);
    }

    /// One wrong bit anywhere, or a file that is not complete.
    #[test]
    fn a_damaged_file_is_not_proven() {
        let (file, payload) = file(written(&database("a")));
        for place in 0..file.len() {
            let mut damaged = file.clone();
            damaged[place] ^= 1;
            assert_eq!(
                proof(&damaged, &payload),
                Err(Error::SaveNotProven),
                "{place}"
            );
            assert_eq!(proof(&file[..place], &payload), Err(Error::SaveNotProven));
        }
    }

    /// Files that can be opened but hold something else than they should.
    #[test]
    fn a_file_with_another_content_is_not_proven() {
        let (right, payload) = file(written(&database("a")));
        let (other, other_payload) = file(written(&database("b")));
        assert_eq!(proof(&other, &other_payload), Ok(()));
        assert_eq!(proof(&other, &payload), Err(Error::SaveNotProven));

        let copy = |payload: &Payload| Payload {
            xml: SecretBytes::copy_of(payload.xml.expose()).unwrap(),
            attachments: payload.attachments.clone(),
            inner_key: payload.inner_key.copy().unwrap(),
        };
        let mut changed = copy(&payload);
        changed.attachments = vec![content("another")];
        assert_eq!(proof(&right, &changed), Err(Error::SaveNotProven));
        changed.attachments = Vec::new();
        assert_eq!(proof(&right, &changed), Err(Error::SaveNotProven));
        let mut changed = copy(&payload);
        changed.inner_key = other_payload.inner_key;
        assert_eq!(proof(&right, &changed), Err(Error::SaveNotProven));
        assert_eq!(proof(&right, &copy(&payload)), Ok(()));
    }

    /// The user could not open such a file either.
    #[test]
    fn a_file_for_another_key_is_not_proven() {
        let (file, payload) = file(written(&database("a")));
        let result = prove(&file, &payload, &CHEAP.1[1], &Limits::DESKTOP);
        assert_eq!(result, Err(Error::SaveNotProven));
    }

    /// The file is what was to be written, but the document in it is none, or
    /// means something else to the reader than to the writer.
    #[test]
    fn a_document_that_does_not_come_back_is_not_proven() {
        let start = "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?><KeePassFile>\
                     <Meta><Generator>KeeMesh</Generator></Meta><Root><Group>\
                     <UUID>AQEBAQEBAQEBAQEBAQEBAQ==</UUID>";
        let end = "</Group></Root></KeePassFile>";
        let result = |group: &str, attachments: Vec<Attachment>| {
            let document = written_by_others(&format!("{start}{group}{end}"), attachments);
            let (file, payload) = file(document);
            proof(&file, &payload)
        };
        assert_eq!(result("", vec![]), Ok(()));
        assert_eq!(result("<Name>n</Name>", vec![]), Ok(()));
        let attached = "<Entry><UUID>AgICAgICAgICAgICAgICAg==</UUID><Binary><Key>f</Key>\
                        <Value Ref=\"0\"></Value></Binary></Entry>";
        assert_eq!(result(attached, vec![content("a")]), Ok(()));
        for (group, attachments) in [
            // Not XML.
            ("<Times a=\"1\" a=\"2\"></Times>", vec![]),
            ("<Name>n</Notes>", vec![]),
            // Not a database.
            ("<UUID>?</UUID>", vec![]),
            // The reader finds something else.
            ("<Name>n</Name><Name>m</Name>", vec![]),
            ("<Notes>n</Notes><Name>m</Name>", vec![]),
            ("<Entry></Entry>", vec![]),
            ("<Name>a\u{D}</Name>", vec![]),
            (attached, vec![content("a"), content("b")]),
            (attached, vec![]),
        ] {
            let result = result(group, attachments);
            assert_eq!(result, Err(Error::SaveNotProven), "{group}");
        }
    }

    /// The document is compared piece by piece, and no piece is left out.
    #[test]
    fn a_difference_anywhere_in_a_large_document_is_found() {
        // Without protected values the document is the same for every key.
        let mut database = database("a");
        let fields = &mut database.root.entries[0].current.fields;
        fields.retain(|field| !field.protected);
        let entry = database.root.entries[0].clone();
        for number in 0..1500_u16 {
            let [high, low] = number.to_be_bytes();
            let mut entry = entry.clone();
            entry.current.uuid =
                crate::model::Uuid::from_bytes([[2 + high, low]; 8].concat().try_into().unwrap());
            database.root.entries.push(entry);
        }
        let original = written(&database);
        let size = original.xml.len();
        assert!(size > 200_000, "{size}");
        let text = str::from_utf8(original.xml.expose()).unwrap().to_owned();
        let attachments = original.attachments;
        let result = |text: String| {
            let (file, payload) = file(written_by_others(&text, attachments.clone()));
            proof(&file, &payload)
        };
        assert_eq!(result(text.clone()), Ok(()));
        // White space between two elements means nothing to the reader, but
        // the writer has none.
        let places = [0, size / 4, size / 2, size - 60_000, size - 100];
        let places = places.map(|from| from + text[from..].find("><").unwrap() + 1);
        for place in places.into_iter().chain([size]) {
            let (start, end) = text.split_at(place);
            let result = result(format!("{start}\n{end}"));
            assert_eq!(result, Err(Error::SaveNotProven), "{place}");
        }
    }

    /// Nothing is handed out that would not come back. Such a database cannot
    /// come from a file or from a change by [`crate::edit`].
    #[test]
    fn a_database_that_would_come_back_as_another_one_is_not_saved() {
        let (settings, [key, _]) = &*CHEAP;
        let save = |database: &Database| save(database, settings, key, &Limits::DESKTOP);
        let mut database = database("a");
        assert!(save(&database).is_ok());
        // The reader gives an identifier to an object without one.
        database.root.entries[0].current.uuid = crate::model::Uuid::ZERO;
        assert_eq!(save(&database), Err(Error::SaveNotProven));
    }

    /// The limits hold for the proof as for every other opening. The writer has
    /// the same ones, so the caller still learns which one it was.
    #[test]
    fn a_database_beyond_the_limits_is_not_saved() {
        let (settings, [key, _]) = &*CHEAP;
        let mut limits = Limits::DESKTOP;
        limits.content = 100;
        let result = save(&database("a"), settings, key, &limits);
        let is_limit = matches!(
            result,
            Err(Error::LimitExceeded {
                limit: LimitKind::Content,
                ..
            })
        );
        assert!(is_limit, "{result:?}");
        let (file, payload) = file(written(&database("a")));
        let result = prove(&file, &payload, key, &limits);
        assert_eq!(result, Err(Error::SaveNotProven));
    }
}
