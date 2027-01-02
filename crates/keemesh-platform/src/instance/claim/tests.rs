//! Several starts of the program in folders of a test, with real connections.

use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio},
    sync::{
        Barrier, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::*;
use crate::{StartMark, testing::TestFolder};

/// Longer than a computer with much other work needs for anything here.
const LONG: Duration = Duration::from_secs(300);
/// For a partner of whom nothing comes, however long one waits.
const SHORT: Duration = Duration::from_millis(300);

fn surroundings(folder: &Path) -> Surroundings {
    Surroundings {
        lock: folder.join("config").join(LOCK),
        environment: Environment::in_folder(folder),
        patience: LONG,
        listening: LONG,
    }
}

fn file(name: &str) -> Request {
    let folder = if cfg!(windows) {
        r"C:\databases"
    } else {
        "/databases"
    };
    Request {
        files: vec![Path::new(folder).join(name)],
        mark: None,
    }
}

#[track_caller]
fn first(start: Result<Start, StartError>) -> Instance {
    match start {
        Ok(Start::First(instance)) => instance,
        other => panic!("it is not the first one: {other:?}"),
    }
}

impl Surroundings {
    #[track_caller]
    fn first(&self) -> Instance {
        first(self.claim(&Request::default()))
    }

    fn connect(&self) -> Connection {
        // The running program may just be taking somebody else.
        loop {
            match self.environment.connect(&self.lock) {
                Ok(connection) => return connection,
                Err(_) => thread::sleep(PAUSE),
            }
        }
    }

    /// Another program that has the lock and does with every connection what
    /// the test wants.
    fn with_partner(&self, partner: impl Fn(Connection) + Send + 'static) -> Claim {
        let lock = LockFile::lock(&self.lock).unwrap();
        let (endpoint, visitors) = self.environment.listen(&self.lock).unwrap();
        thread::spawn(move || visitors.flatten().for_each(partner));
        Claim {
            _endpoint: Some(endpoint),
            _lock: lock,
        }
    }

    #[track_caller]
    fn fails_with(&self, expected: StartError) {
        let result = self.claim(&file("one.kdbx"));
        assert_eq!(result.map(|start| format!("{start:?}")), Err(expected));
    }

    /// Another start reaches this program.
    fn is_reached(&self, instance: &mut Instance) {
        let second = self.clone();
        let second = thread::spawn(move || second.claim(&file("one.kdbx")));
        let handover = instance.handovers().next().unwrap();
        assert!(*handover.request() == file("one.kdbx"));
        handover.accept();
        assert!(matches!(second.join().unwrap(), Ok(Start::HandedOver)));
    }
}

#[test]
fn the_second_start_hands_over_and_ends() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let mut instance = here.first();
    let request = Request {
        files: [file("one.kdbx").files, file("tw\u{F6}.kdbx").files].concat(),
        mark: StartMark::new("mark_TIME5"),
    };
    let (asked, second) = (request.clone(), here.clone());
    let second = thread::spawn(move || second.claim(&asked));
    let handover = instance.handovers().next().unwrap();
    assert!(*handover.request() == request);
    assert!(!second.is_finished(), "it waits for the answer");
    handover.accept();
    assert!(matches!(second.join().unwrap(), Ok(Start::HandedOver)));
}

#[test]
fn whoever_is_refused_takes_the_place_as_soon_as_it_is_free() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let mut instance = here.first();
    let second = here.clone();
    let second = thread::spawn(move || second.claim(&file("one.kdbx")));
    // The program is about to end, and says so more than once.
    let mut handovers = instance.handovers();
    for _ in 0..3 {
        drop(handovers.next().unwrap());
    }
    assert!(!second.is_finished(), "the configuration is still in use");
    drop(instance);
    let mut second = first(second.join().unwrap());
    here.is_reached(&mut second);
}

/// All starts at the same moment: one of them runs and gets the requests of
/// all others.
#[test]
fn of_many_starts_at_once_one_is_the_first() {
    const STARTS: usize = 6;
    for round in 0..150 {
        let folder = TestFolder::new();
        let (here, together) = (surroundings(folder.path()), Barrier::new(STARTS));
        let mut opened: Vec<PathBuf> = thread::scope(|scope| {
            let start = |number: usize| {
                let (here, together) = (&here, &together);
                move || {
                    let own = file(&format!("{number}.kdbx"));
                    together.wait();
                    let Start::First(mut instance) = here.claim(&own).unwrap() else {
                        return None;
                    };
                    let mut opened = own.files;
                    for handover in instance.handovers().take(STARTS - 1) {
                        opened.extend(handover.request().files.iter().cloned());
                        handover.accept();
                    }
                    Some(opened)
                }
            };
            let starts: Vec<_> = (0..STARTS)
                .map(|number| scope.spawn(start(number)))
                .collect();
            let firsts = starts.into_iter().filter_map(|start| start.join().unwrap());
            let firsts: Vec<_> = firsts.collect();
            assert_eq!(firsts.len(), 1, "round {round}");
            firsts.concat()
        });
        opened.sort();
        let all = (0..STARTS).map(|number| file(&format!("{number}.kdbx")).files);
        assert_eq!(opened, all.collect::<Vec<_>>().concat(), "round {round}");
    }
}

/// Programs start and end all the time. Whatever moment a start meets, its
/// request is taken over, or it runs itself; and there are never two that run.
#[test]
fn no_request_is_lost_while_programs_end() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let (is_running, opened) = (AtomicBool::new(false), Mutex::new(Vec::new()));
    let note = |request: &Request| opened.lock().unwrap().extend(request.files.iter().cloned());
    thread::scope(|scope| {
        for worker in 0..6 {
            let (here, is_running, note) = (&here, &is_running, &note);
            scope.spawn(move || {
                for number in 0..150 {
                    let own = file(&format!("{worker}-{number}.kdbx"));
                    let Start::First(mut instance) = here.claim(&own).unwrap() else {
                        continue;
                    };
                    assert!(!is_running.swap(true, Ordering::SeqCst), "two run");
                    note(&own);
                    let handovers = instance.handovers();
                    // It takes a few and then ends without looking whether
                    // there are more.
                    for handover in handovers.0.iter().flat_map(|all| all.try_iter()).take(2) {
                        note(handover.request());
                        handover.accept();
                    }
                    is_running.store(false, Ordering::SeqCst);
                    drop(instance);
                }
            });
        }
    });
    let mut opened = opened.into_inner().unwrap();
    opened.sort();
    opened.dedup();
    assert_eq!(opened.len(), 6 * 150);
}

/// A program that is killed cannot tidy up.
#[test]
fn a_crash_leaves_nothing_in_the_way() {
    const INSIDE: &str = "KEEMESH_TEST_CRASH";
    if let Some(folder) = std::env::var_os(INSIDE) {
        let _instance = surroundings(Path::new(&folder)).first();
        // A line of its own, whatever the test program has written before.
        #[allow(clippy::print_stdout)]
        {
            println!("\nruns");
        }
        loop {
            thread::park();
        }
    }
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let mut other = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("instance::claim::tests::a_crash_leaves_nothing_in_the_way")
        .env(INSIDE, folder.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(other.stdout.take().unwrap()).lines();
    assert!(lines.map(Result::unwrap).any(|line| line == "runs"));
    assert!(is_in_use(&LockFile::lock(&here.lock).unwrap_err()));
    drop(here.connect());
    other.kill().unwrap();
    other.wait().unwrap();

    here.is_reached(&mut here.first());
}

#[test]
fn a_partner_who_says_nothing_or_lies_is_given_up() {
    let whole = message::answer(Answer::Taken);
    let answers: [&[u8]; 5] = [
        b"",
        b"HTTP/1.1 200 OK\r\n",
        // Half an answer, and one that does not exist.
        &whole[..8],
        b"KeeMesh\n\x09",
        b"KeeMesh\n\0",
    ];
    for answer in answers {
        for closes in [true, false] {
            let folder = TestFolder::new();
            let here = Surroundings {
                patience: SHORT,
                ..surroundings(folder.path())
            };
            let (keep, _kept) = channel();
            let answer = answer.to_owned();
            let _claim = here.with_partner(move |connection| {
                let _ = connection.until(Instant::now() + LONG).write_all(&answer);
                if !closes {
                    let _ = keep.send(connection);
                }
            });
            here.fails_with(StartError::NoAnswer);
        }
    }
}

/// The program that runs cannot be reached: that is no reason to be a second
/// one.
#[test]
fn a_lock_without_an_endpoint_counts() {
    let folder = TestFolder::new();
    let here = Surroundings {
        patience: SHORT,
        ..surroundings(folder.path())
    };
    let _lock = LockFile::lock(&here.lock).unwrap();
    here.fails_with(StartError::NoAnswer);
}

#[test]
fn another_version_is_reported_at_once() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let _claim = here.with_partner(|connection| reply(&connection, Answer::NotUnderstood));
    here.fails_with(StartError::OtherVersion);
}

#[test]
fn what_cannot_be_handed_over_is_reported_at_once() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let _instance = here.first();
    let relative = Request {
        files: vec!["one.kdbx".into()],
        mark: None,
    };
    let error = here.claim(&relative).unwrap_err();
    assert_eq!(error, StartError::UnknownFolder);
}

/// Sends the beginning of a request and then hardly anything.
#[test]
fn nobody_can_keep_the_running_program_busy() {
    let folder = TestFolder::new();
    let here = Surroundings {
        listening: SHORT,
        ..surroundings(folder.path())
    };
    let mut instance = here.first();
    let request = message::request(&file("long.kdbx")).unwrap();
    let is_over = AtomicBool::new(false);
    thread::scope(|scope| {
        let _silent = here.connect();
        let slow = here.connect();
        let (is_over, here) = (&is_over, &here);
        scope.spawn(move || {
            let mut slow = slow.until(Instant::now() + LONG);
            slow.write_all(&request[..12]).unwrap();
            slow.write_all(&1_000_000_u32.to_le_bytes()).unwrap();
            while !is_over.load(Ordering::Relaxed) && slow.write_all(b"x").is_ok() {
                thread::sleep(Duration::from_millis(5));
            }
        });
        here.is_reached(&mut instance);
        is_over.store(true, Ordering::Relaxed);
    });
}

#[test]
fn the_running_program_refuses_what_it_does_not_understand() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let _instance = here.first();
    let request = message::request(&file("one.kdbx")).unwrap();
    let mut large = request.clone();
    let length = u32::try_from(message::LARGEST).unwrap() + 1;
    large[12..16].copy_from_slice(&length.to_le_bytes());
    // More than the memory of the system for a connection.
    large.resize(4 * message::LARGEST, b'x');
    let mut newer = request.clone();
    newer[8] += 1;
    for (name, message) in [("large", large), ("newer", newer)] {
        let connection = here.connect();
        let mut stream = connection.until(Instant::now() + LONG);
        // The other side does not read it to the end.
        let _ = stream.write_all(&message);
        let answer = message::read_answer(&mut stream);
        assert_eq!(answer, Some(Answer::NotUnderstood), "{name}");
    }
}

/// The running program belongs to somebody else, as far as this start knows.
#[test]
fn other_users_learn_nothing() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let (sender, received) = channel();
    let _claim = here.with_partner(move |connection| {
        let mut all = Vec::new();
        let _ = connection
            .until(Instant::now() + LONG)
            .read_to_end(&mut all);
        let _ = sender.send(all);
    });
    let stranger = Surroundings {
        environment: here.environment.clone().of_somebody_else(),
        patience: SHORT,
        ..here
    };
    stranger.fails_with(StartError::NoAnswer);
    let received = received.recv_timeout(LONG).unwrap();
    assert!(received.is_empty());
}

#[test]
fn configurations_do_not_know_each_other() {
    let folder = TestFolder::new();
    let here = surroundings(folder.path());
    let there = Surroundings {
        lock: folder.path().join("another").join(LOCK),
        ..here.clone()
    };
    let (mut one, mut two) = (here.first(), there.first());
    there.is_reached(&mut two);
    here.is_reached(&mut one);
}

/// Without a lock there is no claim, and the program runs as it always did.
#[test]
fn where_nothing_can_be_locked_every_start_is_the_first() {
    let folder = TestFolder::new();
    std::fs::write(folder.path().join("file"), "text").unwrap();
    let here = Surroundings {
        lock: folder.path().join("file").join("config").join(LOCK),
        ..surroundings(folder.path())
    };
    let (mut one, _two) = (here.first(), here.first());
    assert_eq!(one.handovers().count(), 0);
}

/// The public way to the same: with the user and the periods of the system.
#[test]
fn a_claim_is_for_one_program() {
    let folder = TestFolder::new();
    let mut instance = first(crate::claim(folder.path(), &Request::default()));
    let handovers = instance.handovers();
    let answer = thread::spawn(move || handovers.take(1).for_each(Handover::accept));
    let second = crate::claim(folder.path(), &file("one.kdbx"));
    assert!(matches!(second, Ok(Start::HandedOver)), "{second:?}");
    answer.join().unwrap();
}
