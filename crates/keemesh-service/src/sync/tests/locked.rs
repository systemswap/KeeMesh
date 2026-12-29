//! Changes of a locked database (SYNC-07), and what is remembered of targets.

use std::time::Duration;

use super::*;
use crate::config::{PENDING_AT_MOST, is_overdue};

/// A device that has saved a change after its last sync and is locked now.
fn locked(family: &Family) -> Device {
    let mut one = family.device("first", &["one"]);
    one.enter("synced");
    one.sync_well();
    one.enter("later");
    assert_eq!(one.statuses(), ["pending"]);
    one.session.lock().unwrap();
    one
}

#[test]
fn a_locked_database_can_be_sent() {
    let family = Family::new();
    let mut one = locked(&family);
    assert!(one.config.is_pending(&one.session));
    let result = one.catch_up();
    assert_eq!(codes(&result), ["synced"]);
    let target = family.target("one");
    assert_eq!(fs::read(&target).unwrap(), fs::read(&one.path).unwrap());
    assert_eq!(one.statuses(), ["synced"]);
    assert!(!one.config.is_pending(&one.session));
    // There is nothing more to do, and nobody is asked.
    assert!(one.catch_up().targets.is_empty());
    // It is as if a sync had been here.
    one.unlock();
    one.enter("last");
    one.session.lock().unwrap();
    assert_eq!(codes(&one.catch_up()), ["synced"]);
}

/// Also after another start of the program, which has only the configuration.
#[test]
fn a_database_that_was_not_open_can_be_sent() {
    let family = Family::new();
    let mut one = locked(&family);
    one.session = Session::new(one.path.clone());
    assert_eq!(codes(&one.catch_up()), ["synced"]);
    assert_eq!(one.config.pending_since(&one.path), None);
}

#[test]
fn a_change_at_the_target_needs_the_key() {
    let family = Family::new();
    let mut one = locked(&family);
    let mut two = family.device("second", &["one"]);
    two.enter("elsewhere");
    two.sync_well();
    let target = family.target("one");
    let before = fs::read(&target).unwrap();
    assert_eq!(codes(&one.catch_up()), ["locked"]);
    assert_eq!(fs::read(&target).unwrap(), before);
    one.unlock();
    one.sync_well();
    assert_eq!(one.titles(), ["elsewhere", "later", "synced"]);
}

/// Somebody has put back an older working copy and gone on with it. It must not
/// replace the newer file at the target.
#[test]
fn an_older_working_copy_replaces_nothing() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let old = fs::read(&one.path).unwrap();
    one.enter("synced");
    one.sync_well();
    one.session.lock().unwrap();
    fs::write(&one.path, old).unwrap();
    let target = family.target("one");
    let before = fs::read(&target).unwrap();
    assert_eq!(codes(&one.catch_up()), ["locked"]);
    one.unlock();
    one.enter("in the old one");
    one.session.lock().unwrap();
    assert_eq!(codes(&one.catch_up()), ["locked"]);
    assert_eq!(fs::read(&target).unwrap(), before);
    one.unlock();
    one.sync_well();
    assert_eq!(sorted_titles_in(&target), ["in the old one", "synced"]);
}

/// The program has ended between the file and the configuration.
#[test]
fn a_save_that_was_not_noted_waits_for_the_key() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("synced");
    one.sync_well();
    let config = one.config.clone();
    one.enter("later");
    one.session = Session::new(one.path.clone());
    one.config = config;
    assert_eq!(codes(&one.catch_up()), ["locked"]);
    assert_eq!(titles_in(&family.target("one")), ["synced"]);
    one.unlock();
    one.sync_well();
    assert_eq!(titles_in(&family.target("one")).len(), 2);
}

/// The database is locked before the end of its last save has got to the
/// configuration.
#[test]
fn a_save_that_is_not_noted_yet_is_sent() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("synced");
    one.sync_well();
    add(&mut one.session, "later");
    let job = one.session.save_job().unwrap().unwrap();
    one.session.saved(job.run().unwrap());
    one.session.lock().unwrap();
    assert_eq!(codes(&one.catch_up()), ["synced"]);
    let titles = sorted_titles_in(&family.target("one"));
    assert_eq!(titles, ["later", "synced"]);
}

#[test]
fn unlocking_ends_the_sending() {
    let family = Family::new();
    let mut one = locked(&family);
    let targets = one.config.sync_targets(&one.session);
    let job = one
        .session
        .catch_up_job(targets, Arc::new(NoRules), testing::no_sign_ins());
    let job = job.unwrap();
    assert!(one.session.is_syncing());
    one.unlock();
    assert!(!one.session.is_syncing());
    let done = job.run();
    assert_eq!(codes(&done.result), ["cancelled"]);
    assert!(one.session.synced(done).is_none());
    one.sync_well();
}

#[test]
fn a_working_copy_that_is_missing_or_no_database_is_not_sent() {
    let family = Family::new();
    let mut one = locked(&family);
    let target = family.target("one");
    let before = fs::read(&target).unwrap();
    fs::write(&one.path, b"").unwrap();
    assert_eq!(one.catch_up().problem.unwrap().code(), "damaged-header");
    fs::remove_file(&one.path).unwrap();
    assert_eq!(one.catch_up().problem.unwrap().code(), "read-not-found");
    assert_eq!(fs::read(&target).unwrap(), before);
}

/// No rule allows the network. Nothing is touched.
#[test]
fn a_target_without_a_trusted_network_is_left_alone() {
    #[derive(Debug)]
    struct Never;
    impl NetworkRules for Never {
        fn allows(&self, _: &TargetPlace) -> bool {
            false
        }
    }
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut request = one.request();
    request.rules = Arc::new(Never);
    let job = one.session.sync_job(request).unwrap().unwrap();
    let (sender, visits) = mpsc::channel();
    let running = thread::spawn(move || job.run(&Owner(sender)));
    for visit in visits {
        one.session.receive(visit);
    }
    let result = one.session.synced(running.join().unwrap()).unwrap();
    assert_eq!(codes(&result), ["target-no-trusted-network"]);
    assert_eq!(result.follow_up(), FollowUp::Nothing);
    assert!(!family.target("one").exists());
}

#[test]
fn changes_that_wait_for_a_day_are_told() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    let start = SystemTime::now();
    let hours = |hours: u64| start + Duration::from_secs(hours * 60 * 60);
    let since = |device: &Device| device.config.pending_since(device.session.path());
    assert_eq!(since(&one), None);
    one.config.note_saves(&one.session, hours(0));
    one.config.note_saves(&one.session, hours(5));
    assert_eq!(since(&one), Some(hours(0)));
    assert!(!is_overdue(since(&one), hours(24)));
    assert!(is_overdue(since(&one), hours(25)));
    // One of the targets is enough.
    fs::remove_dir_all(family.target("two").parent().unwrap()).unwrap();
    let result = one.sync();
    assert_eq!(codes(&result), ["synced", "target-no-folder"]);
    assert_eq!(since(&one), None);
    // The clock was in the future.
    add(&mut one.session, "later");
    let job = one.session.save_job().unwrap().unwrap();
    one.session.saved(job.run().unwrap());
    one.config.note_saves(&one.session, hours(1000));
    one.config.note_saves(&one.session, hours(1));
    assert_eq!(since(&one), Some(hours(1)));
    assert!(!is_overdue(None, hours(1)));
    assert_eq!(PENDING_AT_MOST, Duration::from_secs(24 * 60 * 60));
}
