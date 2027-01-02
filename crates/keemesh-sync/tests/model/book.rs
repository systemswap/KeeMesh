//! What the users have entered, and where it is.

use std::{collections::HashSet, sync::LazyLock};

use keemesh_core::{
    crypto::{AesKdf, KdfParams, NoControl},
    error::{Error, Result},
    file,
    kdbx::{Compression, Confirmed, Limits, LockedFile, Settings, TransformedKey},
    key::{CompositeKey, KeyComponent, PasswordKey},
    model::{Database, EntryVersion, Uuid},
    secret::SecretText,
};

/// A database with its settings.
#[derive(Debug, Clone)]
pub(crate) struct Content {
    pub(crate) database: Database,
    pub(crate) settings: Settings,
}

/// The settings of every database here, and the key for them. Nobody waits for it.
static KEY: LazyLock<(Settings, TransformedKey)> = LazyLock::new(|| {
    let mut settings = Settings::for_new_database().unwrap();
    settings.kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 1,
    });
    // Nobody looks at the size, and there are very many files.
    settings.compression = Compression::None;
    let key = key_of(PASSWORD).unwrap();
    let key = settings.renew_key(&key, &NoControl).unwrap();
    (settings, key)
});

/// The password of every database here.
pub(crate) const PASSWORD: &str = "invented";

/// The key of a database that has only this password.
pub(crate) fn key_of(password: &str) -> Result<CompositeKey> {
    let password = PasswordKey::new(&SecretText::from(password.to_owned()));
    let parts: Vec<Box<dyn KeyComponent>> = vec![Box::new(password)];
    CompositeKey::new(parts)
}

pub(crate) fn settings() -> Settings {
    KEY.0.clone()
}

impl Content {
    /// A new file. Each one has other bytes.
    pub(crate) fn to_file(&self) -> Vec<u8> {
        file::save(&self.database, &self.settings, &KEY.1, &Limits::DESKTOP).unwrap()
    }

    pub(crate) fn from_file(file: &[u8]) -> Result<Self> {
        let locked = LockedFile::read(file, &Limits::DESKTOP)?;
        let opened = match file::open(&locked, &KEY.1, &Limits::DESKTOP) {
            // Another program takes a new salt with every save.
            Err(Error::KeyDoesNotFit) => {
                let key =
                    locked.derive_key(&key_of(PASSWORD)?, &Confirmed::nothing(), &NoControl)?;
                file::open(&locked, &key, &Limits::DESKTOP)?
            }
            result => result?,
        };
        let mut settings = opened.settings;
        // So that the key of all others fits.
        settings.kdf = KEY.0.kdf.clone();
        Ok(Self {
            database: opened.database,
            settings,
        })
    }
}

/// Everything that stands in one version of an entry, as single facts.
fn facts_of(entry: Uuid, version: &EntryVersion, facts: &mut HashSet<Fact>) {
    for field in &version.fields {
        let text = format!("{}={}", field.name.expose(), field.value.expose());
        facts.insert(Fact { entry, text });
    }
    for file in &version.attachments {
        let content = file.content.data().expose();
        let text = format!("{}: {content:?}", file.name.expose());
        facts.insert(Fact { entry, text });
    }
}

/// One thing that a user has entered: in which entry, and what.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Fact {
    pub(crate) entry: Uuid,
    pub(crate) text: String,
}

/// All facts in a database, also those in earlier versions.
pub(crate) fn facts(database: &Database) -> HashSet<Fact> {
    let mut facts = HashSet::new();
    for entry in database.entries() {
        for version in entry.versions() {
            facts_of(entry.uuid(), version, &mut facts);
        }
    }
    facts
}

/// The facts of a file, or `None` if nobody can open it.
pub(crate) fn facts_in(file: &[u8]) -> Option<HashSet<Fact>> {
    Some(facts(&Content::from_file(file).ok()?.database))
}

/// What the users have entered and saved and not deleted.
#[derive(Debug, Clone, Default)]
pub(crate) struct Book(HashSet<Fact>);

impl Book {
    pub(crate) fn note(&mut self, facts: impl IntoIterator<Item = Fact>) {
        self.0.extend(facts);
    }

    pub(crate) fn join(&mut self, other: &Self) {
        self.0.extend(other.0.iter().cloned());
    }

    /// What is in the book and not in these facts.
    pub(crate) fn missing_in(&self, facts: &HashSet<Fact>) -> Vec<String> {
        let mut missing: Vec<_> = self.0.difference(facts).collect();
        missing.sort();
        missing.iter().map(|fact| fact.text.clone()).collect()
    }
}
