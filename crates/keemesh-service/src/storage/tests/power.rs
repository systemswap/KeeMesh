//! What a loss of power can leave behind.
//!
//! The end of the program is not enough for that: what the system has in its memory
//! it still writes then. Without power only that is sure to be on the medium what
//! was forced there, and of the rest any part can be there or not. So [`Medium`]
//! notes during a flow what is sure, makes every state that is possible at any
//! moment, and the test opens each of them.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
};

use super::*;
use crate::storage::export::create_plain;

/// The number that a file keeps when it is renamed.
type Number = u64;

/// Which file each name stands for, `None` where there is none any more.
type Names = BTreeMap<PathBuf, Option<Number>>;

/// A folder with everything below it, and what of it would be left.
///
/// The folders themselves are taken for safe, see
/// [`keemesh_platform::files::create_private_folder`].
pub(crate) struct Medium<'a> {
    folder: &'a Path,
    last: Cell<Option<Step>>,
    done: Cell<usize>,
    notes: RefCell<Notes>,
}

#[derive(Default)]
struct Notes {
    /// The names as the program sees them.
    names: BTreeMap<PathBuf, Number>,
    /// Those that are sure to be on the medium.
    safe: BTreeMap<PathBuf, Number>,
    /// The changes of names since then. Each happens as a whole or not at all.
    changes: Vec<Names>,
    files: BTreeMap<Number, Content>,
    found: BTreeSet<Remains>,
}

struct Content {
    /// As long as it is open, no other file gets its number.
    _open: fs::File,
    /// As the program sees it.
    seen: Vec<u8>,
    /// What is sure to be on the medium.
    safe: Vec<u8>,
}

/// What a loss of power leaves behind.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Remains {
    /// How many times the program has said before that something is done, see
    /// [`Medium::is_done`].
    pub(crate) done: usize,
    pub(crate) files: BTreeMap<PathBuf, Vec<u8>>,
}

impl<'a> Medium<'a> {
    /// Everything that is there now is safe.
    pub(crate) fn new(folder: &'a Path) -> Self {
        let medium = Self {
            folder,
            last: Cell::new(None),
            done: Cell::new(0),
            notes: RefCell::default(),
        };
        medium.look();
        medium.notes.borrow_mut().take_for_safe();
        medium
    }

    /// The [`Watch`] of the flow.
    pub(crate) fn watch(&self, step: Step) -> io::Result<()> {
        self.look();
        self.last.set(Some(step));
        Ok(())
    }

    /// The flow has told the user, or the next flow, that it is done.
    pub(crate) fn is_done(&self) {
        self.look();
        self.last.set(None);
        self.done.set(self.done.get() + 1);
        self.look();
    }

    /// Every state that was possible at some moment.
    pub(crate) fn remains(self) -> BTreeSet<Remains> {
        self.notes.into_inner().found
    }

    /// Notes what the last step has done.
    fn look(&self) {
        let notes = &mut *self.notes.borrow_mut();
        let mut names = BTreeMap::new();
        for path in files_below(self.folder) {
            let number = fs::metadata(&path).unwrap().ino();
            let file = notes.files.entry(number).or_insert_with(|| Content {
                _open: fs::File::open(&path).unwrap(),
                seen: Vec::new(),
                safe: Vec::new(),
            });
            file.seen = fs::read(&path).unwrap();
            names.insert(path, number);
        }
        let of_both = notes.names.keys().chain(names.keys());
        let change: Names = of_both
            .filter(|path| notes.names.get(*path) != names.get(*path))
            .map(|path| (path.clone(), names.get(path).copied()))
            .collect();
        if !change.is_empty() {
            notes.changes.push(change);
        }
        notes.names = names;
        match self.last.get() {
            Some(Step::Flush) => notes.force_contents(),
            Some(Step::FlushFolder) => {
                for change in notes.changes.drain(..) {
                    apply(&change, &mut notes.safe);
                }
            }
            _ => {}
        }
        notes.add(self.done.get());
    }
}

impl Notes {
    fn take_for_safe(&mut self) {
        self.safe.clone_from(&self.names);
        self.changes.clear();
        self.force_contents();
        self.found.clear();
    }

    /// The files are written one after the other, so there is no other one that is not
    /// safe.
    fn force_contents(&mut self) {
        for file in self.files.values_mut() {
            file.safe.clone_from(&file.seen);
        }
    }

    /// Adds what a loss of power would leave at this moment.
    fn add(&mut self, done: usize) {
        for choice in 0..1_u32 << self.changes.len() {
            let mut names = self.safe.clone();
            for (number, change) in self.changes.iter().enumerate() {
                if choice & 1 << number != 0 {
                    apply(change, &mut names);
                }
            }
            let mut states = vec![BTreeMap::new()];
            for (path, number) in names {
                let contents = self.files[&number].possible();
                let with = |content: &Vec<u8>| {
                    let mut states = states.clone();
                    for state in &mut states {
                        state.insert(path.clone(), content.clone());
                    }
                    states
                };
                states = contents.iter().flat_map(with).collect();
            }
            let remains = states.into_iter().map(|files| Remains { done, files });
            self.found.extend(remains);
        }
    }
}

impl Remains {
    /// Puts these files, and no others, into the folder.
    pub(crate) fn put(&self, folder: &Path) {
        for path in files_below(folder) {
            fs::remove_file(path).unwrap();
        }
        for (path, content) in &self.files {
            fs::write(path, content).unwrap();
        }
    }
}

fn apply(change: &Names, names: &mut BTreeMap<PathBuf, Number>) {
    for (path, number) in change {
        match number {
            Some(number) => names.insert(path.clone(), *number),
            None => names.remove(path),
        };
    }
}

impl Content {
    /// What can be in the file: everything or nothing of what is not sure, a part of
    /// it, and zeros where the length is there before the content.
    fn possible(&self) -> BTreeSet<Vec<u8>> {
        let (seen, safe) = (&self.seen, &self.safe);
        if seen == safe {
            return BTreeSet::from([safe.clone()]);
        }
        let half = &seen[..seen.len() / 2];
        let mut with_zeros = half.to_vec();
        with_zeros.resize(seen.len(), 0);
        let zeros = vec![0; seen.len()];
        BTreeSet::from([safe.clone(), half.to_vec(), with_zeros, zeros, seen.clone()])
    }
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(path) = open.pop() {
        if path.is_dir() {
            let entries = fs::read_dir(&path).unwrap();
            open.extend(entries.map(|entry| entry.unwrap().path()));
        } else {
            found.push(path);
        }
    }
    found
}

/// Short, because there are many states.
const NEW: &[u8] = b"the new content";
const NEXT: &[u8] = b"the next content";

/// Writes two times, and gives what the name stands for in every state that is
/// possible. `hidden` is a step that the medium does not learn of, as if it did not
/// happen.
fn states_of(write: Writing, old: Option<&[u8]>, hidden: Option<Step>) -> Vec<Remains> {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    if let Some(old) = old {
        fs::write(&path, old).unwrap();
    }
    let medium = Medium::new(folder.path());
    let watch = |step| {
        if hidden == Some(step) {
            // Anything else that forces nothing.
            return medium.watch(Step::Look);
        }
        medium.watch(step)
    };
    write(&path, NEW, &watch).unwrap();
    medium.is_done();
    replace_known(&path, NEXT, &watch).unwrap();
    medium.is_done();
    medium.remains().into_iter().collect()
}

/// The content of the file with this name.
fn content<'a>(remains: &'a Remains, name: &str) -> Option<&'a [u8]> {
    let mut files = remains.files.iter();
    let file = files.find(|(path, _)| path.file_name().is_some_and(|found| found == name));
    file.map(|(_, content)| content.as_slice())
}

#[test]
fn a_loss_of_power_leaves_a_complete_file() {
    for (write, old) in [
        (replace_known as Writing, Some(OLD)),
        (replace_any, Some(OLD)),
        (replace_any, None),
        (create_new, None),
        (export_with_a_name, None),
    ] {
        let states = states_of(write, old, None);
        assert!(states.len() > 10, "{}", states.len());
        for remains in &states {
            let found = content(remains, NAME);
            let allowed: &[Option<&[u8]>] = match remains.done {
                0 => &[old, Some(NEW)],
                1 => &[Some(NEW), Some(NEXT)],
                _ => &[Some(NEXT)],
            };
            assert!(allowed.contains(&found), "{remains:?}");
        }
    }
}

fn export_with_a_name(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    create_plain(None, path, content, watch)
}

/// A file without a name is not on the [`Medium`] before it has one, and perhaps not in
/// its file system either. It is safe when the user hears of it, and there is no other
/// file with its content at any time.
#[cfg(target_os = "linux")]
#[test]
fn a_loss_of_power_leaves_an_attachment_in_no_other_file() {
    let folder = TestFolder::new();
    if keemesh_platform::files::NamelessFile::create(folder.path()).is_none() {
        keemesh_platform::testing::skip("a file without a name", "not in this file system");
        return;
    }
    let states = states_of(export, None, None);
    assert!(states.len() > 10, "{}", states.len());
    for remains in &states {
        let found = content(remains, NAME);
        match remains.done {
            0 => assert!(remains.files.len() <= usize::from(found.is_some())),
            1 => assert!([Some(NEW), Some(NEXT)].contains(&found), "{remains:?}"),
            _ => assert_eq!(found, Some(NEXT)),
        }
    }
    // It is forced to the medium once more, because it has its name only now.
    let is_damaged = |remains: &Remains| remains.done == 1 && content(remains, NAME) == Some(b"");
    assert!(!states.iter().any(is_damaged));
    let states = states_of(export, None, Some(Step::Flush));
    assert!(states.iter().any(is_damaged));
}

#[test]
fn a_loss_of_power_leaves_both_versions() {
    let states = states_of(write_beside, Some(OLD), None);
    for remains in &states {
        let allowed: &[&[u8]] = match remains.done {
            0 => &[OLD],
            1 => &[OLD, NEXT],
            _ => &[NEXT],
        };
        assert!(content(remains, NAME).is_some_and(|found| allowed.contains(&found)));
        let beside = content(remains, BESIDE);
        assert!(beside == Some(NEW) || beside.is_none() && remains.done == 0);
    }
}

/// The states say nothing if they do not show what each of the two steps is for.
#[test]
fn without_its_steps_a_save_is_not_safe() {
    let is_damaged = |remains: &Remains| {
        content(remains, NAME).is_none_or(|found| ![OLD, NEW, NEXT].contains(&found))
    };
    let is_lost = |remains: &Remains| match remains.done {
        0 => false,
        1 => content(remains, NAME) == Some(OLD),
        _ => content(remains, NAME) != Some(NEXT),
    };
    let states = states_of(replace_known, Some(OLD), Some(Step::Flush));
    assert!(states.iter().any(is_damaged));
    let states = states_of(replace_known, Some(OLD), Some(Step::FlushFolder));
    assert!(!states.iter().any(is_damaged) && states.iter().any(is_lost));
}

/// What the other tests take for done because of its name is done: the step is asked
/// for right before the call that forces something to the medium.
#[test]
fn the_steps_that_make_it_safe_do_so() {
    let mut found = BTreeMap::new();
    for (name, text) in callers::sources() {
        let lines: Vec<_> = text.lines().map(str::trim).collect();
        for (number, line) in lines.iter().enumerate() {
            let step = match () {
                () if line.contains("watch(Step::Flush)") => "file.sync_all()",
                () if line.contains("watch(Step::FlushFolder)") => "sync_folder(",
                () => continue,
            };
            let next = lines.get(number + 1).unwrap_or(&"");
            assert!(
                line.contains(step) || next.starts_with(step),
                "{name}: {line}"
            );
            *found.entry(step).or_insert(0) += 1;
        }
    }
    assert_eq!(
        found,
        BTreeMap::from([("file.sync_all()", 2), ("sync_folder(", 4)])
    );
}
