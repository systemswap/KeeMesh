//! Only the file for which the user was asked goes away, and only as they
//! know it.

use std::{fs, thread, time::Duration};

use keemesh_platform::testing::{FolderTrash, TestFolder};

use super::*;
use crate::{
    Session, SessionState,
    testing::{add, create, open, titles_in},
};

/// A folder with a database, and another one for the trash.
struct Place {
    folder: TestFolder,
    path: PathBuf,
    trash: TestFolder,
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let path = folder.path().join("example.kdbx");
        create(&path);
        Self {
            folder,
            path,
            trash: TestFolder::new(),
        }
    }

    fn trash(&self) -> FolderTrash {
        FolderTrash::new(self.trash.path().to_owned())
    }

    fn assert_untouched(&self) {
        assert!(self.path.is_file());
        assert_eq!(self.trash.names(), [""; 0]);
    }
}

/// A trash that does something of its own.
struct Acting<F>(F);

impl<F: Fn(&Path) -> io::Result<()> + Send + Sync> Trash for Acting<F> {
    fn take(&self, path: &Path, _: &File) -> io::Result<()> {
        (self.0)(path)
    }
}

/// Looks at the file, which is no link.
fn asked(session: &Session) -> RemovableFile {
    match session.removal_job().unwrap().run().unwrap() {
        Removal::File(file) => file,
        Removal::BehindLink(file) => panic!("{file:?} is a link"),
    }
}

fn without_trash(session: &mut Session) -> WithoutTrash {
    let file = asked(session);
    let job = session.trash_job(file).unwrap();
    match job.run(&FolderTrash::default()).unwrap() {
        Removed::WithoutTrash(file) => file,
        Removed::InTrash => panic!("there is no trash"),
    }
}

#[test]
fn a_file_goes_to_the_trash_and_can_come_back() {
    for is_open in [true, false] {
        let place = Place::new();
        let mut session = open(&place.path);
        add(&mut session, "Mail");
        let saved = session.save_job().unwrap().unwrap().run().unwrap();
        session.saved(saved);
        if !is_open {
            session = Session::new(place.path.clone());
        }
        let file = asked(&session);
        assert_eq!(file.path(), place.path);
        let modified = fs::metadata(&place.path).unwrap().modified().unwrap();
        assert_eq!(file.modified(), Some(modified));
        // The question alone does nothing.
        place.assert_untouched();
        let job = session.trash_job(file).unwrap();
        assert_eq!(session.state(), SessionState::Locked);
        assert!(matches!(job.run(&place.trash()).unwrap(), Removed::InTrash));
        assert_eq!(place.folder.names(), [""; 0]);
        assert_eq!(
            titles_in(&place.trash.path().join("example.kdbx")),
            ["Mail"]
        );
        // The next question finds nothing.
        let error = session.removal_job().unwrap().run().unwrap_err();
        assert_eq!(error, Error::Read(io::ErrorKind::NotFound));
    }
}

#[test]
fn only_a_second_answer_deletes_for_ever() {
    let place = Place::new();
    let other = place.folder.path().join("other.kdbx");
    create(&other);
    let mut session = open(&place.path);
    let file = without_trash(&mut session);
    assert_eq!(file.path(), place.path);
    place.assert_untouched();
    session.delete_job(file).unwrap().run().unwrap();
    assert_eq!(place.folder.names(), ["other.kdbx"]);
}

/// A trash can also say that it has the file although it does not.
#[test]
fn a_file_that_is_still_there_is_not_in_the_trash() {
    let place = Place::new();
    let mut session = Session::new(place.path.clone());
    let job = session.trash_job(asked(&session)).unwrap();
    let removed = job.run(&Acting(|_: &Path| Ok(()))).unwrap();
    assert!(matches!(removed, Removed::WithoutTrash(_)));
    place.assert_untouched();
}

/// Another program can create a new file at once. That is none of ours.
#[test]
fn a_new_file_with_the_same_name_stays() {
    let place = Place::new();
    let mut session = Session::new(place.path.clone());
    let job = session.trash_job(asked(&session)).unwrap();
    let trash = place.trash();
    let replaced = Acting(|path: &Path| {
        let file = File::open(path)?;
        trash.take(path, &file)?;
        fs::write(path, "new")
    });
    assert!(matches!(job.run(&replaced).unwrap(), Removed::InTrash));
    assert_eq!(fs::read(&place.path).unwrap(), b"new");
    assert_eq!(place.trash.names(), ["example.kdbx"]);
}

#[test]
fn unsaved_changes_keep_the_file() {
    let place = Place::new();
    let mut session = open(&place.path);
    let file = asked(&session);
    // While the user is asked.
    add(&mut session, "Mail");
    assert_eq!(session.trash_job(file).unwrap_err(), Error::NotSaved);
    assert_eq!(session.state(), SessionState::Open);
    assert_eq!(session.removal_job().unwrap_err(), Error::NotSaved);
    session.hide();
    assert_eq!(session.removal_job().unwrap_err(), Error::NotSaved);
    place.assert_untouched();

    let mut session = open(&place.path);
    let file = without_trash(&mut session);
    let mut session = open(&place.path);
    add(&mut session, "Mail");
    assert_eq!(session.delete_job(file).unwrap_err(), Error::NotSaved);
    place.assert_untouched();
}

/// The changes of another device would be lost with the file, and nobody has
/// seen them.
#[test]
fn a_file_that_another_program_has_changed_stays() {
    let change = |path: &Path| {
        thread::sleep(Duration::from_millis(20));
        fs::write(path, "changed").unwrap();
    };
    // Before the question, if the database is open.
    let place = Place::new();
    let session = open(&place.path);
    change(&place.path);
    let result = session.removal_job().unwrap().run();
    assert_eq!(result.unwrap_err(), Error::Changed);
    // Between the question and the answer.
    for is_open in [true, false] {
        for is_second in [true, false] {
            let place = Place::new();
            let mut session = if is_open {
                open(&place.path)
            } else {
                Session::new(place.path.clone())
            };
            let error = if is_second {
                let file = without_trash(&mut session);
                change(&place.path);
                session.delete_job(file).unwrap().run().unwrap_err()
            } else {
                let file = asked(&session);
                change(&place.path);
                let job = session.trash_job(file).unwrap();
                job.run(&place.trash()).unwrap_err()
            };
            assert_eq!(error, Error::Changed);
            assert_eq!(fs::read(&place.path).unwrap(), b"changed");
            place.assert_untouched();
        }
    }
}

/// The user was asked for the file as it was before.
#[test]
fn a_save_after_the_question_asks_anew() {
    let place = Place::new();
    let mut session = open(&place.path);
    let file = asked(&session);
    add(&mut session, "Mail");
    let saved = session.save_job().unwrap().unwrap().run().unwrap();
    session.saved(saved);
    let job = session.trash_job(file).unwrap();
    assert_eq!(job.run(&place.trash()).unwrap_err(), Error::Changed);
    assert_eq!(titles_in(&place.path), ["Mail"]);
}

#[test]
fn a_question_counts_only_for_its_database() {
    let place = Place::new();
    let other = place.folder.path().join("other.kdbx");
    create(&other);
    let first = open(&place.path);
    let mut second = open(&other);
    let error = second.trash_job(asked(&first)).unwrap_err();
    assert_eq!(error, Error::Changed);
    let mut first = first;
    let file = without_trash(&mut first);
    assert_eq!(second.delete_job(file).unwrap_err(), Error::Changed);
    assert_eq!(second.state(), SessionState::Open);
    assert_eq!(place.folder.names(), ["example.kdbx", "other.kdbx"]);
}

#[test]
fn a_folder_is_never_deleted() {
    let place = Place::new();
    let inside = place.path.join("inside.kdbx");
    let make_folder = || {
        fs::remove_file(&place.path).unwrap();
        fs::create_dir(&place.path).unwrap();
        fs::write(&inside, "content").unwrap();
    };
    let mut session = Session::new(place.path.clone());
    let file = asked(&session);
    make_folder();
    let error = session.removal_job().unwrap().run().unwrap_err();
    assert_eq!(error, Error::Read(io::ErrorKind::IsADirectory));
    // It has appeared after the question.
    let job = session.trash_job(file).unwrap();
    assert_eq!(job.run(&place.trash()).unwrap_err(), Error::Changed);
    assert!(inside.is_file());
    assert_eq!(place.trash.names(), [""; 0]);
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    use super::*;

    #[test]
    fn a_file_behind_a_link_needs_an_answer_of_its_own() {
        for is_open in [true, false] {
            let place = Place::new();
            let links = TestFolder::new();
            let link = links.path().join("link.kdbx");
            symlink(&place.path, &link).unwrap();
            let mut session = Session::new(link.clone());
            if is_open {
                session = open(&link);
            }
            let removal = session.removal_job().unwrap().run().unwrap();
            let Removal::BehindLink(file) = removal else {
                panic!("a link");
            };
            let real = fs::canonicalize(&place.path).unwrap();
            assert_eq!((file.link(), file.path()), (&*link, &*real));
            place.assert_untouched();
            let job = session.trash_job(file.follow()).unwrap();
            assert!(matches!(job.run(&place.trash()).unwrap(), Removed::InTrash));
            assert_eq!(place.folder.names(), [""; 0]);
            assert_eq!(links.names(), ["link.kdbx"]);
            // It is still a link: the file can come back.
            fs::rename(place.trash.path().join("example.kdbx"), &real).unwrap();
            assert!(link.is_file());
        }
    }

    /// The user was asked for one file, and the same name leads to another
    /// one now, even if it has the same content.
    #[test]
    fn a_link_that_leads_elsewhere_deletes_nothing() {
        let place = Place::new();
        let other = place.folder.path().join("other.kdbx");
        fs::copy(&place.path, &other).unwrap();
        let link = place.folder.path().join("link.kdbx");
        symlink(&place.path, &link).unwrap();
        let mut session = Session::new(link.clone());
        let removal = session.removal_job().unwrap().run().unwrap();
        let Removal::BehindLink(file) = removal else {
            panic!("a link");
        };
        fs::remove_file(&link).unwrap();
        symlink(&other, &link).unwrap();
        let job = session.trash_job(file.follow()).unwrap();
        assert_eq!(job.run(&place.trash()).unwrap_err(), Error::Changed);
        assert!(other.is_file());
        place.assert_untouched();

        // The file has become a link after the question.
        let mut session = Session::new(place.path.clone());
        let file = asked(&session);
        fs::remove_file(&place.path).unwrap();
        symlink(&other, &place.path).unwrap();
        let job = session.trash_job(file).unwrap();
        assert_eq!(job.run(&place.trash()).unwrap_err(), Error::Changed);
        assert!(other.is_file());
    }

    /// Whoever has protected a file does not expect that it can be deleted.
    #[test]
    fn a_protected_file_is_not_deleted() {
        let place = Place::new();
        if fs::metadata(&place.path).unwrap().uid() == 0 {
            return;
        }
        let protect = |mode| {
            let rights = fs::Permissions::from_mode(mode);
            fs::set_permissions(&place.path, rights).unwrap();
        };
        let refused = Error::Delete(io::ErrorKind::PermissionDenied);
        let mut session = Session::new(place.path.clone());
        let file = asked(&session);
        let second = without_trash(&mut session);
        protect(0o400);
        let error = session.removal_job().unwrap().run().unwrap_err();
        assert_eq!(error, refused);
        let job = session.trash_job(file).unwrap();
        assert_eq!(job.run(&place.trash()).unwrap_err(), refused);
        let job = session.delete_job(second).unwrap();
        assert_eq!(job.run().unwrap_err(), refused);
        place.assert_untouched();
    }

    /// The folder decides whether a file can be deleted.
    #[test]
    fn a_file_that_cannot_be_deleted_is_reported() {
        let place = Place::new();
        if fs::metadata(&place.path).unwrap().uid() == 0 {
            return;
        }
        let protect = |mode| {
            let rights = fs::Permissions::from_mode(mode);
            fs::set_permissions(place.folder.path(), rights).unwrap();
        };
        let mut session = Session::new(place.path.clone());
        let file = without_trash(&mut session);
        protect(0o500);
        let result = session.delete_job(file).unwrap().run();
        protect(0o700);
        let expected = Error::Delete(io::ErrorKind::PermissionDenied);
        assert_eq!(result.unwrap_err(), expected);
        place.assert_untouched();
    }
}
