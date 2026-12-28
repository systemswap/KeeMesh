//! The connection ends at every place where it can.

use std::collections::BTreeMap;

use keemesh_sync::target::TargetError;
use smb2::types::{Command, Dialect};

use crate::{
    calls::{ALL, Call, make, prepare},
    server::{Seen, Server, Settings},
    support::control::User,
};

/// What happens if nothing goes wrong.
struct Plan {
    /// The requests, and one more for the end.
    seen: Vec<Seen>,
    result: String,
    contents: BTreeMap<String, Vec<u8>>,
}

fn server(settings: Settings) -> Server {
    Server::with(settings, prepare)
}

fn plan(call: Call, settings: Settings) -> Plan {
    let server = server(settings);
    let mut target = server.target().with_direct_overwriting();
    let user = User::new();
    let result = make(call, &mut target, &user).unwrap();
    let contents = server.state().disk.contents();
    let count = server.state().seen.len();
    make(Call::Look, &mut target, &user).unwrap();
    let mut seen = server.state().seen.clone();
    seen.truncate(count + 1);
    Plan {
        seen,
        result,
        contents,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The request does not arrive as a whole.
    Client,
    /// The answer does not arrive as a whole.
    Server,
}

/// Every place near the beginning and the end of a message, and some in between.
fn places(ends: &[usize]) -> Vec<usize> {
    let last = *ends.last().unwrap();
    let is_near = |place: &usize| {
        let mut distances = ends.iter().map(|end| end.abs_diff(*place));
        place % 23 == 0 || distances.any(|distance| distance <= 5)
    };
    (0..last).filter(is_near).collect()
}

fn check(call: Call, settings: Settings) {
    let plan = plan(call, settings);
    let before = server(settings).state().disk.contents();
    for side in [Side::Client, Side::Server] {
        let ends: Vec<usize> = plan
            .seen
            .iter()
            .map(|seen| match side {
                Side::Client => seen.start,
                Side::Server => seen.said,
            })
            .collect();
        for place in places(&ends) {
            let about = format!("{call:?} {side:?} {place} {:?}", settings.dialect);
            // The request that gets no answer, and whether it is certain that no
            // later one was sent.
            // A request that has arrived as a whole gets no answer either.
            let number = ends.iter().rposition(|end| match side {
                Side::Client => *end < place,
                Side::Server => *end <= place,
            });
            let number = number.unwrap_or(0);
            let is_exact = side == Side::Client || ends[number] != place;
            let command = plan.seen[number].command;

            let server = server(Settings {
                hears: (side == Side::Client).then_some(place),
                says: (side == Side::Server).then_some(place),
                // It keeps the old session until somebody ends it.
                is_slow_to_notice: true,
                ..settings
            });
            let mut target = server.target().with_direct_overwriting();
            let user = User::new();
            let result = make(call, &mut target, &user);
            assert!(server.state().visits.len() <= 1, "{about}");
            assert!(server.state().connections <= 1, "{about}");

            let unknown = call.is_unknown_without(command);
            // The confirmation of the agreement is missing.
            let is_doubtful = command == Command::Ioctl
                && result.as_ref().err() == Some(&TargetError::Unprotected);
            match (&result, unknown) {
                (Ok(result), None) => assert_eq!(*result, plan.result, "{about}"),
                (Err(TargetError::NotReachable), Some(false)) => {}
                (Err(TargetError::NotReachable), Some(true)) if !is_exact => {}
                (Err(TargetError::Unknown), Some(true)) => {}
                (Err(_), Some(false)) if is_doubtful => {}
                other => panic!("{about}: {other:?} without the answer to {command:?}"),
            }

            // The next call begins again, and it ends the session before.
            {
                let mut state = server.state();
                state.settings.hears = None;
                state.settings.says = None;
            }
            let is_late = !matches!(
                command,
                Command::Negotiate | Command::SessionSetup | Command::TreeConnect | Command::Ioctl
            );
            let session = is_late.then(|| server.state().sessions[0]);
            make(Call::Look, &mut target, &user).unwrap_or_else(|error| {
                assert_eq!(error, TargetError::Missing, "{about}");
                String::new()
            });
            let state = server.state();
            let last = state.visits.last().unwrap();
            assert_eq!(last.previous, session.unwrap_or(0), "{about}");
            assert!(!state.disk.is_in_use(), "{about}");
            // Everything but this error means that nothing has happened.
            match result {
                Ok(_) => assert_eq!(state.disk.contents(), plan.contents, "{about}"),
                Err(TargetError::Unknown) => {}
                Err(_) => assert_eq!(state.disk.contents(), before, "{about}"),
            }
        }
    }
}

macro_rules! breaks {
    ($($name:ident: $call:ident,)*) => {
        $(
            #[test]
            fn $name() {
                check(Call::$call, Settings::default());
                for dialect in [Dialect::Smb3_0_2, Dialect::Smb3_1_1] {
                    check(Call::$call, Settings {
                        dialect,
                        encrypts: dialect == Dialect::Smb3_0_2,
                        ..Settings::default()
                    });
                }
            }
        )*

        #[test]
        fn no_call_is_forgotten() {
            assert_eq!([$(Call::$call),*], ALL);
        }
    };
}

breaks! {
    while_looking: Look,
    while_loading: Load,
    while_listing: List,
    while_creating: Create,
    while_replacing: Replace,
    while_renaming: Rename,
    while_deleting: Delete,
    while_overwriting: Overwrite,
}
