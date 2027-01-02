//! Every step of a save fails, is the last one of the program, or meets
//! another program (DB-07 to DB-09).

mod callers;
pub(crate) mod disks;
mod foreign;
#[cfg(windows)]
mod in_use;
mod plain;
#[cfg(unix)]
mod plain_races;
#[cfg(unix)]
pub(crate) mod power;
#[cfg(target_os = "linux")]
mod twice;

use std::{
    cell::{Cell, RefCell},
    env, fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime},
};

use keemesh_platform::testing::TestFolder;

use super::{
    FileState, Step, StoredFile, Watch, Written, create_beside, create_new, export, leftovers,
    no_watch, replace_any,
};
#[cfg(unix)]
use crate::Error;

const LIMIT: u64 = 1 << 30;
const NAME: &str = "example.kdbx";
const BESIDE: &str = "example (KeeMesh 1).kdbx";
const OLD: &[u8] = b"the old content";
const FOREIGN: &[u8] = b"the content of another program";

/// Three pieces, so that a save can fail in the middle of the content.
fn new_content() -> Vec<u8> {
    (0..5 << 19)
        .map(|number: u32| number.to_le_bytes()[0])
        .collect()
}

/// The steps of a save of this content that replaces a file.
const STEPS: [Step; 12] = [
    Step::Create,
    Step::Write,
    Step::Write,
    Step::Write,
    Step::Rights,
    Step::Flush,
    Step::ReadBack,
    Step::ReadBack,
    Step::ReadBack,
    Step::Compare,
    Step::Rename,
    Step::FlushFolder,
];

/// Runs `act` before the step with this number.
fn at<'a>(
    number: usize,
    act: impl Fn() -> io::Result<()> + 'a,
) -> impl Fn(Step) -> io::Result<()> + 'a {
    let next = Cell::new(0);
    move |_| {
        let current = next.replace(next.get() + 1);
        if current == number { act() } else { Ok(()) }
    }
}

fn read(path: &Path) -> StoredFile {
    StoredFile::read(path, LIMIT).unwrap().1
}

/// A folder with a file that has the old content.
fn example() -> (TestFolder, PathBuf, StoredFile) {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    fs::write(&path, OLD).unwrap();
    let stored = read(&path);
    (folder, path, stored)
}

/// Any way to write a file with this name.
type Writing = fn(&Path, &[u8], Watch<'_>) -> io::Result<()>;

fn replace_known(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    read(path).write(content, watch).map(|_| ())
}

fn write_beside(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    create_beside(path, content, watch).map(|_| ())
}

#[test]
fn the_steps_have_their_order() {
    let (folder, path, mut stored) = example();
    let new = new_content();
    let steps = RefCell::new(Vec::new());
    let watch = |step| {
        steps.borrow_mut().push(step);
        let names = folder.names();
        let content = fs::read(&path).unwrap();
        // The name stands for a complete file at any time.
        let is_placed = step == Step::FlushFolder;
        assert_eq!(content == new, is_placed, "{step:?}");
        assert!(is_placed || content == OLD);
        assert_eq!(
            names.len(),
            if step == Step::Create || is_placed {
                1
            } else {
                2
            }
        );
        if matches!(step, Step::Flush | Step::Compare | Step::Rename) {
            let other = names.iter().find(|name| *name != NAME).unwrap();
            assert!(fs::read(folder.path().join(other)).unwrap() == new);
        }
        Ok(())
    };
    assert_eq!(stored.write(&new, &watch).unwrap(), Written::Replaced);
    assert_eq!(steps.into_inner(), STEPS);
    assert_eq!(folder.names(), [NAME]);
    assert_eq!(stored.look().unwrap(), FileState::Unchanged);
}

#[test]
fn an_error_at_any_step_leaves_the_old_file() {
    let new = new_content();
    for (number, step) in STEPS.into_iter().enumerate() {
        for kind in [io::ErrorKind::StorageFull, io::ErrorKind::PermissionDenied] {
            let (folder, path, mut stored) = example();
            let error = stored.write(&new, &at(number, || Err(kind.into())));
            assert_eq!(error.unwrap_err().kind(), kind, "step {number}");
            let is_placed = step == Step::FlushFolder;
            let content = fs::read(&path).unwrap();
            assert!(
                content == if is_placed { &new } else { OLD },
                "step {number}"
            );
            assert_eq!(folder.names(), [NAME], "step {number}");
            // The next save works and does not take the file for a foreign one.
            assert_eq!(stored.write(b"next", &no_watch).unwrap(), Written::Replaced);
            assert_eq!(fs::read(&path).unwrap(), b"next");
            assert_eq!(folder.names(), [NAME]);
        }
    }
}

/// How many steps it takes to write a new file like this.
fn count_steps(write: Writing) -> usize {
    let folder = TestFolder::new();
    let count = Cell::new(0);
    let watch = |_| {
        count.set(count.get() + 1);
        Ok(())
    };
    write(&folder.path().join(NAME), &new_content(), &watch).unwrap();
    count.get()
}

#[test]
fn an_error_at_any_step_leaves_no_new_file() {
    let new = new_content();
    for write in [create_new as Writing, write_beside, export] {
        let steps = count_steps(write);
        // Without the comparison.
        assert!(steps >= STEPS.len() - 1);
        for number in 0..steps {
            let folder = TestFolder::new();
            let path = folder.path().join(NAME);
            let fail = || Err(io::ErrorKind::StorageFull.into());
            let error = write(&path, &new, &at(number, fail)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::StorageFull, "step {number}");
            assert!(folder.names().is_empty(), "step {number}");
            write(&path, &new, &no_watch).unwrap();
            assert_eq!(folder.names().len(), 1);
        }
    }
}

#[test]
fn an_error_at_any_step_leaves_the_files_of_the_program() {
    let new = new_content();
    for number in 0..STEPS.len() - 1 {
        let (folder, path, _) = example();
        let fail = || Err(io::ErrorKind::StorageFull.into());
        replace_any(&path, &new, &at(number, fail)).unwrap_err();
        let is_placed = number == STEPS.len() - 2;
        assert!(fs::read(&path).unwrap() == if is_placed { &new } else { OLD });
        assert_eq!(folder.names(), [NAME]);
    }
}

#[test]
fn an_error_at_any_step_leaves_the_file_that_an_export_replaces() {
    let new = new_content();
    for number in 0..STEPS.len() - 1 {
        let (folder, path, _) = example();
        let fail = || Err(io::ErrorKind::StorageFull.into());
        let error = export(&path, &new, &at(number, fail)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        let is_placed = number == STEPS.len() - 2;
        assert!(fs::read(&path).unwrap() == if is_placed { &new } else { OLD });
        assert_eq!(folder.names(), [NAME], "step {number}");
        export(&path, &new, &no_watch).unwrap();
        assert!(fs::read(&path).unwrap() == new);
        assert_eq!(folder.names(), [NAME]);
    }
}

#[test]
fn an_export_never_replaces_a_database() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    crate::testing::create(&path);
    let content = fs::read(&path).unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut names = vec![path.clone()];
    #[cfg(unix)]
    {
        let (link, second) = (folder.path().join("link"), folder.path().join("second"));
        std::os::unix::fs::symlink(NAME, &link).unwrap();
        fs::hard_link(&path, &second).unwrap();
        names.extend([link, second]);
    }
    for name in names {
        let error = export(&name, b"new", &no_watch).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(fs::read(&path).unwrap() == content);
    }
    // Nor anything that is no file.
    let error = export(folder.path(), b"new", &no_watch).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    // A short file and an empty one are none.
    for old in [&content[..7], b""] {
        fs::write(&path, old).unwrap();
        export(&path, b"new", &no_watch).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}

const CRASH: &str = "KEEMESH_TEST_CRASH";
const CRASHED: i32 = 77;

/// The part of the next test that runs in another process and ends there.
#[test]
fn crash() {
    let Ok(task) = env::var(CRASH) else {
        return;
    };
    let mut parts = task.splitn(3, ':');
    let mut part = || parts.next().unwrap();
    let write = match part() {
        "replace" => replace_known as Writing,
        "create" => create_new,
        "beside" => write_beside,
        "any" => replace_any,
        "export" => export,
        other => panic!("{other}"),
    };
    let number = part().parse().unwrap();
    // Nothing is released: for the files this is the end of the computer,
    // except that the system still writes what it has in memory.
    let end = || std::process::exit(CRASHED);
    write(Path::new(part()), &new_content(), &at(number, end)).unwrap();
}

/// Runs a test of this file in another process.
fn run_alone(test: &str, variable: &str, value: &str) -> std::process::Output {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["--exact", test]).env(variable, value);
    command.output().unwrap()
}

#[test]
fn the_end_of_the_program_at_any_step_leaves_a_complete_file() {
    let new = new_content();
    for (operation, has_old, steps) in [
        ("replace", true, STEPS.len()),
        ("create", false, STEPS.len() - 1),
        ("beside", true, STEPS.len() - 1),
        ("any", true, STEPS.len() - 1),
    ] {
        for number in 0..=steps {
            let folder = TestFolder::new();
            let path = folder.path().join(NAME);
            if has_old {
                fs::write(&path, OLD).unwrap();
            }
            let task = format!("{operation}:{number}:{}", path.to_str().unwrap());
            let output = run_alone("storage::tests::crash", CRASH, &task);
            let step = format!("{operation}, step {number}");
            // One more than there are: the save comes to its end.
            let expected = if number == steps { 0 } else { CRASHED };
            assert_eq!(output.status.code(), Some(expected), "{step}");
            let is_placed = number >= steps - 1;

            match fs::read(&path) {
                Ok(content) if operation == "beside" => assert!(content == OLD, "{step}"),
                Ok(content) => assert!(content == if is_placed { &new } else { OLD }, "{step}"),
                Err(_) => assert!(!has_old && !is_placed, "{step}"),
            }
            if operation == "beside" {
                let beside = fs::read(folder.path().join(BESIDE));
                assert_eq!(beside.is_ok_and(|content| content == new), is_placed);
            }
            // What was left behind is reported, and complete from the moment
            // on when everything was written.
            let left = leftovers(&path);
            let is_written = (2..steps - 1).contains(&number);
            assert_eq!(left.len(), usize::from(is_written), "{step}");
            if number >= 4 && is_written {
                assert!(fs::read(&left[0].path).unwrap() == new, "{step}");
            }
            // The next save works and leaves it alone.
            if path.exists() {
                assert_eq!(
                    read(&path).write(b"next", &no_watch).unwrap(),
                    Written::Replaced
                );
            } else {
                create_new(&path, b"next", &no_watch).unwrap();
            }
            assert_eq!(leftovers(&path), left, "{step}");
        }
    }
}

/// How another program saves its own version.
type Change = fn(&Path);

const FOREIGN_WAYS: [(&str, Change); 5] = [
    ("renames a new file", |path| {
        let other = path.with_extension("other");
        fs::write(&other, FOREIGN).unwrap();
        fs::rename(other, path).unwrap();
    }),
    ("writes into the file", |path| {
        fs::write(path, FOREIGN).unwrap()
    }),
    ("adds to the file", |path| {
        let mut file = fs::File::options().append(true).open(path).unwrap();
        file.write_all(FOREIGN).unwrap();
    }),
    ("keeps the size and the time", |path| {
        let time = fs::metadata(path).unwrap().modified().unwrap();
        let mut content = fs::read(path).unwrap();
        content[0] ^= 1;
        fs::write(path, content).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }),
    ("deletes the file and creates it again", |path| {
        fs::remove_file(path).unwrap();
        fs::write(path, FOREIGN).unwrap();
    }),
];

#[test]
fn a_foreign_change_at_any_moment_is_never_lost() {
    let new = new_content();
    for (way, change) in FOREIGN_WAYS {
        for (number, at_step) in STEPS.into_iter().enumerate() {
            let (folder, path, mut stored) = example();
            let foreign = RefCell::new(Vec::new());
            let watch = at(number, || {
                change(&path);
                foreign.replace(fs::read(&path)?);
                Ok(())
            });
            let written = stored.write(&new, &watch).unwrap();
            drop(watch);
            let foreign = foreign.into_inner();
            let step = format!("{way}, step {number}");
            if at_step == Step::FlushFolder {
                // The other program has replaced the new version, which it
                // could have read. The next save notices it.
                assert_eq!(written, Written::Replaced, "{step}");
                let next = stored.write(b"next", &no_watch).unwrap();
                assert_eq!(next, Written::Beside(folder.path().join(BESIDE)), "{step}");
            } else {
                let beside = folder.path().join(BESIDE);
                assert_eq!(written, Written::Beside(beside.clone()), "{step}");
                assert!(fs::read(&beside).unwrap() == new, "{step}");
                assert_eq!(stored.path(), beside);
            }
            assert!(fs::read(&path).unwrap() == foreign, "{step}");
            assert_eq!(folder.names(), [BESIDE, NAME], "{step}");
        }
    }
}

/// A sync client that has written the same content again is no reason for a
/// second file.
#[test]
fn a_foreign_save_without_a_change_is_none() {
    let new = new_content();
    for number in 0..STEPS.len() - 1 {
        let (folder, path, mut stored) = example();
        let watch = at(number, || {
            let other = path.with_extension("other");
            fs::write(&other, OLD)?;
            fs::rename(other, &path)
        });
        assert_eq!(stored.write(&new, &watch).unwrap(), Written::Replaced);
        assert!(fs::read(&path).unwrap() == new, "step {number}");
        assert_eq!(folder.names(), [NAME]);
    }
}

#[test]
fn a_change_before_the_save_is_noticed() {
    for (way, change) in FOREIGN_WAYS {
        let (folder, path, mut stored) = example();
        assert_eq!(stored.look().unwrap(), FileState::Unchanged);
        change(&path);
        assert_eq!(stored.look().unwrap(), FileState::Changed, "{way}");
        let written = stored.write(b"new", &no_watch).unwrap();
        let beside = folder.path().join(BESIDE);
        assert_eq!(written, Written::Beside(beside.clone()), "{way}");

        // From now on the new file is the own one.
        assert_eq!(stored.look().unwrap(), FileState::Unchanged);
        assert_eq!(
            stored.write(b"newer", &no_watch).unwrap(),
            Written::Replaced
        );
        assert_eq!(fs::read(&beside).unwrap(), b"newer");
        change(&beside);
        let written = stored.write(b"newest", &no_watch).unwrap();
        let second = folder.path().join("example (KeeMesh 2).kdbx");
        assert_eq!(written, Written::Beside(second));
        assert_eq!(folder.names().len(), 3);
    }
}

#[test]
fn a_deleted_file_is_written_again() {
    let new = new_content();
    for number in 0..STEPS.len() - 1 {
        let (folder, path, mut stored) = example();
        let watch = at(number, || fs::remove_file(&path));
        let written = stored.write(&new, &watch).unwrap();
        assert_eq!(written, Written::Recreated, "step {number}");
        assert!(fs::read(&path).unwrap() == new);
        assert_eq!(folder.names(), [NAME]);
    }
    let (_folder, path, mut stored) = example();
    fs::remove_file(&path).unwrap();
    assert_eq!(stored.look().unwrap(), FileState::Missing);
    assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Recreated);
    assert_eq!(
        stored.write(b"newer", &no_watch).unwrap(),
        Written::Replaced
    );
}

/// The original saves this way. Between its two steps the file is missing.
#[test]
fn a_file_that_is_being_replaced_is_waited_for() {
    let (folder, path, mut stored) = example();
    let looks = RefCell::new(Vec::new());
    let watch = |step| {
        if step == Step::Compare {
            let mut looks = looks.borrow_mut();
            match looks.len() {
                0 => fs::remove_file(&path)?,
                1 => fs::write(&path, FOREIGN)?,
                _ => {}
            }
            looks.push(Instant::now());
        }
        Ok(())
    };
    let written = stored.write(b"new", &watch).unwrap();
    let looks = looks.into_inner();
    assert!(looks[1] - looks[0] >= Duration::from_millis(200));
    assert_eq!(written, Written::Beside(folder.path().join(BESIDE)));
    assert_eq!(fs::read(&path).unwrap(), FOREIGN);
}

/// A medium that does not keep what is written to it.
#[test]
fn a_file_that_cannot_be_read_back_replaces_nothing() {
    let damages: [Change; 3] = [
        |path| {
            let mut content = fs::read(path).unwrap();
            let last = content.len() - 1;
            content[last] ^= 1;
            fs::write(path, content).unwrap();
        },
        |path| {
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_len(1000).unwrap();
        },
        |path| {
            let mut file = fs::File::options().append(true).open(path).unwrap();
            file.write_all(&[0]).unwrap();
        },
    ];
    let new = new_content();
    for damage in damages {
        let (folder, path, mut stored) = example();
        let watch = |step| {
            if step == Step::ReadBack {
                let names = folder.names();
                let other = names.iter().find(|name| *name != NAME).unwrap();
                damage(&folder.path().join(other));
            }
            Ok(())
        };
        let error = stored.write(&new, &watch).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        assert_eq!(folder.names(), [NAME]);
    }
}

#[test]
fn a_new_file_never_replaces_another_one() {
    let new = new_content();
    for number in 0..STEPS.len() - 2 {
        let folder = TestFolder::new();
        let path = folder.path().join(NAME);
        let watch = at(number, || fs::write(&path, FOREIGN));
        let error = create_new(&path, &new, &watch).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "step {number}");
        assert_eq!(fs::read(&path).unwrap(), FOREIGN);
        assert_eq!(folder.names(), [NAME]);
    }
}

#[test]
fn only_one_of_many_creates_a_file() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    let created: Vec<Vec<u8>> = thread::scope(|scope| {
        let threads: Vec<_> = (0..16_u8)
            .map(|number| {
                let path = &path;
                scope.spawn(move || {
                    let content = vec![number; 10_000];
                    create_new(path, &content, &no_watch).ok().map(|()| content)
                })
            })
            .collect();
        let results = threads.into_iter().map(|thread| thread.join().unwrap());
        results.flatten().collect()
    });
    assert_eq!(created.len(), 1);
    assert_eq!(fs::read(&path).unwrap(), created[0]);
    assert_eq!(folder.names(), [NAME]);
}

#[test]
fn a_folder_that_is_gone_is_an_error() {
    let (folder, path, mut stored) = example();
    let moved = folder.path().with_extension("moved");
    fs::rename(folder.path(), &moved).unwrap();
    assert_eq!(stored.look().unwrap_err().kind(), io::ErrorKind::NotFound);
    let error = stored.write(b"new", &no_watch).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!folder.path().exists());
    fs::rename(&moved, folder.path()).unwrap();
    assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Replaced);
    assert_eq!(fs::read(&path).unwrap(), b"new");
}

/// The folder where a drive appears is there without the drive as well.
#[test]
fn a_file_is_not_written_beside_its_drive() {
    let (folder, path, mut stored) = example();
    stored.move_to_another_device();
    fs::remove_file(&path).unwrap();
    assert_eq!(stored.look().unwrap_err().kind(), io::ErrorKind::NotFound);
    let error = stored.write(b"new", &no_watch).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(folder.names().is_empty());
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn a_folder_without_the_right_to_write_is_an_error() {
        let (folder, path, mut stored) = example();
        set_mode(folder.path(), 0o555);
        if fs::write(folder.path().join("probe"), "").is_ok() {
            // The administrator may do everything.
            return set_mode(folder.path(), 0o755);
        }
        let new = folder.path().join("new.kdbx");
        for error in [
            stored.write(b"new", &no_watch).unwrap_err(),
            create_new(&new, b"new", &no_watch).unwrap_err(),
            export(&new, b"new", &no_watch).unwrap_err(),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(Error::write(&error).code(), "write-not-allowed");
        }
        assert_eq!(folder.names(), [NAME]);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        set_mode(folder.path(), 0o755);
        assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Replaced);
    }

    /// The folder would allow to replace it, but somebody has protected it.
    #[test]
    fn a_protected_file_is_not_replaced() {
        let (folder, path, mut stored) = example();
        set_mode(&path, 0o444);
        if fs::File::options().write(true).open(&path).is_ok() {
            return;
        }
        let error = stored.write(b"new", &no_watch).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(Error::write(&error), Error::WriteProtected);
        // One that cannot even be read is no folder either.
        set_mode(&path, 0o000);
        let error = export(&path, b"new", &no_watch).unwrap_err();
        assert_eq!(Error::write(&error), Error::WriteProtected);
        set_mode(&path, 0o444);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        assert_eq!(folder.names(), [NAME]);
    }

    #[test]
    fn rights_stay_and_new_files_are_private() {
        let (folder, path, mut stored) = example();
        for rights in [0o600, 0o640, 0o644, 0o664] {
            set_mode(&path, rights);
            let watch = |step| {
                // Nobody else can open it before it has its rights.
                if matches!(step, Step::Write | Step::Rights) {
                    let names = folder.names();
                    let other = names.iter().find(|name| *name != NAME).unwrap();
                    assert_eq!(mode(&folder.path().join(other)), 0o600);
                }
                Ok(())
            };
            assert_eq!(stored.write(b"new", &watch).unwrap(), Written::Replaced);
            assert_eq!(mode(&path), rights);
        }
        let new = folder.path().join("new.kdbx");
        create_new(&new, b"new", &no_watch).unwrap();
        assert_eq!(mode(&new), 0o600);
        // A file beside another one is as open as that one.
        set_mode(&path, 0o640);
        fs::write(&path, FOREIGN).unwrap();
        let written = stored.write(b"new", &no_watch).unwrap();
        assert_eq!(written, Written::Beside(folder.path().join(BESIDE)));
        assert_eq!(mode(&folder.path().join(BESIDE)), 0o640);
    }

    #[test]
    fn a_link_stays_a_link() {
        let (folder, path, _) = example();
        let elsewhere = folder.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let real = fs::canonicalize(folder.path()).unwrap();
        let link = elsewhere.join("link.kdbx");
        symlink(format!("../{NAME}"), &link).unwrap();
        let mut stored = read(&link);
        assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Replaced);
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("..").join(NAME));
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(folder.names(), ["elsewhere", NAME]);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);

        // It is the file that has to be there, not the link.
        fs::remove_file(&path).unwrap();
        assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Recreated);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

        // A second file lies beside the first one.
        fs::write(&path, FOREIGN).unwrap();
        let written = stored.write(b"newer", &no_watch).unwrap();
        assert_eq!(written, Written::Beside(real.join(BESIDE)));

        // A new file does not take the place of a link that leads nowhere.
        let nowhere = folder.path().join("nowhere.kdbx");
        symlink("missing", &nowhere).unwrap();
        let error = create_new(&nowhere, b"new", &no_watch).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn an_export_goes_where_a_link_leads() {
        let (folder, path, _) = example();
        set_mode(&path, 0o640);
        let link = folder.path().join("link");
        symlink(NAME, &link).unwrap();
        export(&link, b"new", &no_watch).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new(NAME));
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(mode(&path), 0o640);
        fs::remove_file(&path).unwrap();
        export(&link, b"newer", &no_watch).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"newer");
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn what_is_no_file_is_not_read() {
        let folder = TestFolder::new();
        let error = StoredFile::read(folder.path(), LIMIT).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::IsADirectory);
        let error = StoredFile::read(Path::new("/dev/zero"), LIMIT).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn a_file_above_the_limit_is_not_read_to_its_end() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    let file = fs::File::create(&path).unwrap();
    // Windows wants to have the space for it, although nothing is written.
    file.set_len(1 << 30).unwrap();
    let (content, _) = StoredFile::read(&path, 1000).unwrap();
    assert_eq!(content.len(), 1001);
}

/// What another program leaves half written is read again.
#[test]
fn a_file_that_is_being_written_is_read_when_it_is_complete() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    fs::write(&path, "one").unwrap();
    let file = fs::File::options().append(true).open(&path).unwrap();
    let pieces = RefCell::new(["two", "three"].into_iter());
    let write = || {
        if let Some(piece) = pieces.borrow_mut().next() {
            (&file).write_all(piece.as_bytes()).unwrap();
        }
    };
    let (read, stored) = StoredFile::read_while(&path, LIMIT, &write).unwrap();
    assert_eq!(read, b"onetwothree");
    assert_eq!(stored.look().unwrap(), FileState::Unchanged);
}

/// A file that never comes to rest, such as a log, does not hold the program
/// up for ever.
#[test]
fn a_file_that_is_always_written_is_read_as_it_is() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    fs::write(&path, "").unwrap();
    let write = || {
        let mut content = fs::read(&path).unwrap();
        content.push(b'+');
        fs::write(&path, content).unwrap();
    };
    let (read, stored) = StoredFile::read_while(&path, LIMIT, &write).unwrap();
    assert_eq!(read, b"++++");
    assert_eq!(stored.look().unwrap(), FileState::Changed);
}

#[test]
fn damaged_files_are_kept_one_beside_the_other() {
    let folder = TestFolder::new();
    let path = folder.path().join("config.json");
    for number in 1..=3 {
        fs::write(&path, format!("damaged {number}")).unwrap();
        let kept = super::move_aside(&path).unwrap();
        let name = format!("config.damaged-{number}.json");
        assert_eq!(kept, folder.path().join(name));
        assert!(!path.exists());
        assert_eq!(
            fs::read(kept).unwrap(),
            format!("damaged {number}").as_bytes()
        );
    }
}

/// The time of a leftover is the one of its last piece.
#[test]
fn leftovers_say_when_they_were_written() {
    let (folder, path, _) = example();
    let before = SystemTime::now() - Duration::from_secs(2);
    let name = super::names::temporary_name(&path).unwrap();
    fs::write(folder.path().join(name), "something").unwrap();
    let left = leftovers(&path);
    assert!(left[0].modified.is_some_and(|time| time > before));
}
