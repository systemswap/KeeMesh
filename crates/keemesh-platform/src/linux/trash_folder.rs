//! The trash by the "Trash Specification" of freedesktop.org, version 1.0.
//!
//! The file managers of all desktops show what lies there, and can bring it
//! back: beside each file there is a note from where it came.

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write as _},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::files::{device_of, mount_point_of, rename_new, sync_folder};

/// The bit that lets everybody delete only their own files in a folder.
const STICKY: u32 = 0o1000;

/// How many files with the same name are possible.
const MOST: u32 = 1000;

/// The folders to which a file can go.
#[derive(Debug)]
pub(crate) struct TrashFolders {
    /// The trash of the user in their home folder.
    pub(crate) home: PathBuf,
    /// How many seconds the local time is ahead of UTC at a point in time.
    pub(crate) offset_at: fn(i64) -> i32,
    /// Where the drive of a folder begins, see [`mount_point_of`]. A test must
    /// not leave a trash on the drive of its folder.
    pub(crate) top_of: fn(&Path) -> io::Result<Option<PathBuf>>,
}

/// A folder for a file, and how the note names the file.
#[derive(Debug, PartialEq, Eq)]
struct Place {
    trash: PathBuf,
    noted: PathBuf,
}

impl TrashFolders {
    pub(crate) fn new(home: PathBuf, offset_at: fn(i64) -> i32) -> Self {
        Self {
            home,
            offset_at,
            top_of: mount_point_of,
        }
    }

    /// Moves a file to the trash: into the one in the home folder if the file is
    /// on the same drive, and otherwise into the one of its drive. It is never
    /// copied, so it is in one of both places at every moment.
    ///
    /// # Errors
    ///
    /// The errors of the system. The file is where it was.
    pub(crate) fn take(&self, path: &Path) -> io::Result<()> {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let path = folder.canonicalize()?.join(name);
        let mut result = Err(io::ErrorKind::Unsupported.into());
        if let Some(home) = self.at_home(&path) {
            result = self.move_to(&path, &home);
        }
        if result.is_err()
            && let Some(top) = (self.top_of)(folder)?
            && let Some(place) = on_drive(&path, &top, rustix::process::getuid().as_raw())
        {
            result = self.move_to(&path, &place);
        }
        result
    }

    /// The trash of the user, if the file is on the same drive.
    fn at_home(&self, path: &Path) -> Option<Place> {
        let mut private = DirBuilder::new();
        private
            .recursive(true)
            .mode(0o700)
            .create(&self.home)
            .ok()?;
        let device = |folder: &Path| device_of(&fs::metadata(folder).ok()?);
        (device(&self.home)? == device(path.parent()?)?).then(|| Place {
            trash: self.home.clone(),
            noted: path.to_owned(),
        })
    }

    fn move_to(&self, path: &Path, place: &Place) -> io::Result<()> {
        let [files, info] = ["files", "info"].map(|name| place.trash.join(name));
        for folder in [&files, &info] {
            create_private(folder)?;
        }
        let note = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encoded(&place.noted),
            self.now()
        );
        for number in 1..=MOST {
            let name = name_of(path, number);
            let mut file_of_note = name.clone();
            file_of_note.push(".trashinfo");
            let file_of_note = info.join(file_of_note);
            // The note takes the name for the file as well.
            match write_new(&file_of_note, &note) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                result => result?,
            }
            let Err(error) = rename_new(path, &files.join(name)) else {
                // The file is there whatever happens now.
                let _ = sync_folder(&files);
                return Ok(());
            };
            let _ = fs::remove_file(&file_of_note);
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The local time as the note has it.
    fn now(&self) -> String {
        let since_1970 = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let seconds = since_1970.map_or(0, |time| time.as_secs());
        let seconds = i64::try_from(seconds).unwrap_or_default();
        text_of(seconds + i64::from((self.offset_at)(seconds)))
    }
}

/// The trash of a drive: one that the administrator has made for everybody, or
/// one of this user alone.
fn on_drive(path: &Path, top: &Path, user: u32) -> Option<Place> {
    // The drive can be mounted elsewhere the next time.
    let noted = path.strip_prefix(top).ok()?.to_owned();
    let is_mine = |folder: &Path| {
        let found = fs::symlink_metadata(folder);
        found.is_ok_and(|found| found.is_dir() && found.uid() == user)
    };
    let common = top.join(".Trash");
    let is_safe = |found: fs::Metadata| found.is_dir() && found.permissions().mode() & STICKY != 0;
    let mut places = Vec::new();
    // A link, or a folder where everybody can delete everything, is not used.
    if fs::symlink_metadata(&common).is_ok_and(is_safe) {
        places.push(common.join(user.to_string()));
    }
    places.push(top.join(format!(".Trash-{user}")));
    let trash = places
        .into_iter()
        .find(|place| create_private(place).is_ok() && is_mine(place))?;
    Some(Place { trash, noted })
}

/// Creates a folder that only the user can open, unless there is one.
fn create_private(folder: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

/// The name of the file in the trash, for example `Family.2.kdbx` for the
/// second one.
fn name_of(path: &Path, number: u32) -> OsString {
    if number == 1 {
        return path.file_name().unwrap_or_default().to_owned();
    }
    let mut name = path.file_stem().unwrap_or_default().to_owned();
    name.push(format!(".{number}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    name
}

/// A path as in an address: every other byte than those of simple names is
/// written as a number.
fn encoded(path: &Path) -> String {
    let mut text = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            text.push(char::from(*byte));
        } else {
            // Writing into a text does not fail.
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

/// Seconds since 1970 as `YYYY-MM-DDThh:mm:ss`.
fn text_of(seconds: i64) -> String {
    let (mut days, seconds) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let is_leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let mut year = 1970;
    loop {
        let length = if is_leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let day = days + 1;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

/// Everything here lies in folders of the tests. The trash of the user is never
/// touched.
#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::testing::TestFolder;

    fn folders(folder: &TestFolder) -> TrashFolders {
        TrashFolders {
            home: folder.path().join("share").join("Trash"),
            offset_at: |_| 3600,
            top_of: |_| Ok(None),
        }
    }

    fn put(folder: &TestFolder, name: &str, content: &str) -> PathBuf {
        let path = folder.path().join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn a_file_goes_to_the_trash_with_a_note() {
        let folder = TestFolder::new();
        let path = put(&folder, "Our family ä%.kdbx", "content");
        let folders = folders(&folder);
        folders.take(&path).unwrap();
        assert!(!path.exists());
        let trash = &folders.home;
        let taken = trash.join("files").join("Our family ä%.kdbx");
        assert_eq!(fs::read(taken).unwrap(), b"content");
        let note = trash.join("info").join("Our family ä%.kdbx.trashinfo");
        let text = fs::read_to_string(&note).unwrap();
        let lines: Vec<_> = text.lines().collect();
        let folder = encoded(&folder.path().canonicalize().unwrap());
        assert_eq!(lines[0], "[Trash Info]");
        assert_eq!(
            lines[1],
            format!("Path={folder}/Our%20family%20%C3%A4%25.kdbx")
        );
        let date = lines[2].strip_prefix("DeletionDate=").unwrap();
        assert_eq!((date.len(), lines.len()), (19, 3));
        // Nobody else can look into it.
        assert_eq!(mode(trash), 0o700);
        assert_eq!(mode(&trash.join("files")), 0o700);
        assert_eq!(mode(&note), 0o600);
    }

    #[test]
    fn nothing_in_the_trash_is_replaced() {
        let folder = TestFolder::new();
        let folders = folders(&folder);
        for content in ["one", "two"] {
            folders.take(&put(&folder, "a.kdbx", content)).unwrap();
        }
        // A file whose note is gone, and a note whose file is gone.
        let files = folders.home.join("files");
        fs::write(files.join("a.3.kdbx"), "three").unwrap();
        fs::write(folders.home.join("info/a.4.kdbx.trashinfo"), "").unwrap();
        folders.take(&put(&folder, "a.kdbx", "five")).unwrap();
        let read = |name| fs::read_to_string(files.join(name)).unwrap();
        let names = ["a.kdbx", "a.2.kdbx", "a.3.kdbx", "a.5.kdbx"];
        assert_eq!(names.map(read), ["one", "two", "three", "five"]);
        let info = fs::read_dir(folders.home.join("info")).unwrap();
        assert_eq!(info.count(), 4);
    }

    #[test]
    fn a_file_that_cannot_be_moved_stays_without_a_note() {
        let folder = TestFolder::new();
        let folders = folders(&folder);
        // There is no such file.
        assert!(folders.take(&folder.path().join("a.kdbx")).is_err());
        assert_eq!(fs::read_dir(folders.home.join("info")).unwrap().count(), 0);
        // Something else is in the place of the trash.
        let other = TrashFolders {
            home: put(&folder, "no folder", ""),
            ..folders
        };
        let path = put(&folder, "a.kdbx", "content");
        assert!(other.take(&path).is_err());
        assert!(path.exists());
    }

    #[test]
    fn a_drive_has_a_trash_of_its_own() {
        let drive = TestFolder::new();
        let user = rustix::process::getuid().as_raw();
        fs::create_dir(drive.path().join("deep")).unwrap();
        let path = put(&drive, "deep/a.kdbx", "content");
        let place = || on_drive(&path, drive.path(), user).unwrap();
        let own = drive.path().join(format!(".Trash-{user}"));
        // The note names the file as seen from the drive.
        let noted = PathBuf::from("deep/a.kdbx");
        let expected = Place { trash: own, noted };
        assert_eq!(place(), expected);
        assert_eq!(mode(&expected.trash), 0o700);

        // One for everybody is used only if it is safe.
        let common = drive.path().join(".Trash");
        fs::create_dir(&common).unwrap();
        assert_eq!(place(), expected);
        fs::set_permissions(&common, fs::Permissions::from_mode(0o1777)).unwrap();
        assert_eq!(place().trash, common.join(user.to_string()));
        fs::rename(&common, drive.path().join("elsewhere")).unwrap();
        symlink("elsewhere", &common).unwrap();
        assert_eq!(place(), expected);

        // The drive is used where the home folder is not possible.
        let folders = TrashFolders {
            home: put(&drive, "no folder", ""),
            offset_at: |_| 0,
            top_of: |folder| Ok(folder.parent().map(Path::to_owned)),
        };
        folders.take(&path).unwrap();
        assert!(expected.trash.join("files/a.kdbx").is_file());
        assert!(!path.exists());
    }

    #[test]
    fn the_folder_of_somebody_else_is_not_used() {
        let drive = TestFolder::new();
        let path = put(&drive, "a.kdbx", "content");
        let user = rustix::process::getuid().as_raw();
        // It belongs to this user, but not to the one who asks.
        assert_eq!(on_drive(&path, drive.path(), user + 1), None);
        // A link in its place.
        fs::create_dir(drive.path().join("elsewhere")).unwrap();
        symlink("elsewhere", drive.path().join(format!(".Trash-{user}"))).unwrap();
        assert_eq!(on_drive(&path, drive.path(), user), None);
    }

    #[test]
    fn times_have_the_form_of_the_specification() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00"),
            (951_782_399, "2000-02-28T23:59:59"),
            (951_782_400, "2000-02-29T00:00:00"),
            (1_709_251_200, "2024-03-01T00:00:00"),
            (1_735_689_599, "2024-12-31T23:59:59"),
            (4_107_542_400, "2100-03-01T00:00:00"),
        ] {
            assert_eq!(text_of(seconds), text);
        }
    }
}
