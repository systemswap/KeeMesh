//! Merging the content of two files (SYNC-20a, SYNC-22, SYNC-25a).

use std::sync::Arc;

use keemesh_core::{
    Error, Result,
    key::FileContext,
    merge::{self, Changes, FileSettings, Log, MergeProblem, Merged, Side, merge_settings},
    model::Database,
};

use crate::jobs::Content;

/// What comes out if another version is merged into the open one.
#[derive(Debug)]
pub(crate) struct MergeResult {
    /// The merged content, or `None` if the open one can stay as it is.
    pub(crate) content: Option<Content>,
    /// What is different in it.
    pub(crate) changes: Changes,
    pub(crate) log: Log,
    /// Whether the other version lacks something (SYNC-22), or its file is
    /// locked with another master key than the one with which the database is
    /// saved from now on (PW-11).
    pub(crate) is_other_behind: bool,
    /// Whether the other version lacks anything at all, also what is no reason to
    /// write a target. If it is the own file, nothing else has that.
    pub(crate) is_other_incomplete: bool,
}

impl MergeResult {
    /// The file of the other version has to be written in any case, for a reason
    /// that the content does not show.
    pub(crate) fn needs_file(&mut self) {
        self.is_other_behind = true;
        self.is_other_incomplete = true;
    }
}

/// Merges another version into the open one. Neither of them is changed.
///
/// `other` was repaired already, see [`merge::repair`]. The own one is usually in
/// order; if not, it is repaired here, because another device would never be in
/// sync with it otherwise.
///
/// This does not choose between two different master keys (PW-11). The key goes
/// with the settings of the key derivation, so a file with another master key and
/// newer settings would bring its own one along. [`crate::keys::KeyRing`] opens
/// only files with the master key of the session.
///
/// # Errors
///
/// Those of [`merge::merge`] and [`merge_settings`].
pub(crate) fn merge(own: &Content, other: &Content) -> Result<MergeResult> {
    // First, because a file without a proof for its header may have been
    // decrypted wrongly.
    let settings = merge_settings(settings_of(own), settings_of(other))?;
    let (merged, is_repaired) = merge_databases(&own.database, &other.database)?;
    let is_changed = is_repaired || !merged.local.is_empty() || settings.is_local_changed;
    let key_from = match settings.key_from {
        Side::Local => own,
        Side::Remote => other,
    };
    let key = &key_from.key;
    // The next save would refuse another key, and nothing could be saved any
    // more.
    if !settings.settings.is_own_key(key) {
        return Err(Error::Merge(MergeProblem::NotProven));
    }
    // Nothing in the content says so: whoever has the old password could open
    // that file for ever.
    let context = FileContext::new(key.kdf().salt());
    let has_same_key = other.master_key.is_same(&key_from.master_key, &context)?;
    let is_other_file = settings.is_remote_changed || !has_same_key;
    Ok(MergeResult {
        content: is_changed.then(|| Content {
            database: Arc::new(merged.database),
            settings: Arc::new(settings.settings),
            key: Arc::clone(key),
            master_key: Arc::clone(&key_from.master_key),
        }),
        changes: merged.local,
        log: merged.log,
        is_other_behind: !merged.remote.is_empty() || is_other_file,
        is_other_incomplete: !merged.is_remote_complete || is_other_file,
    })
}

fn settings_of(content: &Content) -> FileSettings<'_> {
    FileSettings {
        settings: &content.settings,
        meta: &content.database.meta,
    }
}

/// Merges two databases, and says whether the own one had to be repaired before.
fn merge_databases(own: &Database, other: &Database) -> Result<(Merged, bool)> {
    match merge::merge(own, other) {
        Err(Error::Merge(MergeProblem::RepeatedIdentifier)) => {
            let mut own = own.copy()?;
            merge::repair(&mut own)?;
            Ok((merge::merge(&own, other)?, true))
        }
        merged => Ok((merged?, false)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use keemesh_core::{
        edit,
        kdbx::{Settings, VariantDictionary, VariantValue},
        model::Time,
    };

    use super::*;
    use crate::testing::{PASSWORD, add_to, content, quick_kdf};

    fn database() -> Database {
        let now = Time::now();
        let mut database = edit::new_database("Example", "Example", now).unwrap();
        add_to(&mut database, "entry", now).unwrap();
        database
    }

    /// The database as a file that was locked by somebody with this password.
    fn locked_with(database: &Database, password: &str) -> Content {
        let mut settings = Settings::for_new_database().unwrap();
        settings.kdf = quick_kdf();
        content(database.copy().unwrap(), settings, password)
    }

    /// The content is the same, and only the key says that this file is not in
    /// order.
    #[test]
    fn a_file_with_another_master_key_is_behind() {
        let database = database();
        let own = locked_with(&database, PASSWORD);
        let old = locked_with(&database, "the old password");
        let merged = merge(&own, &old).unwrap();
        assert!(merged.is_other_behind);
        // Here nothing is new, and the key stays.
        assert!(merged.content.is_none() && merged.changes.is_empty());
        // The content of the other file never brings its key along.
        let mut newer = old.clone();
        let mut database = database.copy().unwrap();
        add_to(&mut database, "another", Time::now()).unwrap();
        newer.database = Arc::new(database);
        let merged = merge(&own, &newer).unwrap();
        assert!(merged.is_other_behind);
        let content = merged.content.unwrap();
        assert!(Arc::ptr_eq(&content.key, &own.key));
        assert!(Arc::ptr_eq(&content.master_key, &own.master_key));
    }

    /// Every other program takes a new salt for every save. Two devices would
    /// write their files to and fro for ever.
    #[test]
    fn another_salt_is_no_other_master_key() {
        let database = database();
        let own = locked_with(&database, PASSWORD);
        let other = locked_with(&database, PASSWORD);
        assert_ne!(own.key.kdf().salt(), other.key.kdf().salt());
        let merged = merge(&own, &other).unwrap();
        assert!(!merged.is_other_behind && merged.content.is_none());
    }

    /// Both have the same identifier twice. Neither file is in order, and no
    /// entry is new.
    #[test]
    fn repeated_identifiers_are_a_change() {
        let mut database = database();
        add_to(&mut database, "twin", Time::now()).unwrap();
        let uuid = database.root.entries[0].uuid();
        database.root.entries[1].current.uuid = uuid;
        let own = locked_with(&database, PASSWORD);
        let mut other = own.clone();
        merge::repair(Arc::make_mut(&mut other.database)).unwrap();
        let merged = merge(&own, &other).unwrap();
        assert!(merged.changes.is_empty() && !merged.is_other_behind);
        let content = merged.content.unwrap();
        let uuids = content.database.entries().map(|entry| entry.uuid());
        assert_eq!(uuids.collect::<BTreeSet<_>>().len(), 2);
    }

    /// Something in the header that the database knows nothing of.
    #[test]
    fn other_settings_are_a_change() {
        let database = database();
        let own = locked_with(&database, PASSWORD);
        let mut other = own.clone();
        let mut data = VariantDictionary::new();
        data.set("key", VariantValue::UInt32(1));
        Arc::make_mut(&mut other.settings).public_custom_data = Some(data);
        let merged = merge(&own, &other).unwrap();
        assert!(merged.changes.is_empty() && !merged.is_other_behind);
        let settings = merged.content.unwrap().settings;
        assert!(settings.public_custom_data.is_some());
        // The other way round, the other file lacks it.
        let merged = merge(&other, &own).unwrap();
        assert!(merged.content.is_none() && merged.is_other_behind);
    }
}
