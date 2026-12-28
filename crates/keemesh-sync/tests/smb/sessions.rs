//! What becomes of a session between two calls and after one that has failed
//! (SYNC-05, SYNC-29b).

use std::time::Duration;

use keemesh_sync::{setup::Patience, target::TargetError};
use smb2::types::{Command, Dialect};

use crate::{
    calls::{ALL, Call, OLD, make, prepare},
    disk::status,
    server::{Act, Server, Settings},
    support::control::User,
};

const SECOND: Duration = Duration::from_secs(1);

fn with(settings: Settings) -> Server {
    Server::with(settings, prepare)
}

/// A server that does not notice when a connection is gone.
fn slow_to_notice(dialect: Dialect) -> Server {
    with(Settings {
        dialect,
        is_slow_to_notice: true,
        ..Settings::default()
    })
}

/// A request is under way, nobody knows where, and the device signs in again. From
/// then on it must not happen any more.
#[test]
fn a_late_request_has_no_effect_after_the_next_login() {
    for dialect in [Dialect::Smb3_0_2, Dialect::Smb3_1_1] {
        for (call, command) in [
            (Call::Create, Command::Write),
            (Call::Replace, Command::SetInfo),
            (Call::Rename, Command::SetInfo),
            (Call::Delete, Command::SetInfo),
        ] {
            for is_cancelled in [false, true] {
                let server = slow_to_notice(dialect);
                let mut target = server.target();
                let user = User::new();
                make(Call::Look, &mut target, &user).unwrap();
                server.once(command, || Act::Later);
                let result = server.during(
                    command,
                    || make(call, &mut target, &user),
                    || {
                        if is_cancelled {
                            user.cancel();
                        } else {
                            user.wait(SECOND);
                        }
                    },
                );
                assert_eq!(result, Err(TargetError::Unknown), "{call:?}");

                let user = User::new();
                let look = make(Call::Look, &mut target, &user).unwrap();
                let contents = server.state().disk.contents();
                let old = server.state().visits[1].previous;
                assert_ne!(old, 0);
                assert!(!server.state().sessions.contains(&old));
                assert_eq!(server.deliver(), 0, "{call:?}");
                assert_eq!(server.state().disk.contents(), contents);
                assert_eq!(make(Call::Look, &mut target, &user).unwrap(), look);
                assert_eq!(server.state().visits.len(), 2);
            }
        }
    }
}

/// The new login names the broken session until one has succeeded.
#[test]
fn a_broken_session_is_not_forgotten() {
    let server = slow_to_notice(Dialect::Smb3_1_1);
    let mut target = server.target();
    let user = User::new();
    make(Call::Look, &mut target, &user).unwrap();
    server.once(Command::SetInfo, || Act::DoAndLeave);
    let result = make(Call::Replace, &mut target, &user);
    assert_eq!(result, Err(TargetError::Unknown));
    let broken = server.state().sessions[0];
    for command in [Command::Negotiate, Command::SessionSetup] {
        server.once(command, || Act::Leave);
        let result = make(Call::Look, &mut target, &user);
        assert_eq!(result, Err(TargetError::NotReachable), "{command:?}");
        assert_eq!(server.state().sessions, [broken]);
    }
    make(Call::Look, &mut target, &user).unwrap();
    let state = server.state();
    assert_eq!(state.visits.last().unwrap().previous, broken);
    assert!(!state.sessions.contains(&broken));
}

/// Nothing arrives, but the connection is there. Nobody waits longer than allowed,
/// and nobody gives up earlier (SYNC-05).
#[test]
fn a_server_that_says_nothing_any_more() {
    let commands = [Command::Create, Command::QueryInfo, Command::Close];
    for command in commands {
        let server = with(Settings::default());
        let mut target = server.target();
        let user = User::new();
        make(Call::Look, &mut target, &user).unwrap();
        server.once(command, || Act::Ignore);
        let mut waited = Duration::ZERO;
        let result = server.during(
            command,
            || make(Call::Look, &mut target, &user),
            || {
                user.wait(SECOND);
                waited += SECOND;
            },
        );
        assert_eq!(result, Err(TargetError::NotReachable), "{command:?}");
        assert!(waited >= 30 * SECOND);
        make(Call::Look, &mut target, &user).unwrap();
        assert_eq!(server.state().visits.len(), 2);
    }
}

/// Also before and during the login.
#[test]
fn a_server_that_says_nothing_at_all() {
    for (command, connections) in [(Command::Negotiate, 1), (Command::SessionSetup, 1)] {
        let server = with(Settings::default());
        server.once(command, || Act::Ignore);
        let mut target = server.target();
        let user = User::new();
        let result = server.during(
            command,
            || make(Call::Look, &mut target, &user),
            || user.wait(SECOND),
        );
        assert_eq!(result, Err(TargetError::NotReachable));
        assert_eq!(server.state().connections, connections);
    }
}

/// A cancelled call has changed nothing if it has not sent a change, and nobody
/// knows it otherwise.
#[test]
fn the_user_cancels() {
    for call in ALL {
        for number in 0.. {
            let server = slow_to_notice(Dialect::Smb3_1_1);
            let mut target = server.target().with_direct_overwriting();
            let user = User::new();
            make(Call::Look, &mut target, &user).unwrap();
            let before = server.state().seen.len();
            let contents = server.state().disk.contents();
            let mut count = 0;
            let canceller = user.clone();
            server.script(move |_, _| {
                count += 1;
                if count == number + 1 {
                    canceller.cancel();
                    Act::Ignore
                } else {
                    Act::Do
                }
            });
            let result = make(call, &mut target, &user);
            let seen = server.state().seen.get(before + number).copied();
            let Some(seen) = seen else {
                result.unwrap();
                break;
            };
            let about = format!("{call:?} {:?}", seen.command);
            match call.is_unknown_without(seen.command) {
                None => assert!(result.is_ok(), "{about}"),
                Some(true) => assert_eq!(result, Err(TargetError::Unknown), "{about}"),
                Some(false) => {
                    assert_eq!(result, Err(TargetError::Cancelled), "{about}");
                    assert_eq!(server.state().disk.contents(), contents);
                }
            }
            // Nothing is sent after that, not even by the next call with this user.
            let count = server.state().seen.len();
            let result = make(Call::Look, &mut target, &user);
            assert_eq!(result, Err(TargetError::Cancelled));
            assert_eq!(server.state().seen.len(), count);
            make(Call::Look, &mut target, &User::new()).unwrap();
            assert!(!server.state().disk.is_in_use(), "{about}");
        }
    }
}

/// Nothing has left the device then, so it is certain that nothing has happened.
#[test]
fn a_call_that_is_cancelled_before_it_begins() {
    for call in ALL {
        let server = with(Settings::default());
        let mut target = server.target().with_direct_overwriting();
        make(Call::Look, &mut target, &User::new()).unwrap();
        let count = server.state().seen.len();
        let user = User::new();
        user.cancel();
        let result = make(call, &mut target, &user);
        assert_eq!(result, Err(TargetError::Cancelled), "{call:?}");
        assert_eq!(server.state().seen.len(), count);
    }
}

/// The device was in another network in the meantime, or the server has started
/// again. The call finds that out before anything depends on it.
#[test]
fn a_session_that_has_ended_during_a_rest() {
    for act in [
        || Act::Leave,
        || Act::Refuse(status::SESSION_DELETED),
        || Act::Refuse(status::INVALID_PARAMETER),
    ] {
        for call in ALL {
            let server = with(Settings::default());
            let mut target = server.target().with_direct_overwriting();
            let user = User::new();
            make(Call::Look, &mut target, &user).unwrap();
            let old = server.state().sessions[0];
            user.wait(5 * SECOND);
            server.once(Command::Echo, act);
            make(call, &mut target, &user).unwrap();
            let state = server.state();
            assert_eq!(state.visits.len(), 2);
            assert_eq!(state.visits[1].previous, old);
        }
    }
}

#[test]
fn a_server_that_does_not_wake_up_gets_no_more_time_than_a_new_one() {
    let server = with(Settings::default());
    let patience = Patience {
        connect: 3 * SECOND,
        silence: 1000 * SECOND,
    };
    let mut target = server.target().with_patience(patience);
    let user = User::new();
    make(Call::Look, &mut target, &user).unwrap();
    user.wait(5 * SECOND);
    server.once(Command::Echo, || Act::Ignore);
    let mut waited = Duration::ZERO;
    let count = server.count(Command::Negotiate);
    server.during(
        Command::Echo,
        || make(Call::Look, &mut target, &user).unwrap(),
        || {
            // The new connection comes when the old one is given up.
            if server.count(Command::Negotiate) == count {
                user.wait(SECOND / 10);
                waited += SECOND / 10;
            }
        },
    );
    assert!(waited >= patience.connect, "{waited:?}");
    assert!(waited < patience.silence, "{waited:?}");
    assert_eq!(server.state().visits.len(), 2);
}

/// There is no limit for the whole of an answer, only for the time in which
/// nothing arrives (SYNC-05).
#[test]
fn an_answer_that_arrives_slowly() {
    let server = with(Settings::default());
    let mut target = server.target();
    let user = User::new();
    make(Call::Look, &mut target, &user).unwrap();
    let clock = user.clone();
    server.once(Command::Read, move || {
        Act::DoInParts(Box::new(move || {
            clock.wait(20 * SECOND);
            // Long enough to be noticed.
            std::thread::sleep(Duration::from_millis(150));
        }))
    });
    let load = make(Call::Load, &mut target, &user);
    assert_eq!(load.unwrap().as_bytes(), OLD);
    assert_eq!(server.state().visits.len(), 1);
}

#[test]
fn a_session_that_has_only_rested() {
    let server = with(Settings::default());
    let mut target = server.target();
    let user = User::new();
    for (rest, echoes) in [(0, 0), (4, 0), (5, 1), (4, 1), (60, 2)] {
        user.wait(rest * SECOND);
        make(Call::Look, &mut target, &user).unwrap();
        assert_eq!(server.count(Command::Echo), echoes, "{rest}");
    }
    assert_eq!(server.state().visits.len(), 1);
}

/// The server has ended the session shortly before.
#[test]
fn a_session_that_the_server_has_ended() {
    for call in ALL {
        let server = with(Settings::default());
        let mut target = server.target().with_direct_overwriting();
        let user = User::new();
        make(Call::Look, &mut target, &user).unwrap();
        let contents = server.state().disk.contents();
        let old = server.state().sessions[0];
        server.state().end_session(old);
        let result = make(call, &mut target, &user);
        let expected = match call {
            // The first request would change something already.
            Call::Create | Call::Overwrite => TargetError::Unknown,
            _ => TargetError::NotReachable,
        };
        assert_eq!(result, Err(expected), "{call:?}");
        assert_eq!(server.state().disk.contents(), contents);
        // One login for a call: it is up to the next one.
        assert_eq!(server.state().visits.len(), 1);
        make(call, &mut target, &user).unwrap();
        assert_eq!(server.state().visits.len(), 2);
    }
}

/// The server does not close a file. It stays open there for as long as the session
/// lasts, and would keep others from it.
#[test]
fn a_file_that_stays_open() {
    for call in [Call::Load, Call::List, Call::Replace, Call::Rename] {
        let server = slow_to_notice(Dialect::Smb3_1_1);
        let mut target = server.target();
        server.once(Command::Close, || Act::Refuse(status::INVALID_PARAMETER));
        make(call, &mut target, &User::new()).unwrap();
        assert!(server.state().disk.is_in_use());
        make(Call::Look, &mut target, &User::new()).unwrap();
        assert!(!server.state().disk.is_in_use(), "{call:?}");
        assert_eq!(server.state().visits.len(), 2);
    }
}

/// The server says that it needs more time. That counts as a sign of life.
#[test]
fn a_slow_answer() {
    for call in ALL {
        let server = with(Settings::default());
        let mut target = server.target().with_direct_overwriting();
        server.script(|command, _| match command {
            Command::Negotiate | Command::SessionSetup => Act::Do,
            _ => Act::DoSlowly,
        });
        make(call, &mut target, &User::new()).unwrap();
    }
}

#[test]
fn nothing_is_left_when_the_target_is_dropped() {
    let server = with(Settings::default());
    let mut target = server.target();
    make(Call::Load, &mut target, &User::new()).unwrap();
    assert_eq!(server.state().sessions.len(), 1);
    drop(target);
    server.wait_for_end(0);
}
