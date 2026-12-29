//! The user goes on working while a sync runs (SYNC-25), or ends it.

use std::sync::Mutex;

use keemesh_core::crypto::Control;

use super::*;
use crate::{Error, SessionState, storage::Step};

/// The number of visits of a sync that merges and saves.
fn visits(family: &Family) -> usize {
    let (mut one, _) = with_news(family, "count");
    let mut count = 0;
    one.sync_while(|_, _| count += 1);
    count
}

/// A device with a change of its own, and a target with one of another device.
fn with_news(family: &Family, name: &str) -> (Device, PathBuf) {
    let target = format!("target of {name}");
    fs::create_dir(family.folder.path().join(&target)).unwrap();
    let mut other = family.device(&format!("other of {name}"), &[&target]);
    other.enter("elsewhere");
    other.sync_well();
    let mut one = family.device(name, &[&target]);
    one.enter("here");
    (one, family.target(&target))
}

#[test]
fn a_change_at_any_moment_is_kept() {
    let family = Family::new();
    let count = visits(&family);
    assert!(count >= 6);
    for moment in 0..count {
        let (mut one, target) = with_news(&family, &format!("{moment}"));
        let result = one.sync_while(|session, number| {
            if number == moment {
                add(session, "in between");
            }
        });
        assert_eq!(codes(&result.unwrap()), ["synced"], "{moment}");
        let expected = ["elsewhere", "here", "in between"];
        assert_eq!(one.titles(), expected, "{moment}");
        // It is in the file, or it still counts as not saved.
        let is_in_file = titles_in(&one.path).len() == 3;
        assert_eq!(one.session.is_saved(), is_in_file, "{moment}");
        one.save();
        one.sync_well();
        assert_eq!(sorted_titles_in(&target), expected, "{moment}");
    }
}

/// A merge that never finds the state for which it was calculated is done in the
/// end while the user waits.
#[test]
fn a_change_before_every_visit_does_not_stop_a_sync() {
    let family = Family::new();
    let (mut one, target) = with_news(&family, "busy");
    let mut added = 0;
    let result = one.sync_while(|session, number| {
        added += 1;
        add(session, &format!("{number}"));
    });
    assert_eq!(codes(&result.unwrap()), ["synced"]);
    assert_eq!(one.titles().len(), added + 2);
    one.save();
    one.sync_well();
    assert_eq!(titles_in(&target).len(), added + 2);
}

/// Saves of the user run beside those of the sync.
#[test]
fn a_save_at_any_moment_does_no_harm() {
    let family = Family::new();
    for moment in 0..visits(&family) {
        let (mut one, target) = with_news(&family, &format!("{moment}"));
        let config = &mut one.config.clone();
        let result = one.sync_while(|session, number| {
            if number == moment {
                add(session, "in between");
                let job = session.save_job().unwrap().unwrap();
                let report = session.saved(job.run().unwrap());
                assert_eq!(report, crate::SaveReport::Done);
                config.note_saves(session, SystemTime::now());
            }
        });
        assert_eq!(codes(&result.unwrap()), ["synced"], "{moment}");
        assert!(one.session.is_saved(), "{moment}");
        let expected = ["elsewhere", "here", "in between"];
        assert_eq!(sorted_titles_in(&one.path), expected, "{moment}");
        // The journal carries on what the sync has found out: the locked
        // database can be sent.
        one.session.lock().unwrap();
        one.catch_up();
        assert_eq!(sorted_titles_in(&target), expected, "{moment}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Lock,
    Discard,
    Hide,
    Cancel,
    Reopen,
}

/// The sync ends, and everything is as if it had not happened yet or as if it had.
#[test]
fn a_sync_can_end_at_any_visit() {
    let family = Family::new();
    let count = visits(&family);
    let ends = [End::Lock, End::Discard, End::Hide, End::Cancel, End::Reopen];
    for end in ends {
        for moment in 0..count {
            let (mut one, target) = with_news(&family, &format!("{end:?} {moment}"));
            let mut state = SessionState::Open;
            let result = one.sync_while(|session, number| {
                if number != moment {
                    assert!(number < moment, "no visit after the end");
                    return;
                }
                match end {
                    End::Lock => {
                        if session.lock().is_err() {
                            // What was merged is not saved yet.
                            session.discard();
                        }
                    }
                    End::Discard => session.discard(),
                    End::Hide => session.hide(),
                    End::Cancel => session.cancel_sync(),
                    End::Reopen => {
                        session.discard();
                        assert!(session.unlocked(crate::testing::unlock(session)));
                    }
                }
                state = session.state();
            });
            let what = format!("{end:?} {moment}");
            let result_counts = end == End::Cancel;
            assert_eq!(result.is_some(), result_counts, "{what}");
            if let Some(result) = result {
                assert_eq!(result.problem, None, "{what}");
                assert_eq!(codes(&result), ["cancelled"], "{what}");
                assert_eq!(result.follow_up(), FollowUp::Nothing);
            }
            assert!(!one.session.is_syncing());
            assert_eq!(one.session.state(), state, "{what}");
            assert!(sorted_titles_in(&one.path).contains(&"here".to_owned()));
            assert!(sorted_titles_in(&target).contains(&"elsewhere".to_owned()));
            // The next one comes to the goal.
            if one.session.state() == SessionState::Hidden {
                let job = one.session.save_job().unwrap().unwrap();
                one.session.saved(job.run().unwrap());
            }
            if one.session.state() == SessionState::Locked {
                one.unlock();
            }
            one.sync_well();
            assert_eq!(one.titles(), ["elsewhere", "here"], "{what}");
            assert_eq!(sorted_titles_in(&target), ["elsewhere", "here"], "{what}");
        }
    }
}

/// Until its new file takes the place of the old one, a cancelled save leaves
/// the working copy as it was.
#[test]
fn a_cancelled_sync_stops_saving() {
    let family = Family::new();
    let mut moment = 0;
    loop {
        let (mut one, target) = with_news(&family, &format!("{moment}"));
        add(&mut one.session, "not saved");
        let before = [&one.path, &target].map(|file| fs::read(file).unwrap());
        let request = one.request();
        let mut job = one.session.sync_job(request).unwrap().unwrap();
        let control = Arc::clone(&job.control);
        let steps = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&steps);
        job.watch = Arc::new(move |step| {
            let mut seen = seen.lock().unwrap();
            if seen.len() == moment {
                control.cancel();
            }
            seen.push(step);
            Ok(())
        });
        let result = one.run(job, |_, _| {}).unwrap();
        assert_eq!(codes(&result), ["cancelled"], "{moment}");
        assert_eq!(fs::read(&target).unwrap(), before[1], "{moment}");
        assert!(!one.session.is_saved());
        let steps = steps.lock().unwrap();
        if steps[moment] == Step::Rename {
            assert!(moment >= 2, "{steps:?}");
            assert_eq!(sorted_titles_in(&one.path), ["here", "not saved"]);
            break;
        }
        assert_eq!(steps.len(), moment + 1, "{steps:?}");
        assert_eq!(fs::read(&one.path).unwrap(), before[0], "{moment}");
        moment += 1;
    }
}

#[test]
fn only_one_sync_runs_at_a_time() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let request = one.request();
    let mut others = 0;
    let mut request = Some(request);
    one.sync_while(|session, _| {
        if let Some(request) = request.take() {
            assert!(session.is_syncing());
            assert!(session.sync_job(request).unwrap().is_none());
            assert!(
                session
                    .catch_up_job(Vec::new(), Arc::new(NoRules), testing::no_sign_ins())
                    .is_none()
            );
            others += 1;
        }
    });
    assert_eq!(others, 1);
    assert!(!one.session.is_syncing());
}

#[test]
fn a_visit_of_an_earlier_sync_is_dropped() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut kept = Vec::new();
    let job = one.session.sync_job(one.request()).unwrap().unwrap();
    let control = Arc::clone(&job.control);
    let (sender, visits) = mpsc::channel();
    let running = thread::spawn(move || job.run(&Owner(sender)));
    kept.push(visits.recv().unwrap());
    one.session.lock().unwrap();
    assert!(control.is_cancelled());
    one.unlock();
    one.enter("here");
    // It belongs to the opening before.
    assert!(!one.session.receive(kept.pop().unwrap()));
    let done = running.join().unwrap();
    assert!(one.session.synced(done).is_none());
    one.sync_well();
}

/// Otherwise the content of one database would get into the file of the other.
#[test]
fn a_visit_for_another_database_is_dropped() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut two = family.device("second", &["two"]);
    add(&mut one.session, "only here");
    two.enter("only there");
    let before = fs::read(&one.path).unwrap();
    let request = two.request();
    let _running = two.session.sync_job(request).unwrap().unwrap();
    let job = one.session.sync_job(one.request()).unwrap().unwrap();
    let (sender, visits) = mpsc::channel();
    let running = thread::spawn(move || job.run(&Owner(sender)));
    for visit in visits {
        assert!(!two.session.receive(visit));
    }
    let result = one.session.synced(running.join().unwrap()).unwrap();
    assert_eq!(codes(&result), ["cancelled"]);
    assert_eq!(two.titles(), ["only there"]);
    assert_eq!(fs::read(&one.path).unwrap(), before);
    assert!(!family.target("one").exists());
}

#[test]
fn a_locked_or_hidden_database_is_not_synced() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    add(&mut one.session, "here");
    one.session.hide();
    let request = one.request();
    let refused = one.session.sync_job(request).unwrap_err();
    assert_eq!(refused, Error::Locked);
    one.session.discard();
    let request = one.request();
    let refused = one.session.sync_job(request).unwrap_err();
    assert_eq!(refused, Error::Locked);
}

/// The user interface shows the content anew only if it is another one.
#[test]
fn a_visit_says_whether_the_content_has_changed() {
    let family = Family::new();
    let (mut one, _) = with_news(&family, "first");
    let request = one.request();
    let job = one.session.sync_job(request).unwrap().unwrap();
    let clock = one.clock.clone();
    let (sender, visits) = mpsc::channel();
    let running = thread::spawn(move || {
        breaks::set_clock(clock);
        job.run(&Owner(sender))
    });
    let mut changes = 0;
    for visit in visits {
        let before = one.titles();
        let has_changed = one.session.receive(visit);
        assert_eq!(has_changed, before != one.titles());
        changes += u32::from(has_changed);
    }
    assert_eq!(changes, 1);
    assert!(one.session.synced(running.join().unwrap()).is_some());
}
