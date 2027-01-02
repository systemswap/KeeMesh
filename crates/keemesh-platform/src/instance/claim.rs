//! How a start of the program goes on: the lock decides whether it runs, and through an
//! endpoint the running program hears what further starts ask for (CFG-06).
//!
//! The endpoint is a part of the system that two programs of one computer can talk
//! through. Each platform has its own, in its module `endpoint`.

#[cfg(test)]
mod tests;

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{Sender, channel},
    thread,
    time::{Duration, Instant},
};

use super::message::{self, Answer, Fault};
#[cfg(target_os = "linux")]
use crate::linux::endpoint;
#[cfg(windows)]
use crate::windows::endpoint;
use crate::{
    Handover, Instance, Request, Start, StartError,
    files::{LockFile, is_in_use},
};

use endpoint::{Connection, Endpoint, Environment, Visitors};

/// The file in the folder of the configuration whose lock decides which program uses
/// it.
const LOCK: &str = "instance.lock";

/// How long a start waits for the program that runs. That one can have been
/// started a moment ago and still be on its way to its window, or be on its
/// way to its end.
const PATIENCE: Duration = Duration::from_secs(15);

/// How long the running program waits for a request once somebody has
/// connected. It is sent at once, so this is much. Meanwhile others wait.
const LISTENING: Duration = Duration::from_secs(2);

/// Until the next attempt, and until the next connection is taken after an
/// error such as too many open files.
const PAUSE: Duration = Duration::from_millis(20);

/// Where the claim is made and how long everything may take.
#[derive(Debug, Clone)]
struct Surroundings {
    lock: PathBuf,
    environment: Environment,
    patience: Duration,
    listening: Duration,
}

/// See [`crate::claim`].
pub(super) fn claim(folder: &Path, request: &Request) -> Result<Start, StartError> {
    let surroundings = Surroundings {
        lock: folder.join(LOCK),
        environment: Environment::of_system(),
        patience: PATIENCE,
        listening: LISTENING,
    };
    surroundings.claim(request)
}

/// Why a request was not taken over.
enum Failure {
    /// It can be different the next time: the other program has just started,
    /// is about to end or has crashed.
    Passing,
    /// It stays like that.
    Lasting(StartError),
}

impl Surroundings {
    fn claim(&self, request: &Request) -> Result<Start, StartError> {
        let until = Instant::now() + self.patience;
        // The lock is asked again and again as well: as soon as the other
        // program is gone, this one takes its place.
        loop {
            match LockFile::lock(&self.lock) {
                Ok(lock) => return Ok(Start::First(self.run(lock))),
                Err(error) if is_in_use(&error) => match self.hand_over(request, until) {
                    Ok(()) => return Ok(Start::HandedOver),
                    Err(Failure::Lasting(error)) => return Err(error),
                    Err(Failure::Passing) => {}
                },
                Err(_) => return Ok(Start::First(Instance::alone())),
            }
            if Instant::now() >= until {
                return Err(StartError::NoAnswer);
            }
            thread::sleep(PAUSE);
        }
    }

    /// Makes the program that holds the lock available for others. If that is
    /// not possible, it runs all the same, and it stays the only one.
    fn run(&self, lock: LockFile) -> Instance {
        let (sender, handovers) = channel();
        let claim = Claim {
            _endpoint: self.listen(sender).ok(),
            _lock: lock,
        };
        Instance::with_claim(claim, handovers)
    }

    fn listen(&self, sender: Sender<Handover>) -> io::Result<Endpoint> {
        let (endpoint, visitors) = self.environment.listen(&self.lock)?;
        let here = self.clone();
        thread::Builder::new()
            .name("further starts".to_owned())
            .spawn(move || here.serve(visitors, &sender))?;
        Ok(endpoint)
    }
}

/// What the running program holds as long as it runs.
///
/// The endpoint goes first. Its name belongs to the program that holds the lock. Whoever
/// has connected and has no answer yet sees that the connection is gone, and tries again.
#[derive(Debug)]
pub(super) struct Claim {
    _endpoint: Option<Endpoint>,
    _lock: LockFile,
}

/// Nobody takes requests any more.
struct IsOver;

impl Surroundings {
    /// Takes one request after the other, until the claim ends.
    fn serve(&self, visitors: Visitors, handovers: &Sender<Handover>) {
        for visitor in visitors {
            match visitor.map(|connection| self.receive(connection, handovers)) {
                Ok(Ok(())) => {}
                Ok(Err(IsOver)) => return,
                Err(_) => thread::sleep(PAUSE),
            }
        }
    }

    fn receive(&self, connection: Connection, handovers: &Sender<Handover>) -> Result<(), IsOver> {
        let mut source = connection.until(Instant::now() + self.listening);
        match message::read_request(&mut source) {
            Ok(request) => {
                let handover = Handover::new(request, move |is_taken| {
                    let answer = if is_taken {
                        Answer::Taken
                    } else {
                        Answer::Ending
                    };
                    reply(&connection, answer);
                });
                // If nobody takes it, it comes back and is answered at its
                // end.
                handovers.send(handover).map_err(|_| IsOver)?;
            }
            Err(Fault::NotUnderstood) => reply(&connection, Answer::NotUnderstood),
            // Whoever has gone or says nothing gets no answer.
            Err(Fault::Lost) => {}
        }
        Ok(())
    }

    /// Gives the request to the running program and waits for its answer.
    fn hand_over(&self, request: &Request, until: Instant) -> Result<(), Failure> {
        let message = message::request(request).map_err(Failure::Lasting)?;
        let connection = self.environment.connect(&self.lock);
        let connection = connection.map_err(|_| Failure::Passing)?;
        let mut stream = connection.until(until);
        // The other side may have refused it after the first bytes. Then this
        // fails, but there is an answer.
        let _ = stream.write_all(&message);
        match message::read_answer(&mut stream) {
            Some(Answer::Taken) => Ok(()),
            Some(Answer::NotUnderstood) => Err(Failure::Lasting(StartError::OtherVersion)),
            Some(Answer::Ending) | None => Err(Failure::Passing),
        }
    }
}

fn reply(connection: &Connection, answer: Answer) {
    // It always has room in the memory of the system. The period is only for
    // a partner that has filled it by other means.
    let mut stream = connection.until(Instant::now() + LISTENING);
    // Whoever does not wait for it any more has given up.
    let _ = stream.write_all(&message::answer(answer));
}
