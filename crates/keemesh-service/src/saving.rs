//! When changes are saved and when the user is asked (DB-08, DB-08a, SEC-03).
//!
//! The user can switch automatic saving off. Changes then stay in memory until
//! they save, and they decide about them before anything could get lost. If nobody
//! is there to decide, they are saved: a change that is saved against the
//! intention can be taken back from the history, a lost one cannot.

use std::time::Duration;

use keemesh_platform::SystemEvent;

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
    /// The screen was locked, the computer goes to standby, or another user
    /// comes to the screen (SEC-02).
    ScreenLock,
    /// The user signs out, or the computer is shut down.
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

    /// What an event of the system means for all databases, or `None` if the
    /// user does not want to lock then.
    ///
    /// The end of the session always counts: the program ends with it, and
    /// changes that are not saved before that are lost.
    #[must_use]
    pub fn of(event: SystemEvent, settings: &Settings) -> Option<Self> {
        match event {
            SystemEvent::SessionEnding => Some(Self::SessionEnd),
            SystemEvent::ScreenLocked | SystemEvent::GoingToSleep | SystemEvent::UserSwitched => {
                settings.lock_with_screen.then_some(Self::ScreenLock)
            }
        }
    }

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

/// What to do about the changes of a session. Those that are in a rescued copy, because
/// the file must not be written, count as saved, see [`Session::is_settled`].
#[must_use]
pub fn next_step(occasion: Occasion, settings: &Settings, session: &Session) -> NextStep {
    decide(occasion, settings.save_automatically, session.is_settled())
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

    /// Nobody can answer a question at a screen that is locked, and nobody
    /// comes back to a session that has ended.
    #[test]
    fn what_the_system_announces_is_saved_without_a_question() {
        for lock_with_screen in [true, false] {
            for save_automatically in [true, false] {
                let settings = Settings {
                    lock_with_screen,
                    save_automatically,
                    ..Settings::default()
                };
                for event in SystemEvent::ALL {
                    let occasion = Occasion::of(event, &settings);
                    let expected = match event {
                        SystemEvent::SessionEnding => Some(Occasion::SessionEnd),
                        _ if lock_with_screen => Some(Occasion::ScreenLock),
                        _ => None,
                    };
                    assert_eq!(occasion, expected, "{event:?}");
                    if let Some(occasion) = occasion {
                        assert!(!occasion.is_attended());
                        let step = decide(occasion, save_automatically, false);
                        assert_eq!(step, NextStep::Save, "{event:?}");
                        assert_eq!(after_failed_save(occasion), AfterFailure::Rescue);
                    }
                }
            }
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
