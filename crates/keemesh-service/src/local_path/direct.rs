//! The calls of the system for a file in a folder. Any of them can hang.

use std::{
    fmt,
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use keemesh_platform::files::{
    Medium, check_writable, forget_cached, is_same_file, medium_of, mount_point_of,
};
use keemesh_sync::{
    procedure::temporary_name,
    target::{
        Attributes, Condition, Control, Existing, Listed, Listing, Look, Moment, Place, Result,
        TargetError,
    },
};

use super::{
    Destination,
    error::{of_change, of_reading},
};
use crate::storage::{
    GRACE, Step, StepWatch, folder_of, follow_links, open_only_file, read_settled, shared,
};

/// How long the time of a server is reckoned on before it is asked again.
/// Somebody can set its clock.
const TIME_IS_VALID: Duration = Duration::from_secs(60);

const NANOSECONDS: u32 = 1_000_000_000;

/// A place with the name that a [`Place`] only borrows.
#[derive(Debug, Clone)]
pub(super) enum OwnPlace {
    Database,
    Beside(String),
}

impl From<Place<'_>> for OwnPlace {
    fn from(place: Place<'_>) -> Self {
        match place {
            Place::Database => Self::Database,
            Place::Beside(name) => Self::Beside(name.to_owned()),
        }
    }
}

/// What a [`Condition`] demands, as far as a folder can check it.
#[derive(Debug, Clone, Copy)]
pub(super) enum OwnCondition {
    IfMissing,
    OverwriteUnseen,
}

impl OwnCondition {
    pub(super) fn of(condition: Condition<'_>) -> Result<Self> {
        match condition {
            Condition::IfMissing => Ok(Self::IfMissing),
            Condition::OverwriteUnseen => Ok(Self::OverwriteUnseen),
            // A folder has no versions, and says so.
            Condition::IfVersion(_) => Err(TargetError::Refused),
        }
    }
}

/// What the calls have found out beside their results.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Facts {
    /// The name of the file, once the way to it is known.
    pub(super) name: Option<String>,
    /// Whether the user may not change the file or the folder.
    pub(super) is_read_only: bool,
    /// Whether the file is the working copy itself (NET-30).
    pub(super) is_working_copy: bool,
    /// Where the file system of the folder begins.
    pub(super) mount_point: Option<PathBuf>,
}

/// What is known of the clock of a server.
#[derive(Debug, Clone, Copy)]
enum ServerTime {
    NotAsked,
    /// It had this time at this moment of [`Control::uptime`].
    At(Moment, Duration),
    Unknown,
}

impl ServerTime {
    /// The time now, or `None` if the server has to be asked again. It is never
    /// reckoned too late.
    fn reckoned(self, uptime: Duration) -> Option<Moment> {
        let Self::At(time, asked) = self else {
            return None;
        };
        let passed = uptime.checked_sub(asked)?;
        if passed > TIME_IS_VALID {
            return None;
        }
        let nanoseconds = time.nanoseconds().checked_add(passed.subsec_nanos())?;
        let seconds = passed.as_secs() + u64::from(nanoseconds / NANOSECONDS);
        let seconds = time.seconds().checked_add(i64::try_from(seconds).ok()?)?;
        Moment::new(seconds, nanoseconds % NANOSECONDS)
    }
}

/// A file in a folder.
pub(super) struct Direct {
    /// The file itself, where a link leads.
    path: PathBuf,
    /// Why the way to the file is not known.
    lost: Option<TargetError>,
    destination: Destination,
    /// `None` until somebody has looked.
    medium: Option<Medium>,
    server_time: ServerTime,
    facts: Facts,
    watch: Arc<StepWatch>,
}

impl fmt::Debug for Direct {
    /// Without any path.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Direct").finish_non_exhaustive()
    }
}

impl Direct {
    /// Finds the way to the file. From now on it is always the same one: a link
    /// that somebody changes in the middle of a sync must not lead a half of it
    /// elsewhere.
    pub(super) fn new(destination: Destination, watch: Arc<StepWatch>) -> Self {
        let found = follow_links(&destination.path).map(|path| {
            let folder = fs::canonicalize(folder_of(&path));
            match (folder, path.file_name()) {
                (Ok(folder), Some(name)) => folder.join(name),
                // Whoever looks for the file finds out what is wrong.
                _ => path,
            }
        });
        let (path, lost) = match found {
            Ok(path) => (path, None),
            Err(error) => (PathBuf::new(), Some(of_reading(&error))),
        };
        let name = path.file_name();
        let facts = Facts {
            name: name.map(|name| name.to_string_lossy().into_owned()),
            ..Facts::default()
        };
        Self {
            path,
            lost,
            destination,
            medium: None,
            server_time: ServerTime::NotAsked,
            facts,
            watch,
        }
    }

    pub(super) fn facts(&self) -> Facts {
        self.facts.clone()
    }

    /// From now on, the folder seems to be on this medium.
    #[cfg(test)]
    pub(super) fn set_medium(&mut self, medium: Medium) {
        self.medium = Some(medium);
    }

    fn folder(&self) -> &Path {
        folder_of(&self.path)
    }

    fn path_of(&self, place: &OwnPlace) -> Result<PathBuf> {
        if let Some(error) = self.lost {
            return Err(error);
        }
        match place {
            OwnPlace::Database => Ok(self.path.clone()),
            OwnPlace::Beside(name) => {
                // Nothing leads out of the folder.
                let is_name = Path::new(name).file_name().is_some_and(|it| it == &**name);
                let path = is_name.then(|| self.folder().join(name));
                path.ok_or(TargetError::Refused)
            }
        }
    }

    pub(super) fn look(&mut self, place: &OwnPlace, control: &dyn Control) -> Result<Option<Look>> {
        let path = self.path_of(place)?;
        self.watch_reading(control)(Step::Look).map_err(|error| failed(&error, control))?;
        let is_database = matches!(place, OwnPlace::Database);
        // The clock comes first. Whatever happens in between makes the file look
        // younger than it is, and that is the safe side.
        self.enter_folder()?;
        let clock = self.time(control);
        let mut found = metadata_of(&path);
        if is_database && is_missing(&found) {
            // Another program can be about to replace it.
            thread::sleep(GRACE);
            found = metadata_of(&path);
        }
        if is_database {
            self.learn(&path, found.is_ok())?;
        }
        let metadata = match found {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.enter_folder()?;
                return Ok(None);
            }
            Err(error) => return Err(of_reading(&error)),
        };
        let attributes = attributes(&metadata, self.medium != Some(Medium::Unknown));
        Ok(Some(Look { attributes, clock }))
    }

    /// Checks that the folder is there, and the right one.
    ///
    /// If a drive is not connected, the folder where it otherwise appears is
    /// often still there, empty. To write there would put the database where
    /// nobody looks for it.
    fn enter_folder(&mut self) -> Result<()> {
        let no_folder = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound => TargetError::NoFolder,
            _ => of_reading(&error),
        };
        let folder = self.folder();
        if !fs::metadata(folder).map_err(no_folder)?.is_dir() {
            return Err(TargetError::NoFolder);
        }
        let mount_point = mount_point_of(folder).map_err(no_folder)?;
        let before = self.facts.mount_point.as_ref();
        let before = before.or(self.destination.mount_point.as_ref());
        let is_elsewhere = before
            .zip(mount_point.as_ref())
            .is_some_and(|(before, now)| before != now);
        // With the file it is the right folder, wherever it is now.
        if is_elsewhere && is_missing(&metadata_of(&self.path)) {
            return Err(TargetError::NoFolder);
        }
        self.facts.mount_point = mount_point;
        Ok(())
    }

    /// Finds out what the user may do with the database, and refuses it if it is
    /// the working copy.
    fn learn(&mut self, path: &Path, is_there: bool) -> Result<()> {
        // Every time: a second name can be given to the file at any time.
        let is_same = is_same_file(path, &self.destination.working_copy);
        self.facts.is_working_copy = is_same.map_err(|error| of_reading(&error))?;
        if self.facts.is_working_copy {
            return Err(TargetError::Refused);
        }
        let refuses = |path: &Path| {
            check_writable(path).is_err_and(|error| {
                matches!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
                )
            })
        };
        let needs_folder = !(is_there && self.destination.overwrites_directly);
        // Elsewhere the mark at a folder does not mean that.
        let refuses_folder = cfg!(unix) && needs_folder && refuses(self.folder());
        self.facts.is_read_only = refuses_folder || is_there && refuses(path);
        Ok(())
    }

    /// The time by the clock that sets the times in the folder, or `None` if
    /// nobody knows whose clock that is.
    ///
    /// * The file systems of this device use its own clock, so nothing has to be
    ///   tried out.
    /// * A server has a clock of its own. No call asks for it, but a new file
    ///   gets its time. The file is empty, has the name of our temporary files
    ///   and exists for a moment. If it stays behind, it is removed with them. In
    ///   the folder of somebody who watches it, this is no more than what every
    ///   write of ours does.
    /// * Behind everything else can stand a program that passes on whatever it
    ///   likes. Without a time nothing is proven, so the file is loaded every
    ///   time.
    fn time(&mut self, control: &dyn Control) -> Option<Moment> {
        let medium = match self.medium {
            Some(medium) => medium,
            None => medium_of(self.folder()).unwrap_or(Medium::Unknown),
        };
        self.medium = Some(medium);
        match medium {
            Medium::ThisDevice => Some(SystemTime::now().into()),
            Medium::Server => self.time_of_server(control),
            Medium::Unknown => None,
        }
    }

    fn time_of_server(&mut self, control: &dyn Control) -> Option<Moment> {
        if let Some(time) = self.server_time.reckoned(control.uptime()) {
            return Some(time);
        }
        // In a folder where nothing may be written, nobody asks again.
        if matches!(self.server_time, ServerTime::Unknown) {
            return None;
        }
        let name = self.facts.name.as_deref().unwrap_or_default();
        let name = temporary_name(name).ok();
        let time = name.and_then(|name| shared::time_of_new_file(&self.folder().join(name)).ok());
        let time = time.map(Moment::from);
        // The moment after the answer, or the time would be reckoned too late.
        self.server_time = time.map_or(ServerTime::Unknown, |time| {
            ServerTime::At(time, control.uptime())
        });
        time
    }

    pub(super) fn load(
        &self,
        place: &OwnPlace,
        limit: u64,
        control: &dyn Control,
    ) -> Result<Vec<u8>> {
        let path = self.path_of(place)?;
        let failed = |error: io::Error| match failed(&error, control) {
            TargetError::Missing if !self.has_folder() => TargetError::NoFolder,
            error => error,
        };
        let file = open_only_file(&path).map_err(failed)?;
        let size = file.metadata().map_err(failed)?.len();
        if size > limit {
            return Err(TargetError::TooLarge);
        }
        // What was written has to come from the medium, or reading it back would
        // prove nothing.
        forget_cached(&file);
        drop(file);
        let next = || check(control);
        let read = read_settled(&path, limit, &next, &|| {
            let _ = (self.watch)(Step::Loaded);
        });
        let read = read.map_err(failed)?;
        let length = u64::try_from(read.content.len()).unwrap_or(u64::MAX);
        if length > limit {
            Err(TargetError::TooLarge)
        } else if !read.is_settled {
            Err(TargetError::Changed)
        } else if length < read.metadata.len() {
            Err(TargetError::NotReachable)
        } else {
            Ok(read.content)
        }
    }

    fn has_folder(&self) -> bool {
        fs::metadata(self.folder()).is_ok_and(|folder| folder.is_dir())
    }

    pub(super) fn write(
        &self,
        place: &OwnPlace,
        content: &[u8],
        condition: OwnCondition,
        control: &dyn Control,
    ) -> Result<()> {
        let path = self.path_of(place)?;
        let watch = self.watch_change(control);
        let result = match (place, condition) {
            (_, OwnCondition::IfMissing) => shared::write_new(&path, content, &self.path, &watch),
            (OwnPlace::Database, OwnCondition::OverwriteUnseen) => {
                shared::overwrite(&path, content, &watch)
            }
            // Nothing beside the database is ever overwritten.
            (OwnPlace::Beside(_), OwnCondition::OverwriteUnseen) => {
                return Err(TargetError::Refused);
            }
        };
        result.map_err(|error| self.not_changed(error, control))
    }

    pub(super) fn rename(
        &self,
        from: &OwnPlace,
        to: &OwnPlace,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        let (from, to) = (self.path_of(from)?, self.path_of(to)?);
        let replaces = existing == Existing::Replace;
        let result = shared::rename(&from, &to, replaces, &self.watch_change(control));
        result.map_err(|error| self.not_changed(error, control))
    }

    pub(super) fn delete(&self, place: &OwnPlace, control: &dyn Control) -> Result<()> {
        if matches!(place, OwnPlace::Database) {
            // No sync has a reason for that.
            return Err(TargetError::Refused);
        }
        let result = shared::remove(&self.path_of(place)?, &self.watch_change(control));
        result.map_err(|error| self.not_changed(error, control))
    }

    fn not_changed(&self, error: shared::NotDone, control: &dyn Control) -> TargetError {
        match of_change(error) {
            TargetError::Unknown => TargetError::Unknown,
            _ if control.is_cancelled() => TargetError::Cancelled,
            TargetError::Missing if !self.has_folder() => TargetError::NoFolder,
            error => error,
        }
    }

    pub(super) fn list(&mut self, control: &dyn Control) -> Result<Listing> {
        self.path_of(&OwnPlace::Database)?;
        self.enter_folder()?;
        let clock = self.time(control);
        let found = shared::list(self.folder(), &|| check(control));
        let found = found.map_err(|error| failed(&error, control))?;
        // The procedure looks for names of our own, and those are text.
        let named = found.into_iter().filter_map(|(name, metadata)| {
            Some(Listed {
                name: name.into_string().ok()?,
                is_folder: metadata.is_dir(),
                size: Some(metadata.len()),
                modified: metadata.modified().ok().map(Moment::from),
            })
        });
        Ok(Listing {
            items: named.collect(),
            clock,
        })
    }

    fn watch_reading<'a>(
        &'a self,
        control: &'a dyn Control,
    ) -> impl Fn(Step) -> io::Result<()> + 'a {
        move |step| {
            check(control)?;
            (self.watch)(step)
        }
    }

    /// Ends a change at the next step after a cancellation, as long as nothing
    /// has happened that would have to be completed.
    fn watch_change<'a>(
        &'a self,
        control: &'a dyn Control,
    ) -> impl Fn(Step) -> io::Result<()> + 'a {
        move |step| {
            let result = check(control);
            // The file has its name already.
            if step != Step::FlushFolder {
                result?;
            }
            (self.watch)(step)
        }
    }
}

/// An error if the sync was cancelled. Also a sign of life.
fn check(control: &dyn Control) -> io::Result<()> {
    if control.is_cancelled() {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

fn failed(error: &io::Error, control: &dyn Control) -> TargetError {
    if control.is_cancelled() {
        TargetError::Cancelled
    } else {
        of_reading(error)
    }
}

fn is_missing<T>(found: &io::Result<T>) -> bool {
    matches!(found, Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// The metadata of a file that is open: a network file system asks the server
/// when a file is opened, but may answer from memory when only its properties are
/// asked for.
fn metadata_of(path: &Path) -> io::Result<Metadata> {
    open_only_file(path)?.metadata()
}

/// The attributes of a file.
///
/// The number of the device is not among them: it can be another one after the
/// next start of the computer. Some programs that stand behind a folder make up a
/// new number of the file for every look, so `has_numbers` has to say that they
/// can be relied on.
fn attributes(metadata: &Metadata, has_numbers: bool) -> Attributes {
    #[cfg(unix)]
    let (changed, id) = {
        use std::os::unix::fs::MetadataExt;
        let rest = u32::try_from(metadata.ctime_nsec()).ok();
        let changed = rest.and_then(|rest| Moment::new(metadata.ctime(), rest));
        let id = has_numbers.then(|| u128::from(metadata.ino()));
        (changed, id)
    };
    #[cfg(not(unix))]
    let (changed, id) = {
        let _ = has_numbers;
        (None, None)
    };
    Attributes {
        size: Some(metadata.len()),
        modified: metadata.modified().ok().map(Moment::from),
        changed,
        id,
        version: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_server_is_reckoned_for_a_minute() {
        let seconds = Duration::from_secs;
        let at = |seconds, rest| Moment::new(seconds, rest);
        let half = NANOSECONDS / 2;
        let known = ServerTime::At(at(1000, half).unwrap(), seconds(50));
        for (uptime, expected) in [
            (seconds(50), at(1000, half)),
            (seconds(51), at(1001, half)),
            (Duration::new(51, half - 1), at(1001, NANOSECONDS - 1)),
            (Duration::new(51, half), at(1002, 0)),
            (seconds(110), at(1060, half)),
            (Duration::new(110, 1), None),
            // No clock goes back.
            (seconds(49), None),
        ] {
            assert_eq!(known.reckoned(uptime), expected, "{uptime:?}");
        }
        assert_eq!(ServerTime::NotAsked.reckoned(seconds(0)), None);
        assert_eq!(ServerTime::Unknown.reckoned(seconds(0)), None);
        let last = ServerTime::At(at(i64::MAX, 0).unwrap(), seconds(0));
        assert_eq!(last.reckoned(seconds(1)), None);
    }
}
