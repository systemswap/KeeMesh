//! Names, links and folders of every kind.

use keemesh_sync::target::{Folder, TargetError};

use super::*;

/// The errors of all calls that need the database or its folder.
fn errors(target: &mut LocalPath, control: &JobControl) -> [Option<TargetError>; 4] {
    let new = Place::Beside("new");
    [
        target.look(Place::Database, control).err(),
        target.load(Place::Database, LIMIT, control).err(),
        target.write(new, NEW, Condition::IfMissing, control).err(),
        target.list(Folder::OfDatabase, control).err(),
    ]
}

/// A folder that is gone must not look like a file that somebody has deleted.
#[test]
fn a_missing_folder_is_no_missing_file() {
    let example = Example::new();
    let control = &example.control;
    let no_folder = [Some(TargetError::NoFolder); 4];
    let mut gone = example.target();
    assert_eq!(errors(&mut gone, control), [None; 4]);
    fs::remove_dir_all(example.path("")).unwrap();
    assert_eq!(errors(&mut gone, control), no_folder);
    let rename = |target: &mut LocalPath| {
        let (from, to) = (Place::Beside("new"), Place::Database);
        target.rename(from, to, Existing::Replace, control)
    };
    assert_eq!(rename(&mut gone), Err(TargetError::NoFolder));
    let delete = gone.delete(Place::Beside("new"), control);
    assert_eq!(delete, Err(TargetError::NoFolder));
    // The same if it was never there.
    assert_eq!(errors(&mut example.target(), control), no_folder);
    // A file has its name.
    fs::write(example.path("").parent().unwrap().join("target"), "").unwrap();
    assert_eq!(errors(&mut example.target(), control), no_folder);
}

#[test]
fn a_missing_file_in_its_folder_is_missing() {
    let example = Example::empty();
    let mut target = example.target();
    let missing = Some(TargetError::Missing);
    let expected = [None, missing, None, None];
    assert_eq!(errors(&mut target, &example.control), expected);
}

#[test]
fn a_folder_in_the_place_of_the_file_is_refused() {
    let example = Example::empty();
    fs::create_dir(example.path(NAME)).unwrap();
    let mut target = example.target();
    let refused = Some(TargetError::Refused);
    let expected = [refused, refused, None, None];
    assert_eq!(errors(&mut target, &example.control), expected);
    let control = &example.control;
    for existing in [Existing::Keep, Existing::Replace] {
        let (from, to) = (Place::Beside("new"), Place::Database);
        assert!(target.rename(from, to, existing, control).is_err());
    }
    assert_eq!(example.names(), [NAME, "new"]);
}

/// An empty file is what an interrupted upload leaves. It is there, and it is no
/// database.
#[test]
fn an_empty_file_is_a_file() {
    let example = Example::new();
    fs::write(example.path(NAME), "").unwrap();
    let mut target = example.target();
    let look = target.look(Place::Database, &example.control).unwrap();
    assert_eq!(look.unwrap().attributes.size, Some(0));
    let load = target.load(Place::Database, LIMIT, &example.control);
    assert_eq!(load, Ok(Vec::new()));
}

#[test]
fn every_name_works() {
    let long = format!("{}.kdbx", "\u{E4}".repeat(125));
    assert_eq!(long.len(), 255);
    for name in [
        &*long,
        // One character and two that look the same.
        "F\u{E4}milie.kdbx",
        "Fa\u{308}milie.kdbx",
        " with blanks .kdbx",
        "no extension",
        ".hidden",
        "-r",
    ] {
        let example = Example::empty();
        let mut target = example.target_at(&example.path(name));
        assert_eq!(target.name(), name);
        for (content, existing) in [(OLD, Existing::Keep), (NEW, Existing::Replace)] {
            example.send(&mut target, content, existing).unwrap();
            assert_eq!(fs::read(example.path(name)).unwrap(), content);
            assert_eq!(example.names(), [name]);
        }
    }
}

/// Some programs save by deleting the old file and renaming the new one.
#[test]
fn a_file_that_is_being_replaced_is_not_missing() {
    let example = Example::new();
    let (path, away) = (example.path(NAME), example.path("away"));
    fs::rename(&path, &away).unwrap();
    let bring_back = {
        let path = path.clone();
        move |step| {
            let (path, away) = (path.clone(), away.clone());
            // After the first look.
            let rename = move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                fs::rename(away, path)
            };
            if step == Step::Look {
                std::thread::spawn(rename);
            }
            Ok(())
        }
    };
    let mut target = example.target_with(example.destination(&path), bring_back);
    let look = target.look(Place::Database, &example.control);
    assert!(look.unwrap().is_some());
}

/// A name that no file can have.
#[test]
fn a_name_that_is_too_long_is_refused() {
    let example = Example::empty();
    let mut target = example.target_at(&example.path(&"a".repeat(300)));
    let result = target.look(Place::Database, &example.control);
    assert_eq!(result.err(), Some(TargetError::Refused));
}

/// The working copy is never its own target (NET-30).
#[test]
fn the_working_copy_is_refused() {
    let example = Example::empty();
    let control = &example.control;
    let working_copy = example.working_copy();
    let detour = example.path("../working copy.kdbx");
    for path in [&working_copy, &detour] {
        let mut target = example.target_at(path);
        let look = target.look(Place::Database, control);
        assert_eq!(look.err(), Some(TargetError::Refused));
        assert!(target.is_working_copy());
        assert_eq!(fs::read(&working_copy).unwrap(), b"local");
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        ffi::OsStr,
        os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        },
        process::Command,
    };

    use super::*;

    /// The name is no text. The files beside it have a similar name, which is.
    #[test]
    fn a_name_that_is_no_text_works() {
        let example = Example::empty();
        let name = OsStr::from_bytes(b"F\xE4milie.kdbx");
        let path = example.path("").join(name);
        let mut target = example.target_at(&path);
        assert_eq!(target.name(), "F\u{FFFD}milie.kdbx");
        for (content, existing) in [(OLD, Existing::Keep), (NEW, Existing::Replace)] {
            example.send(&mut target, content, existing).unwrap();
            assert_eq!(fs::read(&path).unwrap(), content);
            assert_eq!(example.names().len(), 1);
        }
        // It is in no list, but the others are.
        fs::write(example.path("other"), "").unwrap();
        let listing = target.list(Folder::OfDatabase, &example.control).unwrap();
        assert_eq!(listing.items.len(), 1);
    }

    #[test]
    fn a_link_stays_and_its_file_is_replaced() {
        let example = Example::new();
        let link = example.folder.path().join("link");
        symlink("target/Example.kdbx", &link).unwrap();
        let mut target = example.target_at(&link);
        assert_eq!(target.name(), NAME);
        example.send(&mut target, NEW, Existing::Replace).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(example.path(NAME)).unwrap(), NEW);
        assert_eq!(example.names(), [NAME]);
        // The next one creates the file where the link leads.
        fs::remove_file(example.path(NAME)).unwrap();
        let mut target = example.target_at(&link);
        let look = target.look(Place::Database, &example.control);
        assert!(look.unwrap().is_none());
        example.send(&mut target, OLD, Existing::Keep).unwrap();
        assert_eq!(fs::read(&link).unwrap(), OLD);
        assert_eq!(example.names(), [NAME]);
    }

    /// Half of a sync must not go elsewhere.
    #[test]
    fn a_link_that_changes_leads_to_the_old_file_until_the_end() {
        let example = Example::new();
        let link = example.folder.path().join("link");
        let folder = example.folder.path().join("folder");
        symlink("target/Example.kdbx", &link).unwrap();
        symlink("target", &folder).unwrap();
        let targets = [&link, &folder.join(NAME)].map(|path| example.target_at(path));
        let other = example.folder.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join(NAME), "other").unwrap();
        for (link, leads_to) in [(&link, "other/Example.kdbx"), (&folder, "other")] {
            fs::remove_file(link).unwrap();
            symlink(leads_to, link).unwrap();
        }
        for (mut target, content) in targets.into_iter().zip([NEW, OLD]) {
            example
                .send(&mut target, content, Existing::Replace)
                .unwrap();
            assert_eq!(fs::read(example.path(NAME)).unwrap(), content);
        }
        assert_eq!(fs::read(other.join(NAME)).unwrap(), b"other");
    }

    #[test]
    fn links_in_a_circle_are_refused() {
        let example = Example::empty();
        symlink(NAME, example.path(NAME)).unwrap();
        let mut target = example.target();
        let refused = [Some(TargetError::Refused); 4];
        assert_eq!(errors(&mut target, &example.control), refused);
    }

    /// To open it would take for ever.
    #[test]
    fn a_pipe_is_refused() {
        let example = Example::empty();
        let path = example.path(NAME);
        assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
        let mut target = example.target();
        let refused = Some(TargetError::Refused);
        let expected = [refused, refused, None, None];
        assert_eq!(errors(&mut target, &example.control), expected);
    }

    /// Every way that leads to the working copy, also one that appears later.
    #[test]
    fn a_link_to_the_working_copy_is_refused() {
        let example = Example::empty();
        let control = &example.control;
        let working_copy = example.working_copy();
        let path = example.path(NAME);
        let folder = example.path("folder");
        symlink(example.folder.path(), &folder).unwrap();
        symlink(&working_copy, example.path("link")).unwrap();
        fs::hard_link(&working_copy, example.path("second name")).unwrap();
        let mut ready = example.target();
        assert!(ready.look(Place::Database, control).unwrap().is_none());
        fs::hard_link(&working_copy, &path).unwrap();
        let others = [
            folder.join("working copy.kdbx"),
            example.path("link"),
            example.path("second name"),
        ];
        let others = others.iter().map(|path| example.target_at(path));
        for mut target in [ready].into_iter().chain(others) {
            let look = target.look(Place::Database, control);
            assert_eq!(look.err(), Some(TargetError::Refused));
            assert!(target.is_working_copy());
        }
        assert_eq!(fs::read(&working_copy).unwrap(), b"local");
    }

    /// The answer of a server can get lost. The system asks again then, and hears
    /// that the new name is taken: by the very same file.
    #[test]
    fn a_renaming_that_has_happened_already_is_not_refused() {
        let example = Example::empty();
        fs::write(example.path("new"), NEW).unwrap();
        fs::hard_link(example.path("new"), example.path(NAME)).unwrap();
        let mut target = example.target();
        let (from, to) = (Place::Beside("new"), Place::Database);
        let result = target.rename(from, to, Existing::Keep, &example.control);
        assert_eq!(result, Err(TargetError::Unknown));
    }

    /// Half a file is there and stays. Nobody may say that nothing has happened.
    #[test]
    fn a_new_file_that_cannot_be_removed_is_not_kept_secret() {
        let example = Example::empty();
        let folder = example.path("");
        let protect = move |step| {
            if step == Step::Write {
                set_mode(&folder, 0o500);
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        let path = example.path(NAME);
        let mut target = example.target_with(example.destination(&path), protect);
        let condition = Condition::IfMissing;
        let result = target.write(Place::Database, NEW, condition, &example.control);
        set_mode(&example.path(""), 0o700);
        assert_eq!(result, Err(TargetError::Unknown));
        assert_eq!(example.names(), [NAME]);
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// The others in the family have to be able to read it.
    #[test]
    fn a_new_file_is_for_those_who_use_the_folder() {
        let example = Example::empty();
        let path = example.path(NAME);
        fs::write(example.path("usual"), "").unwrap();
        let mut target = example.target();
        example.send(&mut target, OLD, Existing::Keep).unwrap();
        assert_eq!(mode(&path), mode(&example.path("usual")));
        // Whoever has changed that knows why.
        for rights in [0o600, 0o640, 0o664] {
            set_mode(&path, rights);
            example.send(&mut target, NEW, Existing::Replace).unwrap();
            assert_eq!(mode(&path), rights);
        }
    }

    #[test]
    fn a_folder_that_may_not_be_changed_is_known_beforehand() {
        let example = Example::new();
        let control = &example.control;
        let (path, folder) = (example.path(NAME), example.path(""));
        // Whether files can be renamed there or not.
        for (mode_of_file, mode_of_folder, overwrites_directly, expected) in [
            (0o600, 0o700, false, true),
            (0o400, 0o700, false, false),
            (0o600, 0o500, false, false),
            (0o600, 0o500, true, true),
            (0o400, 0o700, true, false),
        ] {
            set_mode(&path, mode_of_file);
            set_mode(&folder, mode_of_folder);
            let destination = Destination {
                overwrites_directly,
                ..example.destination(&path)
            };
            let mut target = example.target_with(destination, no_watch);
            target.look(Place::Database, control).unwrap();
            assert_eq!(target.capabilities().is_writable, expected);
            let new = Place::Beside("new");
            let result = target.write(new, NEW, Condition::IfMissing, control);
            let is_allowed = mode_of_folder == 0o700;
            let expected = (!is_allowed).then_some(TargetError::NotAllowed);
            assert_eq!(result.err(), expected);
            set_mode(&folder, 0o700);
            let _ = fs::remove_file(example.path("new"));
        }
        assert_eq!(fs::read(&path).unwrap(), OLD);
    }

    #[test]
    fn a_file_that_may_not_be_read_is_no_missing_one() {
        let example = Example::new();
        set_mode(&example.path(NAME), 0o000);
        let mut target = example.target();
        let not_allowed = Some(TargetError::NotAllowed);
        let expected = [not_allowed, not_allowed, None, None];
        assert_eq!(errors(&mut target, &example.control), expected);
        set_mode(&example.path(""), 0o000);
        let look = target.look(Place::Database, &example.control);
        assert_eq!(look.err(), not_allowed);
        set_mode(&example.path(""), 0o700);
    }
}
