//! What the status of an answer means.
//!
//! For a request that changes something, the question is always the same: is it
//! certain that nothing was done? Only the statuses for which that is so are
//! named here. Everything else means that nobody knows (SYNC-29b).

use core::time::Duration;

use hyper::StatusCode;

use crate::target::TargetError;

/// What a request changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    /// Writes a file, with or without a condition.
    Write { has_condition: bool },
    /// Gives a file another name.
    Rename { keeps_existing: bool },
    /// Deletes a file.
    Delete,
}

/// What has become of a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Done,
    /// It was refused because there is something wrong with the folder. Whether
    /// it is there is still to be found out.
    NoPlace,
    Failed(TargetError),
}

/// The meaning of an unexpected answer to a request that changes nothing.
pub(super) fn of_question(status: StatusCode) -> TargetError {
    match status.as_u16() {
        401 => TargetError::SignInRefused,
        403 => TargetError::NotAllowed,
        404 | 410 => TargetError::Missing,
        // The server or the one in front of it is busy or just starts.
        408 | 502..=504 => TargetError::NotReachable,
        423 | 429 => TargetError::Busy(Duration::ZERO),
        // Also a redirection. It could lead anywhere, and the user should know
        // the right address (NET-11).
        _ => TargetError::Refused,
    }
}

/// The meaning of the answer to a request that changes something.
pub(super) fn of_change(status: StatusCode, change: Change) -> Outcome {
    let has_condition = match change {
        Change::Write { has_condition } => has_condition,
        Change::Rename { keeps_existing } => keeps_existing,
        Change::Delete => false,
    };
    Outcome::Failed(match (status.as_u16(), change) {
        (200 | 201 | 204, _) => return Outcome::Done,
        // Not followed (RFC 9110, section 15.4): the server has done nothing and
        // sends the client away. The other redirections come after something was
        // done, or can.
        (301 | 307 | 308, _) => TargetError::Refused,
        (401, _) => TargetError::SignInRefused,
        // Both names are in the same folder, so none of these is about a folder
        // that is missing. The server does not know the method, or it wants the
        // place to be empty, whatever the request says. To make it empty first
        // would leave a moment without any database.
        (405 | 409 | 501, Change::Rename { .. }) => TargetError::CannotRename,
        (412, Change::Rename { .. }) if !has_condition => TargetError::CannotRename,
        (403 | 405, _) => TargetError::NotAllowed,
        (404 | 409, Change::Write { .. }) => return Outcome::NoPlace,
        (404 | 410, Change::Rename { .. } | Change::Delete) => TargetError::Missing,
        // The server has waited for a part of the request that has not come. It
        // is the only one of its hundred that is about what has arrived.
        (408, _) => TargetError::Unknown,
        (412, _) if has_condition => TargetError::Changed,
        (413, _) => TargetError::TooLarge,
        // The file is locked, for example by the program of the server that checks
        // new files, or there were too many requests.
        (423 | 429, _) => TargetError::Busy(Duration::ZERO),
        (400..=499 | 501, _) => TargetError::Refused,
        (507, _) => TargetError::Full,
        // Above all: it has begun and something went wrong (500), or the one in
        // front does not know what the server does (502, 504). Also: it will do
        // it later (202), and parts of it have failed (207).
        _ => TargetError::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGES: [Change; 5] = [
        Change::Write {
            has_condition: true,
        },
        Change::Write {
            has_condition: false,
        },
        Change::Rename {
            keeps_existing: true,
        },
        Change::Rename {
            keeps_existing: false,
        },
        Change::Delete,
    ];

    fn status(status: u16) -> StatusCode {
        StatusCode::from_u16(status).unwrap()
    }

    /// This is the list of the statuses that say for certain that nothing was
    /// done. Whoever adds one has to be sure.
    #[test]
    fn everything_that_is_not_certain_is_unknown() {
        for number in 100..1000 {
            for change in CHANGES {
                let is_certain = matches!(
                    number,
                    200 | 201 | 204 | 301 | 307 | 308 | 400..=499 | 501 | 507
                ) && number != 408;
                let outcome = of_change(status(number), change);
                let is_unknown = outcome == Outcome::Failed(TargetError::Unknown);
                assert_eq!(is_unknown, !is_certain, "{number} {change:?}");
                let is_done = outcome == Outcome::Done;
                assert_eq!(is_done, matches!(number, 200 | 201 | 204), "{number}");
            }
        }
    }

    #[test]
    fn changes_that_were_refused() {
        use TargetError as E;
        let [with, without, keeps, replaces, delete] = CHANGES;
        for (number, change, expected) in [
            (412, with, E::Changed),
            (412, keeps, E::Changed),
            // There was no condition that could have failed.
            (412, without, E::Refused),
            (412, replaces, E::CannotRename),
            (412, delete, E::Refused),
            (401, with, E::SignInRefused),
            (403, with, E::NotAllowed),
            (405, delete, E::NotAllowed),
            (404, keeps, E::Missing),
            (404, delete, E::Missing),
            (410, delete, E::Missing),
            (403, replaces, E::NotAllowed),
            (405, keeps, E::CannotRename),
            (405, replaces, E::CannotRename),
            (409, keeps, E::CannotRename),
            (409, replaces, E::CannotRename),
            (409, delete, E::Refused),
            (501, with, E::Refused),
            (501, replaces, E::CannotRename),
            (413, with, E::TooLarge),
            (423, with, E::Busy(Duration::ZERO)),
            (423, delete, E::Busy(Duration::ZERO)),
            (429, replaces, E::Busy(Duration::ZERO)),
            (507, with, E::Full),
            (501, keeps, E::CannotRename),
        ] {
            let outcome = of_change(status(number), change);
            assert_eq!(outcome, Outcome::Failed(expected), "{number} {change:?}");
        }
        for number in [404, 409] {
            assert_eq!(of_change(status(number), with), Outcome::NoPlace);
        }
    }

    #[test]
    fn answers_to_questions() {
        use TargetError as E;
        for (number, expected) in [
            (401, E::SignInRefused),
            (403, E::NotAllowed),
            (404, E::Missing),
            (410, E::Missing),
            (423, E::Busy(Duration::ZERO)),
            (429, E::Busy(Duration::ZERO)),
            (503, E::NotReachable),
            (302, E::Refused),
            (400, E::Refused),
            (500, E::Refused),
            (999, E::Refused),
        ] {
            assert_eq!(of_question(status(number)), expected, "{number}");
        }
    }
}
