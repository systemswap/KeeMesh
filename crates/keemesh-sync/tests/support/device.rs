//! A device with a real database, for tests with one target.

use std::{sync::LazyLock, time::SystemTime};

use keemesh_core::{
    crypto::{AesKdf, KdfParams, NoControl},
    edit::{add_entry, new_database},
    file,
    kdbx::{Limits, LockedFile, Settings, TransformedKey},
    key::{CompositeKey, KeyComponent, PasswordKey},
    merge::merge,
    model::{Database, EntryVersion, Time, Uuid},
    secret::SecretText,
};
use keemesh_sync::{
    decide::Agreed,
    fingerprint::{Checksum, Known, SaveMark},
    local::{Adopted, Local, Opened, Revision, Saved, WorkingCopy, WorkingCopyFailed},
    procedure::{Job, sync},
    status::Status,
    target::{Control, Target},
};

/// The largest file that is loaded.
const LIMIT: u64 = 1 << 20;

const TITLE: &str = "Title";

/// The names of the entries are the contents of the databases here.
pub(crate) struct Device {
    database: Database,
    revision: u64,
    saved: u64,
    disk: Vec<u8>,
    known: Known,
    saves: Vec<(Checksum, Checksum)>,
}

/// All databases have the same key. Its derivation costs nothing.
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

fn time() -> Time {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    Time::from_unix(now.unwrap().as_secs().try_into().unwrap()).unwrap()
}

impl Device {
    pub(crate) fn new(database: Database) -> Self {
        let mut device = Self {
            database,
            revision: 0,
            saved: 0,
            disk: Vec::new(),
            known: Known::default(),
            saves: Vec::new(),
        };
        device.disk = device.file();
        device
    }

    /// Another device with the same database.
    pub(crate) fn other(&self) -> Self {
        Self::new(self.database.clone())
    }

    fn file(&self) -> Vec<u8> {
        file::save(&self.database, &KEY.0, &KEY.1, &Limits::DESKTOP).unwrap()
    }

    /// Adds an entry and saves the database.
    pub(crate) fn enter(&mut self, title: &str) {
        let mut version = EntryVersion::with_uuid(Uuid::new_random().unwrap());
        version.set_field(TITLE, title.to_owned().into(), false);
        let root = self.database.root.uuid;
        add_entry(&mut self.database, root, version, time()).unwrap();
        self.revision += 1;
        self.save().unwrap();
        self.note_saves();
    }

    fn note_saves(&mut self) {
        for (before, after) in self.saves.drain(..) {
            self.known.note_save(before, after);
        }
    }

    /// Syncs once and tells whether a new file was sent.
    pub(crate) fn sync(&mut self, target: &mut dyn Target, user: &dyn Control) -> (Status, bool) {
        let job = Job {
            target,
            known: self.known.clone(),
            agreed: Agreed {
                // The clock of a real server can be wrong.
                other_clock: true,
                ..Agreed::default()
            },
            overwrites_directly: false,
        };
        let outcome = sync(self, vec![job], LIMIT, user);
        let [report] = &outcome.targets[..] else {
            panic!("one report");
        };
        self.known = report.known.clone();
        self.note_saves();
        (report.status.clone(), report.has_written)
    }

    pub(crate) fn titles(&self) -> Vec<String> {
        titles_of(&self.database)
    }
}

fn titles_of(database: &Database) -> Vec<String> {
    let entries = database.entries();
    let titles = entries.map(|entry| {
        let fields = &entry.current.fields;
        let field = fields.iter().find(|field| field.name == TITLE.into());
        field.unwrap().value.expose().to_owned()
    });
    let mut titles: Vec<String> = titles.collect();
    titles.sort_unstable();
    titles
}

/// The titles in a file, in the order of the alphabet.
pub(crate) fn titles_in(file: &[u8]) -> Vec<String> {
    whole_titles_in(file).unwrap()
}

/// The same, or `None` if the file is not a whole database.
pub(crate) fn whole_titles_in(file: &[u8]) -> Option<Vec<String>> {
    Some(titles_of(&read(file).ok()?))
}

/// A database without entries.
pub(crate) fn empty() -> Database {
    new_database("Family", "Top", time()).unwrap()
}

fn read(file: &[u8]) -> keemesh_core::Result<Database> {
    let locked = LockedFile::read(file, &Limits::DESKTOP)?;
    Ok(file::open(&locked, &KEY.1, &Limits::DESKTOP)?.database)
}

impl Local for Device {
    type Version = Database;

    fn working_copy(&mut self) -> Result<WorkingCopy, WorkingCopyFailed> {
        Ok(WorkingCopy {
            checksum: Checksum::of(&self.disk),
            is_old_format: false,
            mark: SaveMark::of(&self.disk),
        })
    }

    fn open(&mut self, file: Vec<u8>, _: &dyn Control) -> keemesh_core::Result<Opened<Database>> {
        Ok(Opened {
            version: read(&file)?,
            is_old_format: false,
            latest_change: None,
        })
    }

    fn adopt(&mut self, version: Database) -> keemesh_core::Result<Adopted> {
        let merged = merge(&self.database, &version)?;
        if !merged.local.is_empty() {
            self.database = merged.database;
            self.revision += 1;
        }
        Ok(Adopted {
            changes: merged.local,
            log: merged.log,
            is_target_behind: !merged.remote.is_empty(),
            is_target_incomplete: !merged.is_remote_complete,
            revision: Revision(self.revision),
        })
    }

    fn save(&mut self) -> Result<Saved, WorkingCopyFailed> {
        if self.revision != self.saved {
            let before = Checksum::of(&self.disk);
            self.disk = self.file();
            self.saved = self.revision;
            self.saves.push((before, Checksum::of(&self.disk)));
        }
        Ok(Saved {
            file: self.disk.clone(),
            is_old_format: false,
            revision: Revision(self.saved),
        })
    }
}
