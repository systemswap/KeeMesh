//! A WebDAV server that asks who is there, for the setup and the syncs of a central
//! file.

use std::{
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use base64::{Engine, prelude::BASE64_STANDARD};

use super::{
    disk::{Disk, Quirks, Turns},
    server::Server,
    support::{
        certificate::{Identity, Version},
        http::{Answer, Request},
    },
};

pub(crate) const USER: &str = "maria";
pub(crate) const LOGIN: &str = "a long word for the server";

/// How a server asks who is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    Readable,
    Checksum,
}

/// How a connection to a server ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line {
    Good,
    /// It is lost in the middle of the next file that is sent.
    FailsInAFile,
    Lost,
}

/// What a server does before it looks at its files.
pub(crate) struct Door {
    pub(crate) asks: Asks,
    pub(crate) password: &'static str,
    /// The path that leads to the folder with the files.
    pub(crate) root: &'static str,
    /// An answer to every request.
    pub(crate) says: Option<Answer>,
    pub(crate) line: Line,
    /// Is told of every request before the answer.
    pub(crate) watch: Box<dyn FnMut(&Request) + Send>,
}

/// A server for WebDAV.
pub(crate) struct Dav {
    pub(crate) server: Server,
    pub(crate) disk: Arc<Mutex<Disk>>,
    door: Arc<Mutex<Door>>,
    pub(crate) logins: Arc<AtomicUsize>,
    pub(crate) readable: Arc<AtomicUsize>,
}

impl Dav {
    /// The server has the time of this computer, or is so far ahead of it.
    pub(crate) fn new(
        identity: Option<&Identity>,
        quirks: Quirks,
        ahead: impl Fn() -> Duration + Send + Sync + 'static,
    ) -> Self {
        let disk = Disk::new(quirks);
        disk.lock().unwrap().time = Some(Arc::new(move || {
            let passed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            let now = passed.unwrap() + ahead();
            i64::try_from(now.as_secs()).unwrap()
        }));
        let door = Arc::new(Mutex::new(Door {
            asks: Asks::Readable,
            password: LOGIN,
            root: "/dav/",
            says: None,
            line: Line::Good,
            watch: Box::new(|_| {}),
        }));
        let (logins, readable) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let encryption = identity.map(|identity| identity.server(Version::Tls13));
        let act = {
            let (disk, door) = (Arc::clone(&disk), Arc::clone(&door));
            let (logins, readable) = (Arc::clone(&logins), Arc::clone(&readable));
            move |request: &mut Request| {
                let mut door = door.lock().unwrap();
                let was_good = door.line != Line::Lost;
                if request.method == "PUT" && door.line == Line::FailsInAFile {
                    request.content.truncate(request.content.len() / 2);
                    door.line = Line::Lost;
                }
                let is_answered = door.line != Line::Lost;
                if !was_good {
                    return None;
                }
                (door.watch)(request);
                if let Some(login) = request.header("Authorization") {
                    logins.fetch_add(1, Ordering::SeqCst);
                    readable.fetch_add(usize::from(login.starts_with("Basic")), Ordering::SeqCst);
                }
                let answer = door.answer(request, &disk);
                is_answered.then_some(answer)
            }
        };
        let turns = quirks.keeps_halves.then(Turns::default);
        let server = Server::new(encryption, move |visit| {
            let _turn = turns.as_ref().map(|turns| turns.wait(visit.number));
            if let Some((mut request, is_whole)) = visit.arrived_at(quirks.keeps_halves)
                && let Some(answer) = act(&mut request)
                && is_whole
            {
                answer.send(&mut *visit.stream);
            }
        });
        Self {
            server,
            disk,
            door,
            logins,
            readable,
        }
    }

    pub(crate) fn door(&self) -> MutexGuard<'_, Door> {
        self.door.lock().unwrap()
    }

    /// The address that the user types.
    pub(crate) fn typed(&self, scheme: &str) -> String {
        format!("{scheme}127.0.0.1:{}", self.server.port())
    }

    /// How many requests had a login since the last question.
    pub(crate) fn logins(&self) -> usize {
        self.logins.swap(0, Ordering::SeqCst)
    }
}

impl Door {
    fn answer(&self, request: &Request, disk: &Mutex<Disk>) -> Answer {
        if let Some(answer) = &self.says {
            return answer.clone();
        }
        let refusal = Answer::new(401).with(
            "WWW-Authenticate",
            match self.asks {
                Asks::Readable => "Basic realm=\"files\"",
                Asks::Checksum => "Digest realm=\"files\", qop=\"auth\", nonce=\"abc\"",
            },
        );
        let Some(login) = request.header("Authorization") else {
            return refusal;
        };
        let is_right = match self.asks {
            Asks::Readable => {
                let text = BASE64_STANDARD.encode(format!("{USER}:{}", self.password));
                login == format!("Basic {text}")
            }
            // What is in it is checked in the tests of `keemesh-sync`.
            Asks::Checksum => login.starts_with("Digest ") && !login.contains(self.password),
        };
        if !is_right {
            return refusal;
        }
        const FOLDER: &str = "/my%20folder/";
        let Some(rest) = request.path.strip_prefix(self.root) else {
            return Answer::new(404);
        };
        let mut inner = request.clone();
        inner.path = format!("{FOLDER}{rest}");
        for (_, value) in &mut inner.headers {
            *value = value.replacen(self.root, FOLDER, 1);
        }
        let mut answer = disk.lock().unwrap().answer(&inner);
        if request.method == "PROPFIND" {
            let text = String::from_utf8(answer.content).unwrap();
            answer.content = text.replace(FOLDER, self.root).into_bytes();
        }
        answer
    }
}
