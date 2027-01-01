//! Answers that are damaged, too large, or that make no sense.
//!
//! Every damage on the way has to be noticed, because every message is signed or
//! encrypted. A server that is wrong itself, or that wants to do harm, can say what
//! it likes. Then nothing worse may happen than a wrong result: no crash, no
//! waiting for ever, no names that lead somewhere else, not more memory than a
//! file may have.

use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};

use keemesh_sync::target::TargetError;
use smb2::types::{Command, Dialect};

use crate::{
    calls::{ALL, Call, make, prepare},
    connection::{NOT_ENCRYPTED, packed},
    disk::status,
    server::{Act, Answer, Seen, Server, Settings},
    support::{control::User, rng::Rng, steps::Steps},
};

fn settings() -> [Settings; 3] {
    [
        (Dialect::Smb3_1_1, true),
        (Dialect::Smb3_1_1, false),
        (Dialect::Smb3_0_2, true),
    ]
    .map(|(dialect, encrypts)| Settings {
        dialect,
        encrypts,
        ..Settings::default()
    })
}

struct Plan {
    seen: Vec<Seen>,
    /// The length of every answer.
    lengths: Vec<usize>,
    result: String,
}

fn plan(call: Call, settings: Settings) -> Plan {
    let server = Server::with(settings, prepare);
    let mut target = server.target().with_direct_overwriting();
    let user = User::new();
    let result = make(call, &mut target, &user).unwrap();
    let count = server.state().seen.len();
    make(Call::Look, &mut target, &user).unwrap();
    let mut seen = server.state().seen.clone();
    seen.truncate(count + 1);
    let lengths = seen.windows(2).map(|pair| pair[1].said - pair[0].said - 4);
    Plan {
        lengths: lengths.collect(),
        result,
        seen,
    }
}

/// Does `act` with the request that has this number among all, and what is right
/// with the others.
fn at(server: &Server, number: usize, act: impl FnOnce() -> Act + Send + 'static) {
    let mut act = Some(act);
    let mut count = 0;
    server.script(move |_, _| {
        count += 1;
        if count == number + 1 {
            act.take().unwrap()()
        } else {
            Act::Do
        }
    });
}

/// Checks the result of a call that has got a damaged answer.
fn check(
    call: Call,
    settings: Settings,
    plan: &Plan,
    number: usize,
    result: Result<String, TargetError>,
    about: &str,
) {
    let command = plan.seen[number].command;
    let about = format!("{call:?} {command:?} {:?} {about}", settings.dialect);
    // Before 3.1.1 nobody confirms the time that the server has told, and neither
    // some numbers without a meaning.
    let is_open = command == Command::Negotiate && settings.dialect != Dialect::Smb3_1_1;
    let without_clock = |text: &str| text.split("clock").next().unwrap().to_owned();
    match (call.is_unknown_without(command), result) {
        (None, Ok(result)) => assert_eq!(result, plan.result, "{about}"),
        (Some(false), Ok(result)) if is_open => {
            assert_eq!(
                without_clock(&result),
                without_clock(&plan.result),
                "{about}"
            );
        }
        (Some(true), Err(TargetError::Unknown)) => {}
        (
            Some(false),
            Err(
                TargetError::Refused
                | TargetError::NotReachable
                | TargetError::Unprotected
                | TargetError::SignInRefused,
            ),
        ) => {}
        (_, result) => panic!("{about}: {result:?}"),
    }
}

/// Usually every seventh byte is damaged, and with this variable every one. The
/// system remembers every connection for some minutes, so a long run needs a network
/// of its own, for example with `unshare -r -n`.
fn step() -> usize {
    if std::env::var_os("KEEMESH_EVERY_BYTE").is_some() {
        1
    } else {
        7
    }
}

fn damage_every_byte(call: Call, first: usize) {
    let steps = Steps::new("damage_every_byte");
    for settings in settings() {
        let plan = plan(call, settings);
        for (number, length) in plan.lengths.iter().enumerate().skip(first) {
            for place in (number % step()..*length).step_by(step()) {
                let about = format!("byte {place} of {length}");
                let command = plan.seen[number].command;
                steps.next(format!("{call:?} {command:?} {about}"), "begin");
                let server = Server::with(settings, prepare);
                at(&server, number, move || {
                    Act::Damage(Box::new(move |message| message[place] ^= 1 << (place % 8)))
                });
                let mut target = server.target().with_direct_overwriting();
                steps.part("call");
                let result = make(call, &mut target, &User::new());
                steps.part("end");
                check(call, settings, &plan, number, result, &about);
                assert!(server.state().visits.len() <= 1);
            }
        }
    }
}

/// The number of answers of a login that every kind of server gives.
const LOGIN: usize = 4;

#[test]
fn damaged_answers_during_the_login() {
    damage_every_byte(Call::Look, 0);
}

#[test]
fn damaged_answers_while_reading() {
    damage_every_byte(Call::Load, LOGIN);
    damage_every_byte(Call::List, LOGIN);
}

#[test]
fn damaged_answers_while_writing() {
    damage_every_byte(Call::Create, LOGIN);
    damage_every_byte(Call::Overwrite, LOGIN);
}

#[test]
fn damaged_answers_while_renaming_and_deleting() {
    damage_every_byte(Call::Replace, LOGIN);
    damage_every_byte(Call::Rename, LOGIN);
    damage_every_byte(Call::Delete, LOGIN);
}

/// Something else comes instead of an answer.
#[test]
fn answers_that_are_no_messages() {
    /// The ones from here on look like a message at first.
    const FIRST_WITH_A_RIGHT_START: usize = 10;

    let frame = |length: u32, content: &[u8]| [&length.to_be_bytes(), content].concat();
    let too_long = u32::try_from(256 * 1024 + 4 * 1024 + 1).unwrap();
    let compressed = [&b"\xFCSMB"[..], &[0; 100]].concat();
    let garbage = [
        frame(0, b""),
        frame(1, b"\xFE"),
        frame(64, &[0; 64]),
        frame(100, &[0xFE; 100]),
        // More than was asked for, as a number and really there.
        frame(too_long, b"\xFESMB"),
        frame(too_long, &vec![0xFE; too_long.try_into().unwrap()]),
        frame(0x00FF_FFFF, b"\xFESMB"),
        // Another kind of message.
        frame(0x8100_0044, &[0; 68]),
        frame(u32::MAX, &[0xFF; 68]),
        frame(104, &compressed),
        // The start of a message and nothing else.
        frame(64, &[&b"\xFESMB\x40\0"[..], &[0; 58]].concat()),
        frame(52, &[&b"\xFDSMB"[..], &[0; 48]].concat()),
    ];
    let steps = Steps::new("answers_that_are_no_messages");
    for settings in settings() {
        for call in [
            Call::Look,
            Call::Load,
            Call::Create,
            Call::Replace,
            Call::Delete,
        ] {
            let plan = plan(call, settings);
            for number in 0..plan.lengths.len() {
                for (kind, bytes) in garbage.iter().enumerate() {
                    let about = format!("garbage {kind}");
                    let command = plan.seen[number].command;
                    steps.next(format!("{call:?} {command:?} {about}"), "begin");
                    let server = Server::with(settings, prepare);
                    let bytes = bytes.clone();
                    at(&server, number, move || Act::SayAndLeave(bytes));
                    let mut target = server.target();
                    steps.part("call");
                    let result = make(call, &mut target, &User::new());
                    steps.part("end");
                    // Nobody is told that the server is not reachable: it has said
                    // something, and it makes no sense.
                    let is_noticed = match result {
                        Err(TargetError::Refused) => true,
                        // The confirmation of the agreement is missing.
                        Err(TargetError::Unprotected) => command == Command::Ioctl,
                        _ => {
                            kind >= FIRST_WITH_A_RIGHT_START
                                || call.is_unknown_without(command) != Some(false)
                        }
                    };
                    assert!(is_noticed, "{call:?} {about}: {result:?}");
                    check(call, settings, &plan, number, result, &about);
                }
            }
        }
    }
}

/// The connection stays, and nothing but messages comes that nobody has asked for.
/// Nobody listens to them for ever, although the time stands still here.
#[test]
fn a_server_that_talks_without_an_end() {
    use smb2::{msg::header::Header, types::MessageId};

    let mut header = Header::new_request(Command::OplockBreak);
    header.flags.set_response();
    header.message_id = MessageId(u64::MAX);
    let message = [packed(&header), vec![0; 936]].concat();
    let length = u32::try_from(message.len()).unwrap().to_be_bytes();
    let message = [&length[..], &message].concat();
    let messages = message.repeat(400);
    for settings in settings() {
        for call in [Call::Look, Call::Create] {
            let plan = plan(call, settings);
            for number in 0..plan.lengths.len() {
                let server = Server::with(settings, prepare);
                let messages = messages.clone();
                at(&server, number, move || Act::Say(messages));
                let result = make(call, &mut server.target(), &User::new());
                check(call, settings, &plan, number, result, "endless messages");
            }
        }
    }
}

fn number(name: &str) -> Option<u64> {
    Some(std::env::var(name).ok()?.parse().expect("a number"))
}

/// Changes something in an answer. The status stays, or is one of these.
fn alter(answer: &mut Answer, rng: &mut Rng) {
    let statuses = [
        status::SUCCESS,
        status::NO_MORE_FILES,
        status::END_OF_FILE,
        status::INVALID_PARAMETER,
        status::NAME_NOT_FOUND,
        status::NAME_COLLISION,
        status::SESSION_DELETED,
        0x0000_0104,
        0x8000_0005,
        0xC000_0016,
        0xFFFF_FFFF,
    ];
    let commands = [
        Command::Close,
        Command::Read,
        Command::Create,
        Command::Echo,
    ];
    let numbers = [
        0,
        1,
        63,
        64,
        80,
        112,
        255,
        0x7FFF,
        0xFFFF,
        0x7FFF_FFFF,
        u32::MAX,
    ];
    match rng.below(10) {
        0 => answer.status = rng.one_of(&statuses),
        1 => answer.command = rng.one_of(&commands),
        2 => answer.body.truncate(rng.below(answer.body.len() + 1)),
        3 => {
            let more = rng.below(300);
            answer.body.extend((0..more).map(|_| b'a'));
        }
        4..7 => {
            let at = rng.below(answer.body.len().max(4) - 3);
            let number = rng.one_of(&numbers).to_le_bytes();
            let end = answer.body.len().min(at + 4);
            answer.body[at..end].copy_from_slice(&number[..end - at]);
        }
        _ => {
            for _ in 0..=rng.below(3) {
                let at = rng.below(answer.body.len().max(1));
                if let Some(byte) = answer.body.get_mut(at) {
                    *byte = u8::try_from(rng.below(256)).unwrap();
                }
            }
        }
    }
}

/// Usually more than a thousand answers. The variable `KEEMESH_ANSWERS` chooses
/// more, and `KEEMESH_FIRST_SEED` others.
#[test]
fn a_server_that_talks_nonsense() {
    // There are only so many ways to alter a short answer. Of 100,000 altered
    // answers a third has been there before, so not all of them are compared.
    const COMPARED: u64 = 10_000;
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    let seeds = first..first + number("KEEMESH_ANSWERS").unwrap_or(1500);
    let steps = Steps::new("a_server_that_talks_nonsense");
    let plans = ALL.map(|call| {
        settings().map(|settings| {
            steps.next(format!("{call:?}"), "plan");
            plan(call, settings)
        })
    });
    let mut inputs = HashSet::new();
    let mut results: BTreeMap<String, usize> = BTreeMap::new();
    for seed in seeds.clone() {
        let mut rng = Rng::new(seed);
        let (one, other) = (rng.below(ALL.len()), rng.below(3));
        let (call, settings, plan) = (ALL[one], settings()[other], &plans[one][other]);
        let number = rng.below(plan.lengths.len());
        let about = plan.seen[number].command;
        steps.next(format!("{seed}: {call:?} {about:?}"), "begin");
        let server = Server::with(settings, prepare);
        let before = server.state().disk.contents();
        let altered = Arc::new(Mutex::new(None));
        let note = Arc::clone(&altered);
        at(&server, number, move || {
            Act::Alter(Box::new(move |answer| {
                let old = (answer.status, answer.command, answer.body.clone());
                loop {
                    alter(answer, &mut rng);
                    let new = (answer.status, answer.command, answer.body.clone());
                    if new != old {
                        let is_status = new.0 != old.0;
                        *note.lock().unwrap() = Some((new, is_status));
                        break;
                    }
                }
            }))
        });
        let mut target = server.target().with_direct_overwriting();
        steps.part("call");
        let result = make(call, &mut target, &User::new());
        steps.part("end");
        let ((status, command, body), is_status) = altered.lock().unwrap().take().unwrap();
        if seed - first < COMPARED {
            inputs.insert((status, format!("{command:?}"), body, one, other, number));
        }

        // What has happened is known, or it is said that it is not.
        let is_same = server.state().disk.contents() == before;
        let is_certain = matches!(&result, Err(error) if *error != TargetError::Unknown);
        assert!(
            !is_certain || is_same || is_status,
            "{seed}: {call:?} {result:?}"
        );
        assert!(server.state().visits.len() <= 1, "{seed}");
        if plan.seen[number].command == Command::Negotiate {
            // It has said itself that it cannot encrypt.
            let mut state = server.state();
            state.faults.retain(|fault| !fault.ends_with(NOT_ENCRYPTED));
        }
        let result = result.map_or_else(|error| error.code().to_owned(), |_| "ok".to_owned());
        *results.entry(result).or_default() += 1;
        drop(target);
    }
    let count = seeds.end - seeds.start;
    // The answers really differ, and they lead to more than one result.
    let compared = usize::try_from(count.min(COMPARED)).unwrap();
    assert!(
        inputs.len() * 10 > compared * 8,
        "{} of {compared}",
        inputs.len()
    );
    assert!(results.len() > 4 || count < 1000, "{results:?}");
    println!("{results:?}");
}
