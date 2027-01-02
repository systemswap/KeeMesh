//! Another program changes the file of an open database (DB-09). Whatever the
//! order is, nothing of either side is lost.

mod beside;
mod keys;
mod late;
mod rest;

#[cfg(not(windows))]
use std::thread;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    fs, io,
};

use keemesh_core::{crypto::NoControl, edit, kdbx::Settings as FileSettings};
use keemesh_platform::testing::TestFolder;

use super::*;
use crate::{
    FileState,
    storage::Step,
    testing::{
        PASSWORD, add, adding, create, credentials, open, save_with_other_program,
        save_with_other_settings, sorted_titles_in, titles, titles_in, unlock,
    },
};

const NEWS: SaveReport = SaveReport::Merged { has_news: true };
const NO_NEWS: SaveReport = SaveReport::Merged { has_news: false };

/// A folder with an open database.
fn example() -> (TestFolder, PathBuf, Session) {
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    let session = open(&path);
    (folder, path, session)
}

fn job(session: &Session) -> SaveJob {
    session.save_job().unwrap().expect("something to save")
}

fn save(session: &mut Session) -> SaveReport {
    let saved = job(session).run().unwrap();
    session.saved(saved)
}

/// What the program does until the file has everything.
fn save_all(session: &mut Session) -> Vec<SaveReport> {
    let mut reports = Vec::new();
    while !session.is_saved() {
        reports.push(save(session));
    }
    reports
}

fn take_in(session: &mut Session) -> Option<SaveReport> {
    let taken = session.take_in_job().unwrap().run().unwrap();
    taken.map(|taken| session.saved(taken))
}

/// Another program adds an entry.
fn add_outside(path: &Path, title: &str) {
    save_with_other_program(path, PASSWORD, adding(title));
}

fn own_titles(session: &Session) -> Vec<String> {
    let mut titles = titles(&session.open.as_ref().unwrap().content.database);
    titles.sort();
    titles
}

#[test]
fn two_programs_lose_nothing() {
    let (folder, path, mut session) = example();
    let mut other = open(&path);
    add(&mut other, "Foreign");
    assert_eq!(save(&mut other), SaveReport::Done);
    let look = |session: &Session| session.look_job().unwrap().run().unwrap();
    assert_eq!(look(&session), FileState::Changed);

    add(&mut session, "Own");
    let foreign = fs::read(&path).unwrap();
    assert_eq!(save(&mut session), NEWS);
    // In memory first. The file still has what the other program has written.
    assert_eq!(own_titles(&session), ["Foreign", "Own"]);
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert!(!session.is_saved());
    assert_eq!(session.lock(), Err(Error::NotSaved));

    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
    assert_eq!(session.path(), path);
    assert_eq!(session.original_path(), None);
    assert_eq!(look(&session), FileState::Unchanged);

    // And back to the other one.
    add(&mut other, "More");
    assert_eq!(save_all(&mut other), [NEWS, SaveReport::Done]);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "More", "Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// The user comes back to the window and has changed nothing.
#[test]
fn what_another_program_has_written_comes_in_without_a_save() {
    let (_folder, path, mut session) = example();
    assert_eq!(take_in(&mut session), None);
    add_outside(&path, "Foreign");
    let foreign = fs::read(&path).unwrap();
    assert_eq!(take_in(&mut session), Some(NEWS));
    assert_eq!(own_titles(&session), ["Foreign"]);
    // The file has everything, and it stays as it is.
    assert!(session.is_saved() && session.save_job().unwrap().is_none());
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert_eq!(take_in(&mut session), None);
    // From now on it is the known one.
    add(&mut session, "Own");
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
}

/// Changes that wait for the user to save them go on waiting.
#[test]
fn changes_that_are_not_saved_stay_so() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let foreign = fs::read(&path).unwrap();
    assert_eq!(take_in(&mut session), Some(NEWS));
    assert_eq!(own_titles(&session), ["Foreign", "Own"]);
    assert!(!session.is_saved());
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
}

/// A program that has saved without a change, with a new salt as all of them do.
#[test]
fn a_file_without_news_is_no_message() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Own");
    save(&mut session);
    save_with_other_program(&path, PASSWORD, |_, _| {});
    assert_eq!(take_in(&mut session), Some(NO_NEWS));
    assert!(session.is_saved());
    save_with_other_program(&path, PASSWORD, |_, _| {});
    add(&mut session, "More");
    assert_eq!(save_all(&mut session), [NO_NEWS, SaveReport::Done]);
    assert_eq!(sorted_titles_in(&path), ["More", "Own"]);
}

/// Somebody has put back an older file.
#[test]
fn what_an_older_file_lacks_is_written_again() {
    let (_folder, path, mut session) = example();
    add(&mut session, "First");
    save(&mut session);
    let old = fs::read(&path).unwrap();
    add(&mut session, "Second");
    save(&mut session);
    fs::write(&path, old).unwrap();
    assert_eq!(take_in(&mut session), Some(NO_NEWS));
    assert!(!session.is_saved());
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(sorted_titles_in(&path), ["First", "Second"]);
}

/// The result comes back to a database that the user has changed since.
#[test]
fn a_change_while_the_file_is_merged_is_kept() {
    let (_folder, path, mut session) = example();
    add_outside(&path, "Foreign");
    add(&mut session, "First");
    let running = job(&session);
    add(&mut session, "Second");
    let saved = running.run().unwrap();
    assert_eq!(session.saved(saved), NEWS);
    assert_eq!(own_titles(&session), ["First", "Foreign", "Second"]);
    assert_eq!(save_all(&mut session), [SaveReport::Done]);
    assert_eq!(sorted_titles_in(&path), ["First", "Foreign", "Second"]);
}

/// They were begun before the merge, and lack what came in with it.
#[test]
fn an_earlier_save_does_not_take_the_place_of_the_merged_state() {
    let (_folder, path, mut session) = example();
    let old = fs::read(&path).unwrap();
    for is_older_file in [false, true] {
        add(&mut session, &format!("First {is_older_file}"));
        let early = job(&session);
        let finder = job(&session);
        add(&mut session, &format!("Second {is_older_file}"));
        let late = job(&session);
        if is_older_file {
            fs::write(&path, &old).unwrap();
        } else {
            add_outside(&path, "Foreign");
        }
        session.saved(finder.run().unwrap());
        let in_file = fs::read(&path).unwrap();
        for job in [early, late] {
            let saved = job.run().unwrap();
            assert_eq!(session.saved(saved), SaveReport::Done);
            assert!(!session.is_saved());
            assert_eq!(fs::read(&path).unwrap(), in_file);
        }
        assert_eq!(save_all(&mut session), [SaveReport::Done]);
        assert_eq!(sorted_titles_in(&path), own_titles(&session));
    }
    assert_eq!(own_titles(&session).len(), 5);
}

/// Two jobs have found the same file. The second result brings nothing new.
#[test]
fn two_results_for_the_same_file_are_harmless() {
    let (_folder, path, mut session) = example();
    add_outside(&path, "Foreign");
    add(&mut session, "Own");
    let results = [(); 2].map(|()| job(&session).run().unwrap());
    let reports = results.map(|result| session.saved(result));
    assert_eq!(reports, [NEWS, NO_NEWS]);
    save_all(&mut session);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
}

/// At every step of both saves, the other program writes once more.
#[test]
fn another_program_that_writes_all_the_time_loses_nothing() {
    let steps = [
        Step::Create,
        Step::Write,
        Step::Rights,
        Step::Flush,
        Step::ReadBack,
        Step::Compare,
        Step::Look,
        Step::FlushFolder,
    ];
    for step in steps {
        let (folder, path, mut session) = example();
        add_outside(&path, "First");
        add(&mut session, "Own");
        let number = Cell::new(0);
        while !session.is_saved() {
            let watch = |current| {
                if current == step && number.get() < 3 {
                    number.set(number.get() + 1);
                    add_outside(&path, &format!("Foreign {}", number.get()));
                }
                Ok(())
            };
            let saved = job(&session).run_with(&watch).unwrap();
            session.saved(saved);
        }
        // What came after the last look comes in with the next one.
        take_in(&mut session);
        save_all(&mut session);
        let mut expected: Vec<String> = (1..=number.get())
            .map(|number| format!("Foreign {number}"))
            .collect();
        expected.extend(["First".to_owned(), "Own".to_owned()]);
        expected.sort();
        assert!(number.get() > 0, "{step:?}");
        assert_eq!(sorted_titles_in(&path), expected, "{step:?}");
        assert_eq!(own_titles(&session), expected, "{step:?}");
        assert_eq!(folder.names(), ["example.kdbx"], "{step:?}");
    }
}

/// The medium is full at any moment, before or after the merge.
#[test]
fn an_error_at_any_step_keeps_both_sides() {
    let steps = Cell::new(0);
    for number in 0.. {
        let (folder, path, mut session) = example();
        add_outside(&path, "Foreign");
        add(&mut session, "Own");
        steps.set(0);
        let mut has_failed = false;
        while !session.is_saved() {
            let fail = |_| {
                steps.set(steps.get() + 1);
                if steps.get() == number + 1 {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                Ok(())
            };
            match job(&session).run_with(&fail) {
                Ok(saved) => {
                    session.saved(saved);
                }
                Err(error) => {
                    has_failed = true;
                    assert_eq!(error, Error::Write(io::ErrorKind::StorageFull));
                    let titles = sorted_titles_in(&path);
                    assert!(titles.contains(&"Foreign".to_owned()), "{titles:?}");
                }
            }
        }
        assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"], "step {number}");
        assert_eq!(folder.names(), ["example.kdbx"], "step {number}");
        if !has_failed {
            break;
        }
    }
    assert!(steps.get() >= 15);
}

/// Some programs write into the file itself.
#[test]
fn half_a_file_is_read_again() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let whole = fs::read(&path).unwrap();
    for length in [0, 7, 60, whole.len() / 2, whole.len() - 1] {
        fs::write(&path, &whole[..length]).unwrap();
        let looks = Cell::new(0);
        let complete = |step| {
            if step == Step::Look {
                looks.set(looks.get() + 1);
                if looks.get() == 2 {
                    fs::write(&path, &whole)?;
                }
            }
            Ok(())
        };
        let saved = job(&session).run_with(&complete).unwrap();
        assert!(saved.foreign.is_some(), "{length}");
        assert_eq!(looks.get(), 2, "{length}");
    }
    let saved = job(&session).run().unwrap();
    session.saved(saved);
    save_all(&mut session);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// The file is gone when the save looks what the other program has written.
#[test]
fn a_file_that_goes_away_meanwhile_is_written_anew() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let remove = |step| match step {
        Step::Look => fs::remove_file(&path),
        _ => Ok(()),
    };
    let saved = job(&session).run_with(&remove).unwrap();
    assert_eq!(session.saved(saved), SaveReport::Recreated);
    assert_eq!(titles_in(&path), ["Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// The other program takes its change back.
#[test]
fn a_file_that_is_the_known_one_again_is_replaced() {
    let (folder, path, mut session) = example();
    let known = fs::read(&path).unwrap();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let restore = |step| match step {
        Step::Look => fs::write(&path, &known),
        _ => Ok(()),
    };
    let saved = job(&session).run_with(&restore).unwrap();
    assert_eq!(session.saved(saved), SaveReport::Done);
    assert_eq!(titles_in(&path), ["Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// Nobody is there: the database is locked as soon as its file has both.
#[test]
fn a_hidden_database_is_merged_before_it_is_locked() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    session.hide();
    assert_eq!(session.state(), SessionState::Hidden);
    assert!(session.take_in_job().is_none());
    assert_eq!(save(&mut session), NEWS);
    assert_eq!(session.state(), SessionState::Hidden);
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(session.state(), SessionState::Locked);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// It is hidden while the file is merged, and the other program had it all.
#[test]
fn a_hidden_database_is_locked_if_the_file_has_everything() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Own");
    let copy = path.with_file_name("copy.kdbx");
    session.copy_job(copy.clone()).unwrap().run().unwrap();
    add_outside(&copy, "Foreign");
    fs::rename(&copy, &path).unwrap();
    let running = job(&session);
    session.hide();
    assert_eq!(session.saved(running.run().unwrap()), NEWS);
    assert_eq!(session.state(), SessionState::Locked);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
}

/// The look was begun before the lock.
#[test]
fn a_result_for_a_locked_database_is_dropped() {
    let (_folder, path, mut session) = example();
    add_outside(&path, "Foreign");
    let looking = session.take_in_job().unwrap();
    session.lock().unwrap();
    let taken = looking.run().unwrap().unwrap();
    assert_eq!(session.saved(taken), NO_NEWS);
    assert_eq!(session.state(), SessionState::Locked);
    assert!(session.is_saved());
    assert!(session.unlocked(unlock(&session)));
    assert_eq!(own_titles(&session), ["Foreign"]);
}

#[test]
fn a_merge_stops_when_the_changes_are_discarded() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let job = job(&session);
    let foreign = fs::read(&path).unwrap();
    let session = RefCell::new(session);
    let discard = |step| {
        if step == Step::Look {
            session.borrow_mut().discard();
        }
        Ok(())
    };
    assert_eq!(job.run_with(&discard).unwrap_err(), Error::Discarded);
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// An entry that both have changed keeps the version that did not win.
#[test]
fn an_entry_that_both_have_changed_keeps_both_versions() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Shared");
    save(&mut session);
    let rename = |title: &'static str, later: i64| {
        move |database: &mut Database, _| {
            let mut version = database.root.entries[0].current.clone();
            let uuid = version.uuid;
            version.set_field("Title", title.into(), false);
            let now = Time::from_seconds(Time::now().seconds() + later);
            edit::change_entry(database, uuid, version, now)
        }
    };
    session.change(rename("Own", 10)).unwrap();
    save_with_other_program(&path, PASSWORD, |database, now| {
        rename("Foreign", 20)(database, now).unwrap();
    });
    save_all(&mut session);
    let session = open(&path);
    let entry = &session.database().unwrap().root.entries[0];
    assert_eq!(entry.current.title(), "Foreign");
    let earlier = entry.earlier_versions().iter();
    let earlier: Vec<_> = earlier.map(|version| version.title().to_owned()).collect();
    assert!(earlier.contains(&"Own".to_owned()), "{earlier:?}");
}

/// Several programs on several computers, each at its own pace. The claim that a save of
/// this program has on the file keeps the last moment before the renaming free. Windows
/// has no such claim, because it would refuse everybody the reading: there, two saves of
/// the same moment can still meet in that gap.
#[cfg(not(windows))]
#[test]
fn many_programs_at_once_lose_nothing() {
    const PROGRAMS: usize = 4;
    const ENTRIES: usize = 6;
    let (folder, path, session) = example();
    drop(session);
    thread::scope(|scope| {
        for program in 0..PROGRAMS {
            let path = path.clone();
            scope.spawn(move || {
                let mut session = open(&path);
                for entry in 0..ENTRIES {
                    add(&mut session, &format!("Entry {program} {entry}"));
                    save_all(&mut session);
                }
            });
        }
    });
    // Whoever has found a new file too often has gone on beside it.
    let names = folder.names();
    let found: BTreeSet<String> = names
        .iter()
        .flat_map(|name| titles_in(&folder.path().join(name)))
        .collect();
    assert_eq!(found.len(), PROGRAMS * ENTRIES, "{names:?}");
}
