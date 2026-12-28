//! No debug output and no error text shows a secret (TEST-32).

use std::fmt::Debug;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Error,
    crypto::NewInnerKey,
    edit, file,
    kdbx::{Attachment, Content, Limits, LockedFile},
    key::{KeyFile, PasswordKey},
    model::Time,
    refs, search,
    secret::{SecretBytes, SecretKey, SecretText},
    totp, xml,
};
use sha2::{Digest, Sha256};

use crate::{
    forge::{self, Forge},
    support::{TestKey, unlock},
};

const PASSWORD: &str = "Tell-Tale-Password-1";
const ENTRY_PASSWORD: &str = "Tell-Tale-Password-2";
const TITLE: &str = "Tell-Tale-Title";
const ATTACHMENT: &str = "Tell-Tale-Appendix";
const UNKNOWN: &str = "Tell-Tale-Unknown-Field";
const ARGON2_SECRET: &str = "Tell-Tale-Argon2-Pepper";
const KEY: [u8; 32] = *b"Tell-Tale-Key-Of-The-Key-File-32";

/// Parts of the secrets in all forms in which they could show up: as text, as
/// hexadecimal digits, as Base64 and as a list of numbers.
struct Needles(Vec<String>);

impl Needles {
    fn new(secrets: &[&[u8]]) -> Self {
        let mut needles = Vec::new();
        for secret in secrets {
            // Both ends, so that an output that is cut off is noticed as well.
            for part in [&secret[..6], &secret[secret.len() - 6..]] {
                let list = |separator: &str, format: fn(&u8) -> String| {
                    part.iter().map(format).collect::<Vec<_>>().join(separator)
                };
                needles.push(list("", |byte| format!("{byte:02x}")));
                needles.push(list("", |byte| format!("{byte:02X}")));
                needles.push(list(", ", u8::to_string));
                needles.push(list(", ", |byte| format!("0x{byte:02x}")));
                needles.push(list(", ", |byte| format!("{byte:02x}")));
                if part.is_ascii() {
                    needles.push(String::from_utf8(part.to_vec()).unwrap());
                }
            }
            needles.push(STANDARD.encode(&secret[..6]));
        }
        Self(needles)
    }

    fn assert_absent(&self, what: &str, text: &str) {
        // The form with line breaks shows a list with one number in a line.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for needle in &self.0 {
            assert!(!text.contains(needle), "{what} shows {needle}: {text}");
        }
    }

    fn assert_debug(&self, what: &str, value: &dyn Debug) {
        self.assert_absent(what, &format!("{value:?}"));
        self.assert_absent(what, &format!("{value:#?}"));
    }
}

fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

#[test]
fn the_search_for_secrets_finds_them() {
    let needles = Needles::new(&[TITLE.as_bytes()]);
    for text in [
        TITLE.to_string(),
        format!("{:?}", TITLE.as_bytes()),
        format!("{:#?}", TITLE.as_bytes()),
        STANDARD.encode(TITLE),
        format!("{:02x?}", TITLE.as_bytes()),
    ] {
        let found = std::panic::catch_unwind(|| needles.assert_absent("", &text));
        assert!(found.is_err(), "{text}");
    }
}

#[test]
fn debug_output_of_the_types_for_secrets_and_keys() {
    let password = SecretText::from(PASSWORD.to_string());
    let needles = Needles::new(&[PASSWORD.as_bytes(), &sha256(PASSWORD.as_bytes()), &KEY]);
    needles.assert_debug("SecretText", &password);
    needles.assert_debug("SecretBytes", &SecretBytes::copy_of(&KEY).unwrap());
    needles.assert_debug("SecretKey", &SecretKey::<32>::copy_of(&KEY).unwrap());
    needles.assert_debug("PasswordKey", &PasswordKey::new(&password));
    needles.assert_debug("KeyFile", &KeyFile::parse(&KEY).unwrap());
    let key = TestKey {
        password: Some(PASSWORD.into()),
        key_file: Some(KEY.to_vec()),
    };
    needles.assert_debug("CompositeKey", &key.composite());
}

/// A file in which every kind of content is a secret that can be recognised.
fn telltale(forge: Forge) -> (Vec<u8>, Vec<u8>) {
    let xml = format!(
        "<KeePassFile><Meta><Binaries>\
         <Binary ID=\"0\">{}</Binary></Binaries></Meta><Root><Group><Entry>\
         <String><Key>Title</Key><Value>{TITLE}</Value></String>\
         <String><Key>Password</Key>\
         <Value ProtectInMemory=\"True\">{ENTRY_PASSWORD}</Value></String>\
         <Binary><Key>a.txt</Key><Value Ref=\"0\"/></Binary>\
         </Entry></Group></Root></KeePassFile>",
        STANDARD.encode(ATTACHMENT)
    );
    let mut kdf = forge.kdf.clone();
    if forge.major == 4 {
        kdf = forge::kdf_argon2(forge::KDF_ARGON2ID, 1 << 20, 1, 1, 0x13);
        kdf.push((0x42, "K".into(), ARGON2_SECRET.into()));
    }
    let forge = Forge {
        kdf,
        extra_inner: vec![(2, (77, UNKNOWN.into()))],
        ..forge
    };
    let inner_key = vec![7; 64];
    (forge.file(&xml, PASSWORD), inner_key)
}

#[test]
fn debug_output_of_files_and_what_they_contain() {
    let key = TestKey::password(PASSWORD);
    for forge in [Forge::default(), Forge::version_3_1()] {
        let (data, inner_key) = telltale(forge);
        let needles = Needles::new(&[
            PASSWORD.as_bytes(),
            ENTRY_PASSWORD.as_bytes(),
            TITLE.as_bytes(),
            ATTACHMENT.as_bytes(),
            UNKNOWN.as_bytes(),
            ARGON2_SECRET.as_bytes(),
            &inner_key,
            b"<KeePassFile>",
        ]);
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        needles.assert_debug("LockedFile", &locked);
        needles.assert_debug("FileHeader", locked.header());
        let (file, transformed) = unlock(&data, &key).unwrap();
        needles.assert_debug("UnlockedFile", &file);
        needles.assert_debug("Settings", &file.settings);
        needles.assert_debug("Payload", &file.payload);
        needles.assert_debug("InnerKey", &file.payload.inner_key);
        needles.assert_debug("TransformedKey", &transformed);
        needles.assert_debug("InnerStream", &file.payload.inner_key.stream().unwrap());

        let new_key = NewInnerKey::generate().unwrap();
        needles.assert_debug("NewInnerKey", &new_key);
        let content = Content {
            xml: file.payload.xml.expose(),
            attachments: &[Attachment::new(ATTACHMENT.as_bytes().to_vec().into(), true)],
            inner_key: new_key,
        };
        needles.assert_debug("Content", &content);
        needles.assert_debug("Attachment", &content.attachments[0]);
    }
}

/// The database in memory, and what the functions that work with it give back.
#[test]
fn debug_output_of_a_database_and_what_works_with_it() {
    const NOTES: &str = "Tell-Tale-Notes";
    const OTP: &str = "KRSWY3BNKRQWYZJNKNSWG4TFOQWVI33U";
    const GROUP: &str = "Tell-Tale-Group";
    const TAG: &str = "Tell-Tale-Tag";
    const ICON: &str = "Tell-Tale-Icon";
    const CUSTOM: &str = "Tell-Tale-Custom-Field";
    let time = Time::from_unix(1_790_000_000).unwrap();
    let (data, _) = telltale(Forge::default());
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let (_, key) = unlock(&data, &TestKey::password(PASSWORD)).unwrap();
    let mut opened = file::open(&locked, &key, &Limits::DESKTOP).unwrap();
    let database = &mut opened.database;
    let address = format!("otpauth://totp/{TITLE}:{TITLE}?secret={OTP}&issuer={NOTES}");
    let id = database.root.entries[0].uuid();
    let mut version = database.root.entries[0].current.clone();
    for (name, value) in [("Notes", NOTES), ("otp", &address), (CUSTOM, CUSTOM)] {
        version.set_field(name, value.into(), false);
    }
    version.set_field("URL", format!("{{REF:P@T:{TITLE}}}").as_str().into(), false);
    version.tags = Some(TAG.into());
    edit::change_entry(database, id, version, time).unwrap();
    let mut group = edit::GroupProperties::of(&database.root).unwrap();
    group.name = GROUP.into();
    group.notes = NOTES.into();
    let root = database.root.uuid;
    edit::add_group(database, root, &group, time).unwrap();
    edit::set_name(database, GROUP, time).unwrap();
    edit::set_description(database, NOTES, time).unwrap();
    edit::add_icon(database, SecretBytes::copy_of(&KEY).unwrap(), ICON, time).unwrap();

    let stored = totp::stored(&database.root.entries[0].current).unwrap();
    let setup = stored[0].setup.as_ref().unwrap();
    let codes = setup.codes(time).unwrap();
    let resolved = refs::resolve_field(database, &database.root.entries[0], "URL").unwrap();
    assert_eq!(resolved.text.expose(), ENTRY_PASSWORD);
    let query = search::Query::parse(&format!("{NOTES} tag:{TAG}")).unwrap();
    let found = search::search(database, &query, &[]).unwrap();
    let document = xml::write(database, &Limits::DESKTOP).unwrap();

    let needles = Needles::new(&[
        PASSWORD.as_bytes(),
        ENTRY_PASSWORD.as_bytes(),
        TITLE.as_bytes(),
        ATTACHMENT.as_bytes(),
        NOTES.as_bytes(),
        GROUP.as_bytes(),
        TAG.as_bytes(),
        ICON.as_bytes(),
        CUSTOM.as_bytes(),
        OTP.as_bytes(),
        setup.secret().expose(),
        codes.current.expose().as_bytes(),
        codes.next.expose().as_bytes(),
        &KEY,
    ]);
    needles.assert_debug("Database", database);
    needles.assert_debug("GroupProperties", &group);
    needles.assert_debug("Stored", &stored);
    needles.assert_debug("Codes", &codes);
    needles.assert_debug("Resolved", &resolved);
    needles.assert_debug("Query", &query);
    needles.assert_debug("Found", &found);
    needles.assert_debug("Document", &document);
    needles.assert_debug("Opened", &opened);
}

/// Everything that can go wrong with a telltale file: wrong key, damage in
/// every byte, damage of the content by somebody who knows the key.
#[test]
fn error_texts_of_damaged_files() {
    let needles = Needles::new(&[
        PASSWORD.as_bytes(),
        &sha256(PASSWORD.as_bytes()),
        ENTRY_PASSWORD.as_bytes(),
        TITLE.as_bytes(),
        ATTACHMENT.as_bytes(),
        UNKNOWN.as_bytes(),
        ARGON2_SECRET.as_bytes(),
    ]);
    let assert_error = |error: &Error| {
        needles.assert_absent("Display", &error.to_string());
        needles.assert_debug("Debug", error);
        assert!(std::error::Error::source(error).is_none());
        // Short enough for a line of the log, whatever the file contains.
        assert!(error.to_string().len() < 150, "{error}");
    };
    let key = TestKey::password(PASSWORD);
    for forge in [Forge::default(), Forge::version_3_1()] {
        let (data, _) = telltale(forge.clone());
        let wrong = TestKey::password("another password");
        assert_error(&unlock(&data, &wrong).err().unwrap());
        let mut errors = 0;
        for index in 0..data.len() {
            let mut changed = data.clone();
            changed[index] ^= 0x20;
            if let Err(error) = unlock(&changed, &key) {
                assert_error(&error);
                errors += 1;
            }
        }
        assert!(errors > 300, "{errors}");

        let secret = format!("<{TITLE}><{ENTRY_PASSWORD} {ATTACHMENT}=></{UNKNOWN}>");
        for (inner, xml) in [
            (forge.parts("<KeePassFile/>").0, secret.as_bytes()),
            (vec![(1, TITLE.into()), (2, vec![7; 64])], b"<a/>"),
        ] {
            let data = forge.file_from_parts(&inner, xml, PASSWORD);
            if let Err(error) = unlock(&data, &key) {
                assert_error(&error);
            }
        }
    }
    for content in [
        format!(
            "<KeyFile><Meta><Version>1.0</Version></Meta><Key><Data>{TITLE}!</Data></Key></KeyFile>"
        ),
        format!(
            "<KeyFile><Meta><Version>{TITLE}</Version></Meta><Key><Data>x</Data></Key></KeyFile>"
        ),
        format!(
            "<KeyFile><Meta><Version>2.0</Version></Meta><Key>\
             <Data Hash=\"{TITLE}\">{}</Data></Key></KeyFile>",
            "AB".repeat(32)
        ),
        format!("<KeyFile><Meta></{TITLE}></KeyFile>"),
    ] {
        assert_error(&KeyFile::parse(content.as_bytes()).err().unwrap());
    }
}
