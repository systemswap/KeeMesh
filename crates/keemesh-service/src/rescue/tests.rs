//! A rescued copy is found at the next start, whatever has happened to the
//! configuration, and no other file is taken for one.

use std::cell::Cell;

use keemesh_platform::testing::TestFolder;

use super::*;
use crate::{
    Session,
    config::{Config, ConfigStore},
    testing::{add, open, titles_in},
};

/// A database with an entry that its own file does not have.
struct Example {
    _folder: TestFolder,
    paths: AppPaths,
    path: PathBuf,
    session: Session,
}

impl Example {
    fn new() -> Self {
        let folder = TestFolder::new();
        let path = folder.path().join("example.kdbx");
        let mut session = open(&path);
        add(&mut session, "Mail");
        Self {
            paths: AppPaths {
                config: folder.path().join("config"),
                data: folder.path().join("data"),
                documents: None,
            },
            _folder: folder,
            path,
            session,
        }
    }

    fn job(&self) -> RescueJob {
        self.session.rescue_job(&self.paths).unwrap()
    }

    fn rescue(&self) -> PathBuf {
        self.job().run().unwrap().path
    }

    fn found(&self) -> Vec<PathBuf> {
        let found = FindRescuedJob::new(&self.paths).run();
        assert!(found.iter().all(|found| found.database == self.path));
        found.into_iter().map(|found| found.copy.path).collect()
    }

    fn confirm(&self, copy: &Path) {
        ConfirmRescueJob::new(&self.paths, copy.to_owned()).run();
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.paths.data).into_iter().flatten();
        let name = |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<String> = entries
            .map(|entry| name(entry).into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn note(&self) -> PathBuf {
        let names = self.names();
        let mut notes = names.iter().filter(|name| is_note(OsStr::new(name)));
        let note = notes.next().expect("a note");
        assert_eq!(notes.next(), None);
        self.paths.data.join(note)
    }
}

#[test]
fn a_copy_is_found_without_the_configuration() {
    let example = Example::new();
    assert!(example.found().is_empty());
    let copy = example.rescue();
    assert_eq!(example.found(), std::slice::from_ref(&copy));
    assert_eq!(titles_in(&copy), ["Mail"]);
    // Nothing was changed by that, and it is still there the next time.
    let names = example.names();
    assert_eq!(names.len(), 2);
    assert_eq!(example.found(), std::slice::from_ref(&copy));
    assert_eq!(example.names(), names);
}

#[test]
fn a_copy_that_is_confirmed_is_not_reported_and_stays() {
    let example = Example::new();
    let (first, second) = (example.rescue(), example.rescue());
    assert_eq!(example.found().len(), 2);
    example.confirm(&first);
    assert_eq!(example.found(), std::slice::from_ref(&second));
    example.confirm(&second);
    assert!(example.found().is_empty());
    assert_eq!(example.names().len(), 4);
    assert_eq!(titles_in(&first), ["Mail"]);
    assert_eq!(titles_in(&second), ["Mail"]);
}

/// The content decides, not the name.
#[test]
fn only_the_copy_itself_is_taken_for_it() {
    let example = Example::new();
    let copy = example.rescue();
    let content = fs::read(&copy).unwrap();
    let data = &example.paths.data;

    // The user has renamed it.
    let renamed = data.join("Another name.KDBX");
    fs::rename(&copy, &renamed).unwrap();
    // A file of somebody else has the former name and the same size.
    let mut other = content.clone();
    *other.last_mut().unwrap() ^= 1;
    fs::write(&copy, &other).unwrap();
    assert_eq!(example.found(), std::slice::from_ref(&renamed));

    // It was opened and changed since.
    fs::write(&renamed, &other).unwrap();
    assert!(example.found().is_empty());
    fs::write(&renamed, [&content[..], b"more"].concat()).unwrap();
    assert!(example.found().is_empty());

    // It has gone, or it is no database by its name.
    fs::remove_file(&renamed).unwrap();
    fs::write(data.join("note.txt"), &content).unwrap();
    assert!(example.found().is_empty());
    assert_eq!(fs::read(&copy).unwrap(), other);
}

#[test]
fn what_is_no_note_of_ours_is_left_alone() {
    let example = Example::new();
    let copy = example.rescue();
    let note = example.note();
    let text = fs::read_to_string(&note).unwrap();
    fs::remove_file(&note).unwrap();
    let data = &example.paths.data;
    for name in [
        "rescued-0123456789abcde.json",
        "rescued-0123456789abcdef0.json",
        "rescued-0123456789abcdeg.json",
        "rescued-0123456789abcdef.txt",
        "Rescued-0123456789abcdef.json",
        "my rescued-0123456789abcdef.json",
    ] {
        fs::write(data.join(name), &text).unwrap();
    }
    fs::create_dir(data.join("rescued-00000000000000aa.json")).unwrap();
    assert!(example.found().is_empty());
    let before = example.names();
    example.confirm(&copy);
    assert_eq!(example.names(), before);

    // The right name, and something else in it.
    let long = format!("{text}{}", " ".repeat(1 << 16));
    let without = |field: &str| text.replace(field, "other");
    for wrong in [
        String::new(),
        "[]".to_owned(),
        "{".to_owned(),
        long,
        without("database"),
        without("sha256"),
        without("size"),
        without("time"),
    ] {
        fs::write(&note, &wrong).unwrap();
        assert!(example.found().is_empty(), "{wrong:.40}");
        example.confirm(&copy);
        assert_eq!(fs::read_to_string(&note).unwrap(), wrong);
    }
    // A mark that is missing or makes no sense is none.
    fs::write(&note, without("confirmed")).unwrap();
    assert_eq!(example.found(), [copy]);
}

#[cfg(unix)]
#[test]
fn a_note_leads_to_no_other_file() {
    let example = Example::new();
    let copy = example.rescue();
    let (note, data) = (example.note(), &example.paths.data);
    let elsewhere = example.path.with_file_name("elsewhere");
    // Neither the note nor the copy may be a link.
    fs::rename(&note, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &note).unwrap();
    assert!(example.found().is_empty());
    fs::remove_file(&note).unwrap();
    fs::rename(&elsewhere, &note).unwrap();
    assert_eq!(example.found().len(), 1);
    fs::rename(&copy, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("link.kdbx")).unwrap();
    assert!(example.found().is_empty());
}

/// The program ends at any step. Either there is no copy yet, or the next start finds
/// it: the note comes first.
#[test]
fn a_program_that_ends_at_any_step_leaves_no_copy_without_a_note() {
    let mut at = 0;
    loop {
        let example = Example::new();
        let copies = || {
            let names = example.names();
            let copies = names
                .iter()
                .filter(|name| is_database_name(OsStr::new(name)));
            copies.count()
        };
        let (step, seen) = (Cell::new(0), Cell::new(false));
        let result = example.job().run_with(&|_| {
            // What is there now is there after an end at this moment as well.
            assert_eq!(example.found().len(), copies());
            seen.set(seen.get() || copies() > 0);
            step.set(step.get() + 1);
            if step.get() > at {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        });
        if let Ok(rescued) = result {
            assert_eq!(example.found(), [rescued.path]);
            assert!(seen.get(), "no step after the copy has its name");
            break;
        }
        // It is tried again later, and a note without a copy would stay for ever.
        assert_eq!(example.names(), Vec::<String>::new(), "step {at}");
        at += 1;
    }
    assert!(at > 4);
}

/// The configuration knows of a copy from now on, but only once.
#[test]
fn the_configuration_takes_over_what_was_found() {
    let example = Example::new();
    let copy = example.rescue();
    let (_, mut config, _) = ConfigStore::open(&example.paths);
    let found = || FindRescuedJob::new(&example.paths).run().remove(0);
    assert!(config.note_found_rescue(found()));
    assert_eq!(config.databases[0].path, example.path);
    assert!(!config.note_found_rescue(found()));
    assert_eq!(config.rescued(&example.path), [found().copy]);

    // The database goes on in another file, and the configuration knows that.
    let moved = example.path.with_file_name("moved.kdbx");
    config.relocate(&example.path, &moved);
    assert!(!config.note_found_rescue(found()));
    assert_eq!(config.rescued(&moved).len(), 1);
    config.forget_rescue(&moved, &copy);
    assert_eq!(config.rescued(&moved), []);

    // What the job has brought is known as well.
    let mut config = Config::default();
    let rescued = example.job().run().unwrap();
    config.note_rescue(&example.path, &rescued);
    let of_this = |found: &FoundRescue| found.copy.path == rescued.path;
    let found = FindRescuedJob::new(&example.paths).run();
    let found = found.into_iter().find(of_this).unwrap();
    assert!(!config.note_found_rescue(found));
}

/// The copy is encrypted, but its note names the database.
#[cfg(unix)]
#[test]
fn only_the_user_can_read_what_was_rescued() {
    use std::os::unix::fs::PermissionsExt;

    let example = Example::new();
    let copy = example.rescue();
    let others = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o077;
    let all = [&example.paths.data, &copy, &example.note()];
    assert_eq!(all.map(|path| others(path)), [0; 3]);
    example.confirm(&copy);
    assert_eq!(all.map(|path| others(path)), [0; 3]);
}
