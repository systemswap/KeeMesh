//! Small databases for the tests of this crate. Everything in them is
//! invented.

#[allow(clippy::expect_used, clippy::panic, clippy::print_stderr)]
pub(crate) mod smb;
/// What the servers have in common.
#[allow(clippy::expect_used, clippy::panic, clippy::print_stdout)]
#[path = "../../../keemesh-sync/tests/support/mod.rs"]
pub(crate) mod support;
#[allow(clippy::expect_used, clippy::panic, clippy::print_stderr)]
pub(crate) mod webdav;

use std::{fs, path::Path, sync::Arc};

use keemesh_core::{
    crypto::{AesKdf, KdfParams, NoControl},
    edit,
    kdbx::{Confirmed, Settings},
    model::{Database, Time},
    secret::SecretText,
};
use keemesh_platform::testing::MemorySecrets;

use crate::{
    Credentials, Session, Unlocked,
    jobs::Content,
    storage::{create_new, no_watch},
    sync::SignIns,
};

pub(crate) const PASSWORD: &str = "one two three";

/// A file of version 3.1 without the hash of its header, with the entry
/// "Mail". No program writes such a file; it was made by hand for the test.
pub(crate) const UNPROVEN: &[u8] = include_bytes!("unproven.kdbx");

/// A file of version 3.1, and its password.
pub(crate) const OLD_FORMAT: &[u8] =
    include_bytes!("../../../../tests/corpus/files/kdbx31-password.kdbx");
pub(crate) const OLD_FORMAT_PASSWORD: &str = "Invented corpus passphrase ä€ 1";

/// For a test without servers.
pub(crate) fn no_sign_ins() -> Arc<SignIns> {
    Arc::new(SignIns::new(Arc::new(MemorySecrets::default())))
}

pub(crate) fn credentials(password: &str) -> Credentials {
    Credentials {
        password: Some(SecretText::from(password.to_owned())),
        key_file: None,
    }
}

/// A key derivation that costs nothing. The salt is not in use yet.
pub(crate) fn quick_kdf() -> KdfParams {
    KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 1,
    })
}

/// A content with a new salt.
pub(crate) fn content(database: Database, mut settings: Settings, password: &str) -> Content {
    let master_key = credentials(password).into_key(true).unwrap();
    let key = settings.renew_key(&master_key, &NoControl).unwrap();
    Content {
        database: Arc::new(database),
        settings: Arc::new(settings),
        key: Arc::new(key),
        master_key: Arc::new(master_key),
    }
}

/// Creates a database whose key costs nothing.
pub(crate) fn create(path: &Path) {
    let database = edit::new_database("Example", "Example", Time::now()).unwrap();
    let mut settings = Settings::for_new_database().unwrap();
    settings.kdf = quick_kdf();
    let content = content(database, settings, PASSWORD);
    create_new(path, &content.to_file().unwrap(), &no_watch).unwrap();
}

/// Opens a file from [`create`].
pub(crate) fn unlock(session: &Session) -> Unlocked {
    unlock_with(session, PASSWORD)
}

pub(crate) fn unlock_with(session: &Session, password: &str) -> Unlocked {
    let job = session.unlock_job(credentials(password), Confirmed::nothing());
    job.run(&NoControl).unwrap()
}

/// An open session with a file that is saved.
pub(crate) fn open(path: &Path) -> Session {
    if !path.exists() {
        create(path);
    }
    let mut session = Session::new(path.to_owned());
    assert!(session.unlocked(unlock(&session)));
    session
}

/// Adds an entry with this title.
pub(crate) fn add(session: &mut Session, title: &str) {
    session
        .change(|database, now| add_to(database, title, now))
        .unwrap();
}

pub(crate) fn add_to(database: &mut Database, title: &str, now: Time) -> keemesh_core::Result<()> {
    let mut version = edit::new_entry(database)?;
    version.set_field("Title", title.into(), false);
    let top = database.root.uuid;
    edit::add_entry(database, top, version, now).map(|_| ())
}

pub(crate) fn titles(database: &Database) -> Vec<String> {
    let entries = database.root.entries.iter();
    entries
        .map(|entry| entry.current.title().to_owned())
        .collect()
}

/// The titles in the file, whoever has written it.
pub(crate) fn titles_in(path: &Path) -> Vec<String> {
    assert!(fs::metadata(path).unwrap().is_file());
    let session = open(path);
    titles(session.database().unwrap())
}
