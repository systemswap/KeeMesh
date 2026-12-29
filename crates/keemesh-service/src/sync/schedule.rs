//! When a sync starts (SYNC-01 to SYNC-08, SYNC-27a).

use std::time::Duration;

use keemesh_platform::Moment;

use super::{FollowUp, SyncResult, TargetId};

/// How long after the last change a sync starts on a desktop (SYNC-02). On a
/// phone the system can end the program at any time, so it starts at once there.
pub const AFTER_SAVE: Duration = Duration::from_secs(5);

/// When a failed sync is tried again (SYNC-08). After the last time it waits for
/// the next occasion.
pub const RETRIES: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_secs(2 * 60),
    Duration::from_secs(10 * 60),
];

/// When a target that checks no versions is looked at again after a new file was
/// put there (SYNC-27a).
pub const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// How long locking and closing may wait for a last sync (SYNC-02). The changes
/// are in the working copy, and the next occasion brings them to the target.
pub const LOCK_WAITS_AT_MOST: Duration = Duration::from_secs(10);

/// Knows when the next sync of an open database is due, and makes one out of
/// several occasions (SYNC-06).
///
/// It has no clock of its own: whoever calls it gives the time. The user
/// interface tells it what happens, asks with [`Schedule::remaining`] how long to
/// wait, and starts what [`Schedule::start`] gives.
///
/// Nothing starts by itself as long as changes are not saved. A sync would save
/// them, and with automatic saving switched off that is up to the user (DB-08a).
/// With automatic saving, the end of the save is the next occasion anyway.
#[derive(Debug, Clone)]
pub struct Schedule {
    after_save: Duration,
    due: Option<Due>,
    look: Option<Look>,
    /// How often it was tried again since the last occasion.
    retries: usize,
    running: Option<Scope>,
    /// Whether the user has asked for the one that runs or ran last.
    is_by_hand: bool,
    quiet: Option<Quiet>,
}

/// A time in which nothing starts by itself, because a server wants that
/// (NET-18).
#[derive(Debug, Clone, Copy)]
struct Quiet {
    since: Moment,
    lasts: Duration,
}

/// Which targets a sync asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Every target.
    All,
    /// Only these. Something may have changed there in a moment in which it could
    /// not be noticed.
    Only(Vec<TargetId>),
}

#[derive(Debug, Clone)]
struct Due {
    since: Moment,
    after: Duration,
    /// Whether the user has asked for it.
    is_by_hand: bool,
}

#[derive(Debug, Clone)]
struct Look {
    targets: Vec<TargetId>,
    since: Moment,
}

impl Default for Schedule {
    /// The one for a desktop.
    fn default() -> Self {
        Self::new(AFTER_SAVE)
    }
}

impl Schedule {
    /// A schedule for a database that was just opened, with the time between a
    /// save and the sync after it. Nothing is due yet, see
    /// [`Schedule::triggered`].
    #[must_use]
    pub fn new(after_save: Duration) -> Self {
        Self {
            after_save,
            due: None,
            look: None,
            retries: 0,
            running: None,
            is_by_hand: false,
            quiet: None,
        }
    }

    /// A sync is due at once: the database was opened (SYNC-01), the program has
    /// come to the foreground or the network is another one (SYNC-07).
    pub fn triggered(&mut self, now: Moment) {
        self.demand(now, Duration::ZERO, false);
    }

    /// The user wants a sync now (SYNC-03). It saves what is not saved yet.
    pub fn requested(&mut self, now: Moment) {
        self.demand(now, Duration::ZERO, true);
    }

    /// The working copy has new changes (SYNC-02). Not for what a sync itself has
    /// saved.
    pub fn saved(&mut self, now: Moment) {
        self.demand(now, self.after_save, false);
    }

    /// Something has happened, and the attempts begin anew. What is due at once
    /// stays so.
    fn demand(&mut self, now: Moment, after: Duration, is_by_hand: bool) {
        self.retries = 0;
        let due = self.due.take().filter(|due| due.after.is_zero());
        self.due = Some(match due {
            Some(due) => Due {
                is_by_hand: due.is_by_hand || is_by_hand,
                ..due
            },
            None => Due {
                since: now,
                after,
                is_by_hand,
            },
        });
    }

    /// Which sync has to start now, or `None`. It counts as running until
    /// [`Schedule::ended`], and no other one starts until then.
    pub fn start(&mut self, now: Moment, is_saved: bool) -> Option<Scope> {
        if self.running.is_some() {
            return None;
        }
        let is_over = |rest: Option<Duration>| rest == Some(Duration::ZERO);
        let is_by_hand = self.due.as_ref().is_some_and(|due| due.is_by_hand);
        self.is_by_hand = false;
        let scope = if is_over(self.until_due(now, is_saved)) {
            self.due = None;
            self.is_by_hand = is_by_hand;
            // It asks all targets, so this is the look as well.
            if is_over(self.until_look(now, is_saved)) {
                self.look = None;
            }
            Scope::All
        } else if is_over(self.until_look(now, is_saved)) {
            Scope::Only(self.look.take()?.targets)
        } else {
            return None;
        };
        self.running = Some(scope.clone());
        Some(scope)
    }

    /// How long nothing has to be done if nothing happens. `None`: until
    /// something happens.
    #[must_use]
    pub fn remaining(&self, now: Moment, is_saved: bool) -> Option<Duration> {
        if self.running.is_some() {
            return None;
        }
        let rests = [
            self.until_due(now, is_saved),
            self.until_look(now, is_saved),
        ];
        rests.into_iter().flatten().min()
    }

    fn until_due(&self, now: Moment, is_saved: bool) -> Option<Duration> {
        let due = self.due.as_ref()?;
        let may_start = is_saved || due.is_by_hand;
        let rest = due.after.saturating_sub(now.since(due.since));
        let quiet = if due.is_by_hand {
            Duration::ZERO
        } else {
            self.until_noise(now)
        };
        may_start.then(|| rest.max(quiet))
    }

    fn until_noise(&self, now: Moment) -> Duration {
        self.quiet.map_or(Duration::ZERO, |quiet| {
            quiet.lasts.saturating_sub(now.since(quiet.since))
        })
    }

    /// Whether the user has asked for the sync that [`Schedule::start`] has given.
    /// Only then a server that has refused the login is asked once more (NET-24).
    #[must_use]
    pub fn is_by_hand(&self) -> bool {
        self.is_by_hand
    }

    fn until_look(&self, now: Moment, is_saved: bool) -> Option<Duration> {
        let look = self.look.as_ref().filter(|_| is_saved)?;
        let rest = LOOK_AGAIN_AFTER.saturating_sub(now.since(look.since));
        Some(rest.max(self.until_noise(now)))
    }

    /// A sync has ended. `result` is what [`crate::Session::synced`] gave, or
    /// `None` if the sync could not start or does not count any more.
    pub fn ended(&mut self, now: Moment, result: Option<&SyncResult>) {
        let scope = self.running.take();
        let Some(result) = result else {
            return;
        };
        self.quiet = result.wait().map(|lasts| Quiet { since: now, lasts });
        let written = result.targets.iter().filter(|target| target.needs_look);
        let written: Vec<TargetId> = written.map(|target| target.id).collect();
        if !written.is_empty() {
            self.look = Some(Look {
                targets: written,
                since: now,
            });
        }
        // The other targets do not have it yet.
        let has_news = !result.summary.changes.is_empty();
        if matches!(scope, Some(Scope::Only(_))) && has_news {
            self.demand(now, Duration::ZERO, false);
        }
        match result.follow_up() {
            FollowUp::Retry if self.due.is_none() => {
                if let Some(after) = RETRIES.get(self.retries) {
                    self.retries += 1;
                    self.due = Some(Due {
                        since: now,
                        after: *after,
                        is_by_hand: false,
                    });
                }
            }
            FollowUp::Retry => {}
            FollowUp::Nothing | FollowUp::User => self.retries = 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use keemesh_core::{merge::Changes, model::Uuid};
    use keemesh_sync::{
        status::{Problem, Status},
        summary::Summary,
        target::TargetError,
    };

    use super::*;
    use crate::{
        Error,
        sync::{TargetResult, TargetState},
    };

    const ONE: TargetId = TargetId(Uuid::from_bytes([1; 16]));
    const TWO: TargetId = TargetId(Uuid::from_bytes([2; 16]));

    fn at(seconds: u64) -> Moment {
        Moment::from_start(Duration::from_secs(seconds))
    }

    fn seconds(seconds: u64) -> Option<Duration> {
        Some(Duration::from_secs(seconds))
    }

    fn target(id: TargetId, status: Status) -> TargetResult {
        TargetResult {
            id,
            state: TargetState::Asked(status),
            has_written: false,
            needs_look: false,
            known: keemesh_sync::fingerprint::Known::default(),
            mount_point: None,
        }
    }

    fn result(targets: Vec<TargetResult>) -> SyncResult {
        SyncResult {
            targets,
            summary: Summary::default(),
            saved: None,
            problem: None,
            working_copy: None,
        }
    }

    fn good() -> SyncResult {
        result(vec![target(ONE, Status::Synced)])
    }

    fn failed(status: Status) -> SyncResult {
        result(vec![target(ONE, Status::Synced), target(TWO, status)])
    }

    #[test]
    fn several_occasions_are_one_sync() {
        let mut schedule = Schedule::default();
        assert_eq!(schedule.remaining(at(0), true), None);
        assert_eq!(schedule.start(at(0), true), None);
        schedule.triggered(at(0));
        schedule.triggered(at(1));
        schedule.saved(at(1));
        assert_eq!(schedule.remaining(at(1), true), seconds(0));
        assert_eq!(schedule.start(at(1), true), Some(Scope::All));
        // One at a time.
        schedule.triggered(at(2));
        schedule.requested(at(3));
        assert_eq!(schedule.start(at(3), true), None);
        assert_eq!(schedule.remaining(at(3), true), None);
        schedule.ended(at(4), Some(&good()));
        assert_eq!(schedule.start(at(4), true), Some(Scope::All));
        schedule.ended(at(5), Some(&good()));
        assert_eq!(schedule.remaining(at(5), true), None);
    }

    #[test]
    fn a_sync_waits_for_the_last_change() {
        let mut schedule = Schedule::default();
        for second in [0, 3, 6] {
            schedule.saved(at(second));
            assert_eq!(schedule.remaining(at(second), true), seconds(5));
        }
        assert_eq!(schedule.start(at(10), true), None);
        assert_eq!(schedule.remaining(at(10), true), seconds(1));
        assert_eq!(schedule.start(at(11), true), Some(Scope::All));
        // While it runs, there is one more change.
        schedule.saved(at(12));
        schedule.ended(at(13), Some(&good()));
        assert_eq!(schedule.remaining(at(13), true), seconds(4));
        assert_eq!(schedule.start(at(17), true), Some(Scope::All));

        let mut phone = Schedule::new(Duration::ZERO);
        phone.saved(at(0));
        assert_eq!(phone.start(at(0), true), Some(Scope::All));
    }

    #[test]
    fn nothing_is_saved_by_itself() {
        let mut schedule = Schedule::default();
        schedule.triggered(at(0));
        assert_eq!(schedule.remaining(at(1), false), None);
        assert_eq!(schedule.start(at(1), false), None);
        assert_eq!(schedule.start(at(2), true), Some(Scope::All));
        let mut written = target(ONE, Status::Synced);
        written.needs_look = true;
        schedule.ended(at(3), Some(&result(vec![written])));
        assert_eq!(schedule.remaining(at(20), false), None);
        assert_eq!(schedule.start(at(20), false), None);
        // The user may.
        schedule.triggered(at(20));
        schedule.requested(at(20));
        assert_eq!(schedule.remaining(at(20), false), seconds(0));
        assert_eq!(schedule.start(at(20), false), Some(Scope::All));
    }

    #[test]
    fn a_failure_is_tried_again_three_times() {
        let mut schedule = Schedule::default();
        schedule.triggered(at(0));
        let mut now = 0;
        for (wait, round) in [(0, 0), (30, 1), (120, 2), (600, 3)] {
            assert_eq!(schedule.remaining(at(now), true), seconds(wait), "{round}");
            now += wait;
            assert_eq!(schedule.start(at(now), true), Some(Scope::All));
            schedule.ended(at(now), Some(&failed(Status::NotReachable)));
        }
        assert_eq!(schedule.remaining(at(now), true), None);
        // The next occasion begins from the start.
        schedule.saved(at(now));
        now += 5;
        assert_eq!(schedule.start(at(now), true), Some(Scope::All));
        schedule.ended(at(now), Some(&failed(Status::NotReachable)));
        assert_eq!(schedule.remaining(at(now), true), seconds(30));
        // A save does not wait for that.
        schedule.saved(at(now));
        assert_eq!(schedule.remaining(at(now), true), seconds(5));
        // Success is the end of it.
        assert_eq!(schedule.start(at(now + 5), true), Some(Scope::All));
        schedule.ended(at(now + 5), Some(&good()));
        assert_eq!(schedule.remaining(at(now + 5), true), None);
    }

    /// A change during the failed attempt is an occasion of its own.
    #[test]
    fn a_retry_does_not_replace_what_is_due_earlier() {
        let mut schedule = Schedule::default();
        schedule.triggered(at(0));
        assert!(schedule.start(at(0), true).is_some());
        schedule.saved(at(1));
        schedule.ended(at(2), Some(&failed(Status::NotReachable)));
        assert_eq!(schedule.remaining(at(2), true), seconds(4));
    }

    #[test]
    fn what_only_the_user_can_solve_is_not_tried_again() {
        let refused = Status::Failed(Problem::Target(TargetError::SignInRefused));
        let cancelled = failed(Status::Cancelled);
        let old_format = SyncResult {
            problem: Some(Error::OldFormat),
            ..failed(Status::Failed(Problem::WorkingCopy))
        };
        let full = SyncResult {
            problem: Some(Error::Write(std::io::ErrorKind::StorageFull)),
            ..failed(Status::Failed(Problem::WorkingCopy))
        };
        for (result, wait) in [
            (Some(failed(refused.clone())), None),
            (Some(failed(Status::Missing)), None),
            (Some(cancelled), None),
            (Some(old_format), None),
            (Some(full), seconds(30)),
            (None, None),
            // One of them can still be helped. The other one is not harmed: the
            // caller leaves out a target that has refused the login.
            (
                Some(result(vec![
                    target(ONE, refused),
                    target(TWO, Status::NotReachable),
                ])),
                seconds(30),
            ),
        ] {
            let mut schedule = Schedule::default();
            schedule.triggered(at(0));
            assert!(schedule.start(at(0), true).is_some());
            schedule.ended(at(1), result.as_ref());
            assert_eq!(schedule.remaining(at(1), true), wait, "{result:?}");
        }
    }

    /// The usual pauses count, unless the server names a longer one. The user can
    /// still ask at once.
    #[test]
    fn a_server_that_is_busy_is_left_alone_for_as_long_as_it_wants() {
        let busy = |seconds| {
            let wait = Duration::from_secs(seconds);
            failed(Status::Failed(Problem::Target(TargetError::Busy(wait))))
        };
        for (named, expected) in [(0, 30), (29, 30), (300, 300)] {
            let mut schedule = Schedule::default();
            schedule.triggered(at(0));
            assert_eq!(schedule.start(at(0), true), Some(Scope::All));
            assert!(!schedule.is_by_hand());
            schedule.ended(at(1), Some(&busy(named)));
            assert_eq!(schedule.remaining(at(1), true), seconds(expected));
            // A save and another occasion do not come earlier than the server
            // wants, but earlier than the usual pause.
            schedule.saved(at(1));
            assert_eq!(schedule.remaining(at(1), true), seconds(named.max(5)));
            schedule.triggered(at(2));
            assert_eq!(
                schedule.remaining(at(2), true),
                seconds(named.max(1) - 1),
                "{named}"
            );
            schedule.requested(at(2));
            assert_eq!(schedule.start(at(2), true), Some(Scope::All));
            assert!(schedule.is_by_hand());
            // That is over with the next answer.
            schedule.ended(at(3), Some(&good()));
            schedule.triggered(at(3));
            assert_eq!(schedule.start(at(3), true), Some(Scope::All));
            assert!(!schedule.is_by_hand());
        }
    }

    fn written(id: TargetId) -> TargetResult {
        TargetResult {
            has_written: true,
            needs_look: true,
            ..target(id, Status::Synced)
        }
    }

    #[test]
    fn a_new_file_is_looked_at_again() {
        let mut schedule = Schedule::default();
        schedule.triggered(at(0));
        assert!(schedule.start(at(0), true).is_some());
        let done = result(vec![target(ONE, Status::Synced), written(TWO)]);
        schedule.ended(at(5), Some(&done));
        assert_eq!(schedule.remaining(at(5), true), seconds(10));
        assert_eq!(schedule.start(at(14), true), None);
        let look = schedule.start(at(15), true);
        assert_eq!(look, Some(Scope::Only(vec![TWO])));
        schedule.ended(at(16), Some(&result(vec![target(TWO, Status::Synced)])));
        assert_eq!(schedule.remaining(at(16), true), None);
    }

    #[test]
    fn what_a_look_finds_goes_to_the_others() {
        let mut schedule = Schedule::default();
        schedule.triggered(at(0));
        assert!(schedule.start(at(0), true).is_some());
        schedule.ended(at(0), Some(&result(vec![written(TWO)])));
        assert!(schedule.start(at(10), true).is_some());
        let mut found = result(vec![written(TWO)]);
        found.summary.changes = Changes {
            others: true,
            ..Changes::default()
        };
        schedule.ended(at(11), Some(&found));
        assert_eq!(schedule.start(at(11), true), Some(Scope::All));
        // The new file is looked at as well.
        schedule.ended(at(12), Some(&good()));
        assert_eq!(schedule.remaining(at(12), true), seconds(9));
    }

    #[test]
    fn a_sync_with_all_targets_is_the_look_if_it_is_time() {
        for (time, rest) in [(4, seconds(6)), (12, None)] {
            let mut schedule = Schedule::default();
            schedule.triggered(at(0));
            assert!(schedule.start(at(0), true).is_some());
            schedule.ended(at(0), Some(&result(vec![written(TWO)])));
            schedule.triggered(at(time));
            assert_eq!(schedule.start(at(time), true), Some(Scope::All));
            schedule.ended(at(time), Some(&good()));
            assert_eq!(schedule.remaining(at(time), true), rest);
        }
    }
}
