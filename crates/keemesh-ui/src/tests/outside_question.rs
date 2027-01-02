//! The sync has asked the user something, and meanwhile another program changes the local
//! file (DB-09, SYNC-29). Whatever becomes of the question, both files get everything.

use std::{fs, path::PathBuf};

use super::{
    bench::{Bench, LONG, open_on_shelf},
    central::{AFTER_A_SAVE, create_central, state},
    sample,
};
use crate::generated::{Command, Page, Question};

/// The central file is gone, and the question what to do is open.
fn asked() -> (Bench, PathBuf, PathBuf) {
    let (bench, local) = open_on_shelf(Vec::new());
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    create_central(&bench, &central);
    bench.press("Done");
    fs::remove_file(&central).unwrap();
    bench.add_entry("Own");
    bench.wait(AFTER_A_SAVE);
    ask(&bench);
    (bench, local, central)
}

fn ask(bench: &Bench) {
    assert_eq!(state(bench), "target-missing");
    bench.run(Command::DatabaseSettings);
    bench.press("Create it again…");
    assert_eq!(bench.question(), Question::CreateCentralAgain);
}

fn agree(bench: &Bench) {
    bench.press_on_top("Create it again");
    bench.settle();
    assert_eq!(state(bench), "synced");
}

fn have_all(files: [&PathBuf; 2]) {
    for file in files {
        let mut titles = sample::titles_in(file);
        titles.sort();
        assert_eq!(titles, ["From outside", "Own"]);
        // Nothing lies beside it.
        let folder = fs::read_dir(file.parent().unwrap()).unwrap();
        assert_eq!(folder.count(), 1);
    }
}

#[test]
fn an_answer_sends_what_another_program_has_written_meanwhile() {
    let (bench, local, central) = asked();
    sample::add_outside(&local, "From outside");
    agree(&bench);
    have_all([&local, &central]);
}

/// Nobody answers, and the database is locked.
#[test]
fn a_question_that_a_lock_takes_away_comes_again() {
    let (bench, local, central) = asked();
    sample::add_outside(&local, "From outside");
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(!central.exists());
    bench.unlock();
    bench.wait(AFTER_A_SAVE);
    ask(&bench);
    agree(&bench);
    have_all([&local, &central]);
}
