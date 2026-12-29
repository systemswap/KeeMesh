//! Central files on servers: the setup step by step, and the syncs after it. The
//! servers are those of the tests of `keemesh-sync`.

mod real;
mod setup;
mod smb;
mod syncs;

use core::fmt;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use keemesh_core::{model::Uuid, secret::SecretText};
use keemesh_platform::testing::{MemorySecrets, StoreState};
use keemesh_sync::{target::TargetError, tls::CertificateFingerprint};

use sha2::Digest;

use super::*;
use crate::{
    JobControl,
    testing::webdav::{
        disk::{Disk, Quirks},
        server::Server,
        support::{
            certificate::{Identity, Text, Version},
            http::{Answer, Request},
        },
    },
};

const USER: &str = "maria";
const LOGIN: &str = "a long word for the server";

/// How a server asks who is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    Readable,
    Checksum,
}

/// What a server does before it looks at its files.
struct Door {
    asks: Asks,
    password: &'static str,
    /// The path that leads to the folder with the files.
    root: &'static str,
    /// An answer to every request.
    says: Option<Answer>,
    /// Is told of every request before the answer.
    watch: Box<dyn FnMut(&Request) + Send>,
}

/// A server for WebDAV.
struct Dav {
    server: Server,
    disk: Arc<Mutex<Disk>>,
    door: Arc<Mutex<Door>>,
    logins: Arc<AtomicUsize>,
    readable: Arc<AtomicUsize>,
}

impl Dav {
    fn new(family: &Family, identity: Option<&Identity>) -> Self {
        Self::with(family, identity, Quirks::default())
    }

    fn with(family: &Family, identity: Option<&Identity>, quirks: Quirks) -> Self {
        let disk = Disk::new(quirks);
        // The server has the right time.
        let clock = Arc::clone(&family.clock);
        disk.lock().unwrap().time = Some(Arc::new(move || {
            let passed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            let now = passed.unwrap() + *clock.lock().unwrap();
            i64::try_from(now.as_secs()).unwrap()
        }));
        let door = Arc::new(Mutex::new(Door {
            asks: Asks::Readable,
            password: LOGIN,
            root: "/dav/",
            says: None,
            watch: Box::new(|_| {}),
        }));
        let (logins, readable) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let encryption = identity.map(|identity| identity.server(Version::Tls13));
        let act = {
            let (disk, door) = (Arc::clone(&disk), Arc::clone(&door));
            let (logins, readable) = (Arc::clone(&logins), Arc::clone(&readable));
            move |request: &Request| {
                let mut door = door.lock().unwrap();
                (door.watch)(request);
                if let Some(login) = request.header("Authorization") {
                    logins.fetch_add(1, Ordering::SeqCst);
                    readable.fetch_add(usize::from(login.starts_with("Basic")), Ordering::SeqCst);
                }
                door.answer(request, &disk)
            }
        };
        let server = Server::new(encryption, move |visit| {
            if let Some(request) = visit.request() {
                act(&request).send(&mut *visit.stream);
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

    fn door(&self) -> std::sync::MutexGuard<'_, Door> {
        self.door.lock().unwrap()
    }

    /// The address that the user types.
    fn typed(&self, scheme: &str) -> String {
        format!("{scheme}127.0.0.1:{}", self.server.port())
    }

    /// How many requests had a login since the last question.
    fn logins(&self) -> usize {
        self.logins.swap(0, Ordering::SeqCst)
    }

    fn titles(&self, name: &str) -> Vec<String> {
        let disk = self.disk.lock().unwrap();
        let folder = TestFolder::new();
        let file = folder.path().join("copy.kdbx");
        fs::write(&file, disk.get(name).unwrap()).unwrap();
        sorted_titles_in(&file)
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

/// What the user types for a server.
fn entry(address: &str, path: &str) -> ServerEntry {
    ServerEntry {
        address: address.to_owned(),
        other_address: String::new(),
        path: path.to_owned(),
        user: USER.to_owned(),
    }
}

fn fingerprint(identity: &Identity) -> CertificateFingerprint {
    let sum = sha2::Sha256::digest(&identity.certificate);
    let text: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
    CertificateFingerprint::parse(&text).unwrap()
}

fn secret(text: &str) -> SecretText {
    text.to_owned().into()
}

/// The user agrees to everything and signs in with the right password.
fn set_up(setup: &mut ServerSetup, password: &str) -> CheckedPlace {
    let control = JobControl::default();
    for concern in setup.look(&control).unwrap() {
        setup.agree(&concern);
    }
    if let Some(concern) = setup.sign_in(&secret(password), &control).unwrap() {
        setup.agree(&concern);
    }
    setup.finish().unwrap()
}

/// The devices of these tests keep their passwords in this store.
struct Home {
    family: Family,
    store: MemorySecrets,
    is_real: bool,
}

impl Home {
    fn new() -> Self {
        let family = Family::new();
        breaks::set_clock(Some(Arc::clone(&family.clock)));
        Self {
            family,
            store: MemorySecrets::default(),
            is_real: false,
        }
    }

    /// The breaks are not skipped.
    fn new_with_real_breaks() -> Self {
        let home = Self::new();
        breaks::set_clock(None);
        Self {
            is_real: true,
            ..home
        }
    }

    fn device(&self, name: &str) -> Device {
        let mut device = self.family.device(name, &[]);
        if self.is_real {
            device.clock = None;
        }
        device.sign_ins = self.sign_ins();
        device
    }

    fn sign_ins(&self) -> Arc<SignIns> {
        Arc::new(SignIns::new(Arc::new(self.store.clone())))
    }

    /// The program ends and starts again, with the same configuration and the same
    /// store.
    fn restart(&self, device: &mut Device) {
        super::chosen::restart(device, &self.family);
        device.sign_ins = self.sign_ins();
    }

    fn configuration(&self) -> String {
        fs::read_to_string(self.family.folder.path().join("config/config.json")).unwrap()
    }
}

/// The device uses the place, and the password is kept in the store of the system.
fn use_place(device: &mut Device, checked: CheckedPlace, password: &str) -> TargetId {
    let id = device
        .config
        .add_checked_target(&device.path, checked)
        .unwrap();
    device.sign_ins.enter(id, secret(password));
    let kept = Uuid::new_random().unwrap();
    device
        .config
        .change_server(&device.path, id, |server| server.secret = Some(kept));
    device.sign_ins.keep(id, kept).unwrap();
    id
}
