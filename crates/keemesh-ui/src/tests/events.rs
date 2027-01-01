//! What the system announces: the screen is locked, the computer goes to
//! standby, the session ends (SEC-02, SEC-03).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use keemesh_platform::{Delay, SystemEvent, SystemNews};
use slint::ComponentHandle;

use super::{
    bench::{Bench, open_on_shelf},
    sample,
    trouble::says_rescued,
};
use crate::generated::{Command, Page, Preferences, Question, Shell, Unlock};

/// What was in the file when the system was allowed to go on.
type AtRelease = Arc<Mutex<Option<Vec<String>>>>;

fn announce(bench: &Bench, event: SystemEvent, file: &Path) -> AtRelease {
    let at_release = AtRelease::default();
    let (note, file) = (Arc::clone(&at_release), PathBuf::from(file));
    let delay = Delay::new(move || *note.lock().unwrap() = Some(sample::titles_in(&file)));
    bench.news.send(SystemNews::Event(event, delay)).unwrap();
    at_release
}

/// Works on until the system goes on, and tells what was in the file then.
fn wait_for(bench: &Bench, at_release: &AtRelease) -> Vec<String> {
    bench.settle_until(|_| at_release.lock().unwrap().is_some());
    at_release.lock().unwrap().take().unwrap()
}

fn after(bench: &Bench, event: SystemEvent, file: &Path) -> Vec<String> {
    wait_for(bench, &announce(bench, event, file))
}

#[track_caller]
fn assert_locked(bench: &Bench) {
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(!bench.has("One"));
}

#[test]
fn every_event_locks_and_the_system_waits_for_what_is_in_the_editor() {
    let (bench, path) = open_on_shelf(Vec::new());
    let mut titles = Vec::new();
    for (event, title) in SystemEvent::ALL.into_iter().zip(["One", "2", "3", "4"]) {
        bench.press("New entry");
        bench.type_text(title);
        titles.push(title);
        assert_eq!(after(&bench, event, &path), titles, "{event:?}");
        assert_locked(&bench);
        bench.unlock();
        assert!(bench.has("One"));
    }
}

#[test]
fn a_group_and_a_question_do_not_stop_it() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.press("New entry");
    bench.type_text("One");
    bench.press("Cancel");
    assert_eq!(bench.question(), Question::LeaveEditor);
    let saved = after(&bench, SystemEvent::GoingToSleep, &path);
    assert_eq!(saved, ["One"]);
    assert_locked(&bench);
    bench.unlock();
    bench.run(Command::NewGroup);
    bench.type_text("Half a group");
    after(&bench, SystemEvent::GoingToSleep, &path);
    assert_locked(&bench);
    sample::read(&path, |database| {
        assert_eq!(database.root.groups[0].name(), "Half a group");
    });
}

#[test]
fn several_events_with_one_cause_save_once() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.press("New entry");
    bench.type_text("One");
    let events = [SystemEvent::ScreenLocked, SystemEvent::GoingToSleep];
    for at_release in events.map(|event| announce(&bench, event, &path)) {
        assert_eq!(wait_for(&bench, &at_release), ["One"]);
    }
    assert_locked(&bench);
    // Nothing is open any more, so nobody has to wait.
    assert_eq!(after(&bench, SystemEvent::SessionEnding, &path), ["One"]);
}

#[test]
fn the_user_can_switch_it_off_but_not_for_the_end_of_the_session() {
    let (bench, path) = open_on_shelf(Vec::new());
    let settings = bench.window.global::<Preferences>();
    settings.invoke_set_lock_with_screen(false);
    settings.invoke_set_save_automatically(false);
    bench.settle();
    bench.add_entry("One");
    let unwatched = SystemEvent::ALL.map(SystemNews::Unwatched);
    for news in unwatched {
        bench.news.send(news).unwrap();
    }
    for event in [
        SystemEvent::ScreenLocked,
        SystemEvent::GoingToSleep,
        SystemEvent::UserSwitched,
    ] {
        assert_eq!(after(&bench, event, &path), Vec::<String>::new());
        assert_eq!(bench.page(), Page::Main);
    }
    // What does not matter now is not mentioned.
    bench.run(Command::Preferences);
    bench.open_section("Security");
    let missed = |bench: &Bench, what: &str| {
        bench.has(&format!(
            "On this system, KeeMesh does not notice when {what}."
        ))
    };
    let sign_out = "you sign out or shut down the computer";
    assert!(missed(&bench, sign_out) && !missed(&bench, "the screen is locked"));
    settings.invoke_set_lock_with_screen(true);
    bench.settle();
    assert!(missed(&bench, sign_out) && missed(&bench, "the screen is locked"));
    settings.invoke_set_lock_with_screen(false);
    settings.invoke_close();
    bench.settle();

    // Also with changes that are saved only by hand: after this nobody asks.
    assert_eq!(after(&bench, SystemEvent::SessionEnding, &path), ["One"]);
    assert_locked(&bench);
}

#[test]
fn the_system_goes_on_when_the_changes_are_in_a_copy() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.press("New entry");
    bench.type_text("One");
    let saved = after(&bench, SystemEvent::GoingToSleep, &path);
    assert_eq!(saved, Vec::<String>::new());
    assert_locked(&bench);
    assert!(says_rescued(&bench));
    drop(blocked);
}

#[test]
fn the_system_does_not_wait_for_what_is_impossible() {
    let (bench, path) = open_on_shelf(Vec::new());
    std::fs::create_dir_all(bench.folder.path().join("data")).unwrap();
    let blocked = (bench.block_folder("shelf"), bench.block_folder("data"));
    bench.press("New entry");
    bench.type_text("One");
    after(&bench, SystemEvent::GoingToSleep, &path);
    assert_locked(&bench);
    // The user is back, and nothing is lost.
    bench.unlock();
    assert!(bench.has("One"));
    drop(blocked);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn an_event_stops_the_check_of_a_password() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.run(Command::Lock);
    bench.type_password("Master password", sample::PASSWORD);
    drop(blocked);
    let at_release = announce(&bench, SystemEvent::ScreenLocked, &path);
    // It is heard while the password is being checked.
    bench.window.global::<Unlock>().invoke_unlock();
    while bench.window.global::<Unlock>().get_busy() {
        bench.window.global::<Shell>().invoke_tick();
        bench.window.invoke_job_ended();
        if bench.page() == Page::Main {
            break;
        }
    }
    assert_eq!(wait_for(&bench, &at_release), ["One"]);
    assert_locked(&bench);
    bench.unlock();
}
