//! Files of databases: real ones, and cheap ones for many runs.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use keemesh_core::{
    Error, Result,
    crypto::{AesKdf, KdfParams, NoControl},
    error::{Damage, FieldProblem},
    file,
    kdbx::{Limits, LockedFile, Settings, TransformedKey},
    key::{CompositeKey, KeyComponent, PasswordKey},
    merge::{
        Change, FileSettings, Merged, MergedSettings, ObjectChange, ObjectKind, merge,
        merge_settings,
    },
    model::{Database, Group},
    secret::SecretText,
};
use keemesh_sync::fingerprint::Checksum;

use crate::contents::has_only_dropped;

/// Everything that a file holds.
#[derive(Debug, Clone)]
pub(crate) struct Content {
    pub(crate) database: Database,
    pub(crate) settings: Settings,
}

impl Content {
    pub(crate) fn merge(&self, other: &Self) -> Result<(Merged, MergedSettings)> {
        let settings = merge_settings(
            FileSettings {
                settings: &self.settings,
                meta: &self.database.meta,
            },
            FileSettings {
                settings: &other.settings,
                meta: &other.database.meta,
            },
        )?;
        Ok((merge(&self.database, &other.database)?, settings))
    }
}

/// Turns contents into files and back.
pub(crate) trait Format: Send + Sync {
    /// `number` is different for every file, as the random values are that make
    /// every save different.
    fn write(&self, content: &Content, number: u64) -> Vec<u8>;
    fn read(&self, file: &[u8]) -> Result<Arc<Content>>;

    /// Whether the content of one file has everything that is in another one,
    /// but for what is too old for the history.
    fn contains(&self, file: &[u8], other: &[u8]) -> bool {
        file == other || has_all_of(&self.read(file).unwrap(), &self.read(other).unwrap())
    }
}

/// Whether a merge takes nothing from the other content but versions of entries
/// that nobody misses.
///
/// A merge can take a version back that a full history has dropped (KDBX-11): it
/// always keeps the one that was the current one in the other file.
///
/// A group has no history. Of two states from the same second the one counts that
/// is at the target (SYNC-17), so either one can be left after several targets.
pub(crate) fn has_all_of(content: &Content, other: &Content) -> bool {
    let (merged, settings) = content.merge(other).unwrap();
    let (own, other) = (&content.database, &other.database);
    let mut changes = merged.local.objects.iter();
    let is_same = changes.all(|change| is_tie(own, other, change)) && !settings.is_local_changed;
    is_same && (!merged.local.others || has_only_dropped(own, other))
}

/// Whether both sides have this group as new as each other at the same place, and
/// the own one has tags if the other one has some.
fn is_tie(own: &Database, other: &Database, change: &ObjectChange) -> bool {
    if (change.kind, change.change) != (ObjectKind::Group, Change::Changed) {
        return false;
    }
    let [own, other] = [own, other].map(|all| all.group(change.uuid).unwrap());
    let times = |group: &Group| {
        let times = group.times.as_ref().unwrap();
        [&times.last_modified, &times.location_changed].map(|time| time.get().unwrap())
    };
    times(own) == times(other) && (own.tags.is_some() || other.tags.is_none())
}

/// Whether a target with this content does not have to be written for the other
/// one (SYNC-22).
pub(crate) fn needs_nothing(target: &Content, other: &Content) -> bool {
    let (merged, settings) = other.merge(target).unwrap();
    merged.remote.is_empty() && !settings.is_remote_changed
}

/// What a content lacks of another one, for the report of a failure.
pub(crate) fn lacks(content: &Content, other: &Content) -> String {
    let (merged, settings) = content.merge(other).unwrap();
    let is_changed = settings.is_local_changed;
    format!("{:?}, settings: {is_changed}", merged.local)
}

/// Files with nothing in them but a number. The content is kept elsewhere. They have the
/// structure of a database: the number is where a real one has its master seed, and the
/// closing block tells whether all of it is there.
///
/// All have the same size, so only time and number tell two versions apart.
#[derive(Default)]
pub(crate) struct Shelf {
    contents: Mutex<HashMap<u64, Arc<Content>>>,
    /// Which file has everything of which other one.
    contained: Mutex<HashMap<(Checksum, Checksum), bool>>,
}

/// The signature, the version 4.1, and the field with the master seed, which has 32
/// bytes.
const START: &[u8] = b"\x03\xD9\xA2\x9A\x67\xFB\x4B\xB5\x01\x00\x04\x00\x04\x20\x00\x00\x00";
/// The rest of the master seed, and the field that ends the header.
const REST: &[u8] = &[0; 32 - size_of::<u64>() + 5];
pub(crate) const HEADER: usize = START.len() + size_of::<u64>() + REST.len();
/// The header is in the first half.
pub(crate) const SIZE: usize = 256;
/// The hash and the HMAC of the header, and the HMAC of the only block.
const HASHES: usize = 3 * 32;
/// The closing block: its HMAC and its size.
const CLOSING: usize = 32 + size_of::<i32>();
/// Where the checksum is that tells a damaged file. Nothing of it comes before.
const SUM_AT: usize = SIZE - CLOSING - 8;

fn sum(bytes: &[u8]) -> [u8; 8] {
    let checksum = Checksum::of(bytes);
    checksum.as_bytes()[..8].try_into().unwrap()
}

impl Format for Shelf {
    fn write(&self, content: &Content, number: u64) -> Vec<u8> {
        let mut file = START.to_vec();
        file.extend(number.to_le_bytes());
        file.extend(REST);
        file.resize(HEADER + HASHES, 0);
        let block = SIZE - CLOSING - file.len() - size_of::<i32>();
        file.extend(i32::try_from(block).unwrap().to_le_bytes());
        file.resize(SUM_AT, 0);
        file.extend(sum(&file));
        file.resize(SIZE, 0);
        let mut contents = self.contents.lock().unwrap();
        let before = contents.insert(number, Arc::new(content.clone()));
        assert!(before.is_none(), "the number {number} is not new");
        file
    }

    fn read(&self, file: &[u8]) -> Result<Arc<Content>> {
        if file.get(..START.len()) != Some(START) {
            let is_cut = START.starts_with(file);
            let problem = Damage::Header(FieldProblem::Truncated);
            return Err(if is_cut {
                Error::Damaged(problem)
            } else {
                Error::NotKdbx
            });
        }
        let damaged = Err(Error::Damaged(Damage::Padding));
        if file.len() != SIZE || sum(&file[..SUM_AT]) != file[SUM_AT..][..8] {
            return damaged;
        }
        let number = file[START.len()..][..8].try_into().unwrap();
        let contents = self.contents.lock().unwrap();
        Ok(Arc::clone(&contents[&u64::from_le_bytes(number)]))
    }

    fn contains(&self, file: &[u8], other: &[u8]) -> bool {
        let key = (Checksum::of(file), Checksum::of(other));
        let known = self.contained.lock().unwrap().get(&key).copied();
        known.unwrap_or_else(|| {
            let is_contained =
                file == other || has_all_of(&self.read(file).unwrap(), &self.read(other).unwrap());
            self.contained.lock().unwrap().insert(key, is_contained);
            is_contained
        })
    }
}

/// Real files, with a key derivation that costs nothing.
pub(crate) struct Kdbx;

static KEY: LazyLock<(Settings, TransformedKey)> = LazyLock::new(|| {
    let mut settings = Settings::for_new_database().unwrap();
    settings.kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 1,
    });
    let password = PasswordKey::new(&SecretText::from("invented".to_owned()));
    let parts: Vec<Box<dyn KeyComponent>> = vec![Box::new(password)];
    let key = CompositeKey::new(parts).unwrap();
    let key = settings.renew_key(&key, &NoControl).unwrap();
    (settings, key)
});

/// The settings that all databases of the tests have at first.
pub(crate) fn settings() -> Settings {
    KEY.0.clone()
}

impl Format for Kdbx {
    fn write(&self, content: &Content, _: u64) -> Vec<u8> {
        file::save(
            &content.database,
            &content.settings,
            &KEY.1,
            &Limits::DESKTOP,
        )
        .unwrap()
    }

    fn read(&self, file: &[u8]) -> Result<Arc<Content>> {
        let locked = LockedFile::read(file, &Limits::DESKTOP)?;
        let opened = file::open(&locked, &KEY.1, &Limits::DESKTOP)?;
        Ok(Arc::new(Content {
            database: opened.database,
            settings: opened.settings,
        }))
    }
}
