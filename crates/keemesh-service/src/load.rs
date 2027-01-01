//! A central file becomes a database of this device (DB-05): the device gets a
//! working copy of its own, and the central file is its sync target.

use std::{
    borrow::Cow,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::kdbx::{Limits, LockedFile};
use keemesh_platform::{AppPaths, files::create_private_folder};

use crate::{
    error::{Error, Result},
    file_name,
    storage::{
        Watch, check_folder_of, create_new, follow_links, no_watch, read_settled, suggest_free,
    },
    sync::{CheckedPlace, Expected, PlaceJob, ServerSetup},
};

/// Looks at a central file that the user has chosen, before asking where the
/// working copy is to be.
#[derive(Debug)]
pub struct LookAtCentralJob {
    /// The central file.
    pub central: PathBuf,
    /// The folder that is suggested for the working copy.
    pub folder: PathBuf,
}

impl LookAtCentralJob {
    /// Runs the job. Returns a free name in the folder that resembles the one of
    /// the central file and is possible on every device.
    ///
    /// # Errors
    ///
    /// [`Error::Read`] and the errors of the core if this is no database or one
    /// that this program cannot open.
    pub fn run(self) -> Result<PathBuf> {
        read_database(&self.central)?;
        let name = file_name::suggestion(&self.central, "");
        Ok(suggest_free(&self.folder.join(name)))
    }
}

/// A central file that becomes a database of this device.
#[derive(Debug, Clone)]
pub enum Central {
    /// A file in the file system.
    File(PathBuf),
    /// One on a server, after a sign-in that has succeeded. It has the content
    /// already, so nothing more is asked.
    Server(Arc<ServerSetup>),
}

/// A free name in the folder for the working copy of a file at a server. It
/// resembles the one there and is possible on every device.
#[must_use]
pub fn suggested_copy(setup: &ServerSetup, folder: &Path) -> PathBuf {
    let name = file_name::suggestion(Path::new(&setup.file_name()), "");
    suggest_free(&folder.join(name))
}

/// Creates the working copy of a central file.
#[derive(Debug)]
pub struct LoadJob {
    /// The central file. Nothing is changed there.
    pub central: Central,
    /// The new file of this device. It must not exist yet.
    pub working_copy: PathBuf,
}

impl LoadJob {
    /// Runs the job. A file that exists is never replaced, also if it appears
    /// while the job runs. The result is the sync target for the new database,
    /// see [`Config::add_checked_target`](crate::config::Config::add_checked_target).
    ///
    /// The data folder of the program is created if the file is to lie right in
    /// it. Any other folder that is missing is a mistake in the path.
    ///
    /// Whether the content is whole takes the key to find out. The first
    /// unlocking does that.
    ///
    /// # Errors
    ///
    /// * [`Error::IsWorkingCopy`] if both are the same file, also over a link,
    /// * [`Error::Read`] and the errors of the core for the central file,
    /// * [`Error::Write`] for the new one. There is no new file then.
    pub fn run_in(self, paths: &AppPaths) -> Result<CheckedPlace> {
        self.run_with(paths, &no_watch)
    }

    pub(crate) fn run_with(self, paths: &AppPaths, watch: Watch<'_>) -> Result<CheckedPlace> {
        let of_new = |error| Error::write(&error);
        if self.working_copy.parent() == Some(&paths.data) {
            create_private_folder(&paths.data).map_err(of_new)?;
        }
        check_folder_of(&self.working_copy).map_err(of_new)?;
        let (checked, content) = match &self.central {
            Central::File(path) => {
                let checked = PlaceJob {
                    path: path.clone(),
                    expected: Expected::Database,
                    working_copy: self.working_copy.clone(),
                };
                let checked = checked.run()?;
                (checked, Cow::Owned(read_database(path)?))
            }
            Central::Server(setup) => {
                let missing = Error::Read(io::ErrorKind::NotFound);
                let (Some(checked), Some(content)) = (setup.finish(), setup.content()) else {
                    return Err(missing);
                };
                (checked, Cow::Borrowed(content))
            }
        };
        create_new(&self.working_copy, &content, watch).map_err(of_new)?;
        Ok(checked)
    }
}

/// The bytes of a file that begins like a database and that nobody has changed
/// while it was read.
fn read_database(path: &Path) -> Result<Vec<u8>> {
    let limits = Limits::DESKTOP;
    let read = follow_links(path)
        .and_then(|file| read_settled(&file, limits.file_size, &|| Ok(()), &|| {}));
    let read = read.map_err(|error| Error::read(&error))?;
    if !read.is_settled {
        return Err(Error::Changed);
    }
    LockedFile::read(&read.content, &limits)?;
    Ok(read.content)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use keemesh_platform::testing::TestFolder;

    use super::*;
    use crate::{
        storage::Step,
        sync::TargetPlace,
        testing::{self, titles_in},
    };

    struct Place {
        folder: TestFolder,
        paths: AppPaths,
        central: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let folder = TestFolder::new();
            let path = folder.path();
            let paths = AppPaths {
                config: path.join("config"),
                data: path.join("data"),
                documents: None,
            };
            let shared = path.join("shared");
            fs::create_dir(&shared).unwrap();
            let central = shared.join("Family.kdbx");
            testing::create(&central);
            let mut session = testing::open(&central);
            testing::add(&mut session, "Mail");
            session.save_job().unwrap().unwrap().run().unwrap();
            Self {
                paths,
                central,
                folder,
            }
        }

        fn local(&self) -> PathBuf {
            self.paths.data.join("Family.kdbx")
        }

        fn load_to(&self, working_copy: PathBuf) -> LoadJob {
            LoadJob {
                central: Central::File(self.central.clone()),
                working_copy,
            }
        }

        fn files_in(&self, folder: &Path) -> usize {
            fs::read_dir(self.folder.path().join(folder)).map_or(0, Iterator::count)
        }
    }

    #[test]
    fn the_working_copy_is_like_the_central_file() {
        let place = Place::new();
        let before = fs::read(&place.central).unwrap();
        let checked = place.load_to(place.local()).run_in(&place.paths).unwrap();
        assert_eq!(checked.place, TargetPlace::LocalPath(place.central.clone()));
        assert_eq!(checked.expected, Expected::Database);
        assert_eq!(fs::read(place.local()).unwrap(), before);
        assert_eq!(titles_in(&place.local()), ["Mail"]);
        // Nothing was done to the central file, and nothing lies beside it.
        assert_eq!(fs::read(&place.central).unwrap(), before);
        assert_eq!(place.files_in(Path::new("shared")), 1);
    }

    #[test]
    fn an_existing_file_is_never_replaced() {
        let place = Place::new();
        fs::create_dir(&place.paths.data).unwrap();
        fs::write(place.local(), b"mine").unwrap();
        let result = place.load_to(place.local()).run_in(&place.paths);
        assert_eq!(result.unwrap_err().code(), "write-exists");
        assert_eq!(fs::read(place.local()).unwrap(), b"mine");
        // Neither one that appears at the last moment.
        let late = place.paths.data.join("Late.kdbx");
        let appear = |step| {
            if step == Step::Rename {
                fs::write(&late, b"mine")?;
            }
            Ok(())
        };
        let result = place.load_to(late.clone()).run_with(&place.paths, &appear);
        assert_eq!(result.unwrap_err().code(), "write-exists");
        assert_eq!(fs::read(&late).unwrap(), b"mine");
    }

    #[test]
    fn a_place_that_cannot_be_used_gets_no_file() {
        let place = Place::new();
        let missing = place.folder.path().join("nowhere").join("Family.kdbx");
        let result = place.load_to(missing).run_in(&place.paths);
        assert_eq!(result.unwrap_err().code(), "write-not-found");
        let result = place.load_to(place.central.clone()).run_in(&place.paths);
        assert_eq!(result.unwrap_err(), Error::IsWorkingCopy);
        fs::write(&place.central, b"no database, but long enough to be read").unwrap();
        let result = place.load_to(place.local()).run_in(&place.paths);
        assert_eq!(result.unwrap_err().code(), "not-kdbx");
        assert!(!place.local().exists());
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_behind() {
        for wanted in 0.. {
            let place = Place::new();
            let step = Cell::new(0);
            let fail = |_| {
                step.set(step.get() + 1);
                if step.get() > wanted {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                Ok(())
            };
            let result = place.load_to(place.local()).run_with(&place.paths, &fail);
            if result.is_ok() {
                assert!(wanted > 4, "there are more steps than that");
                break;
            }
            assert_eq!(result.unwrap_err().code(), "write-full");
            assert_eq!(place.files_in(Path::new("data")), 0, "step {wanted}");
        }
    }

    #[test]
    fn the_name_that_is_suggested_is_free() {
        let place = Place::new();
        let look = || LookAtCentralJob {
            central: place.central.clone(),
            folder: place.paths.data.clone(),
        };
        assert_eq!(look().run().unwrap(), place.local());
        fs::create_dir(&place.paths.data).unwrap();
        fs::write(place.local(), b"").unwrap();
        let second = place.paths.data.join("Family 2.kdbx");
        assert_eq!(look().run().unwrap(), second);
        // A link that leads nowhere takes the name as well. Windows lets only an
        // administrator make one.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("nowhere", &second).unwrap();
            assert_eq!(
                look().run().unwrap(),
                place.paths.data.join("Family 3.kdbx")
            );
        }
        fs::write(&place.central, b"no database, but long enough to be read").unwrap();
        assert_eq!(look().run().unwrap_err().code(), "not-kdbx");
    }
}
