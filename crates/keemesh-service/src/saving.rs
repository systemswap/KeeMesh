//! When changes are saved and when the user is asked (DB-08, DB-08a, SEC-03).
//!
//! The user can switch automatic saving off. Changes then stay in memory until
//! they save, and they decide about them before anything could get lost. If nobody
//! is there to decide, they are saved: a change that is saved against the
//! intention can be taken back from the history, a lost one cannot.

use std::time::Duration;

use crate::{Session, config::Settings};

/// What has happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occasion {
    /// The user has confirmed a change.
    Change,
    /// The user has switched automatic saving on.
    SwitchedOn,
    /// The user locks the database.
    Lock,
    /// The user closes the tab.
    Close,
    /// The user ends the program.
    Quit,
    /// The time without activity is over (SEC-01).
    AutoLock,
    /// The screen was locked or the computer goes to standby (SEC-02).
    ScreenLock,
    /// The session of the user at the computer ends.
    SessionEnd,
}

impl Occasion {
    /// Every occasion.
    pub const ALL: [Self; 8] = [
        Self::Change,
        Self::SwitchedOn,
        Self::Lock,
        Self::Close,
        Self::Quit,
        Self::AutoLock,
        Self::ScreenLock,
        Self::SessionEnd,
    ];

    /// Whether the user has caused it themselves and can answer a question.
    #[must_use]
    pub fn is_attended(self) -> bool {
        !matches!(self, Self::AutoLock | Self::ScreenLock | Self::SessionEnd)
    }
}

/// What to do with changes that the file does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// There are none, or they may wait. What the user wants can go on.
    Nothing,
    /// Run a [`Session::save_job`], then go on. If that fails, see
    /// [`after_failed_save`].
    Save,
    /// Ask the user: save, discard ([`Session::discard`]) or go back.
    Ask,
}

/// What to do about the changes of a session.
#[must_use]
pub fn next_step(occasion: Occasion, settings: &Settings, session: &Session) -> NextStep {
    decide(occasion, settings.save_automatically, session.is_saved())
}

fn decide(occasion: Occasion, save_automatically: bool, is_saved: bool) -> NextStep {
    if is_saved {
        return NextStep::Nothing;
    }
    match occasion {
        Occasion::Change if !save_automatically => NextStep::Nothing,
        // With automatic saving, a change that is not saved is one whose save
        // is still running or has failed. It is tried again.
        Occasion::Lock | Occasion::Close | Occasion::Quit if !save_automatically => NextStep::Ask,
        _ => NextStep::Save,
    }
}

/// What to do if a save has failed. The changes are still in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// Do not go on: the database stays open. Tell the user and offer to try
    /// again, to save a copy ([`Session::copy_job`]) or to discard the changes
    /// ([`Session::discard`]).
    Tell,
    /// Nobody is there. Run a [`Session::rescue_job`] and lock with
    /// [`Session::lock_rescued`]. If that fails as well, the changes stay in
    /// memory, because nothing is worse than losing them, and
    /// [`Session::hide`] makes sure that nobody sees them. Try both again after
    /// [`RETRY_AFTER`], and show the state all the time.
    Rescue,
}

/// How long to wait before a failed save and a failed rescue are tried again
/// while nobody is there.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);

/// What to do if the save that [`next_step`] has asked for has failed.
#[must_use]
pub fn after_failed_save(occasion: Occasion) -> AfterFailure {
    if occasion.is_attended() {
        AfterFailure::Tell
    } else {
        AfterFailure::Rescue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_needs_nothing() {
        for occasion in Occasion::ALL {
            for save_automatically in [true, false] {
                let step = decide(occasion, save_automatically, true);
                assert_eq!(step, NextStep::Nothing, "{occasion:?}");
            }
        }
    }

    #[test]
    fn changes_are_saved_or_the_user_decides() {
        use NextStep::{Ask, Nothing, Save};
        for (occasion, automatic, by_hand) in [
            (Occasion::Change, Save, Nothing),
            (Occasion::SwitchedOn, Save, Save),
            (Occasion::Lock, Save, Ask),
            (Occasion::Close, Save, Ask),
            (Occasion::Quit, Save, Ask),
            (Occasion::AutoLock, Save, Save),
            (Occasion::ScreenLock, Save, Save),
            (Occasion::SessionEnd, Save, Save),
        ] {
            assert_eq!(decide(occasion, true, false), automatic, "{occasion:?}");
            assert_eq!(decide(occasion, false, false), by_hand, "{occasion:?}");
        }
    }

    /// Whatever ends a session, changes never go away without a word.
    #[test]
    fn only_a_change_may_wait() {
        for occasion in Occasion::ALL {
            for save_automatically in [true, false] {
                let step = decide(occasion, save_automatically, false);
                let may_wait = occasion == Occasion::Change && !save_automatically;
                assert_eq!(step == NextStep::Nothing, may_wait, "{occasion:?}");
                assert!(step != NextStep::Ask || occasion.is_attended());
            }
        }
    }

    #[test]
    fn after_a_failure_the_user_decides_if_they_are_there() {
        for occasion in Occasion::ALL {
            let expected = match occasion {
                Occasion::AutoLock | Occasion::ScreenLock | Occasion::SessionEnd => {
                    AfterFailure::Rescue
                }
                _ => AfterFailure::Tell,
            };
            assert_eq!(after_failed_save(occasion), expected);
        }
    }
}
