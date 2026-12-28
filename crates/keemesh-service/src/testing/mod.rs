//! Small databases for the tests of this crate. Everything in them is
//! invented.

use std::{fs, path::Path, sync::Arc};

use keemesh_core::{
    crypto::{AesKdf, KdfParams, NoControl},
    edit,
    kdbx::{Confirmed, Settings},
    model::{Database, Time},
    secret::SecretText,
};

use crate::{
    Credentials, Session, Unlocked,
    jobs::Content,
    storage::{create_new, no_watch},
};

pub(crate) const PASSWORD: &str = "one two three";

/// A file of version 3.1 without the hash of its header, with the entry
/// "Mail". No program writes such a file; it was made by hand for the test.
pub(crate) const UNPROVEN: &[u8] = include_bytes!("unproven.kdbx");

pub(crate) fn credentials(password: &str) -> Credentials {
    Credentials {
        password: Some(SecretText::from(password.to_owned())),
        key_file: None,
    }
}

/// Creates a database whose key costs nothing.
pub(crate) fn create(path: &Path) {
    let database = edit::new_database("Example", "Example", Time::now()).unwrap();
    let mut settings = Settings::for_new_database().unwrap();
    settings.kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 1,
    });
    let key = credentials(PASSWORD).into_key(true).unwrap();
    let key = settings.renew_key(&key, &NoControl).unwrap();
    let content = Content {
        database: Arc::new(database),
        settings: Arc::new(settings),
        key: Arc::new(key),
    };
    create_new(path, &content.to_file().unwrap(), &no_watch).unwrap();
}

/// Opens a file from [`create`].
pub(crate) fn unlock(session: &Session) -> Unlocked {
    let job = session.unlock_job(credentials(PASSWORD), Confirmed::nothing());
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
