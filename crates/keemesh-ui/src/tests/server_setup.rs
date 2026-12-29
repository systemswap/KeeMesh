//! A central file on a server, from the tiles to the first sync (NET-02, NET-03,
//! NET-11 to NET-14, NET-24).

use std::{
    fs,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

use keemesh_platform::testing::{MemorySecrets, TestFolder};
use keemesh_service::sync::ServerKind;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, Setup},
    central::state,
    fingers::DESKTOP,
    webdav::{
        disk::Quirks,
        door::{Asks, Dav, LOGIN, USER},
        support::certificate::{Identity, Text},
    },
};
use crate::generated::{
    CentralSetup, Command, DatabaseSettings, Dialog, Page, SecretFields, SetupStep, Shell,
    StartPage, SyncInfo,
};

/// Several starts of the program on the same device, and a server.
pub(super) struct Home {
    pub(super) folder: Arc<TestFolder>,
    pub(super) secrets: MemorySecrets,
    pub(super) dav: Dav,
    pub(super) fingerprint: String,
}

impl Home {
    pub(super) fn new() -> Self {
        Self::with(true)
    }

    pub(super) fn with(is_encrypted: bool) -> Self {
        let identity = Identity::alone(&Text::default());
        Self {
            folder: Arc::new(TestFolder::new()),
            secrets: MemorySecrets::default(),
            dav: Dav::new(is_encrypted.then_some(&identity), Quirks::default(), || {
                Duration::ZERO
            }),
            fingerprint: identity.fingerprint().to_string(),
        }
    }

    pub(super) fn start(&self) -> Bench {
        self.start_in(None)
    }

    pub(super) fn start_in(&self, language: Option<&'static str>) -> Bench {
        let setup = Setup {
            secrets: self.secrets.clone(),
            language,
            ..Setup::default()
        };
        Bench::with(Arc::clone(&self.folder), setup)
    }

    /// Runs the program once more, in a thread as a window needs it.
    pub(super) fn start_again(&self, act: impl FnOnce(&Bench, &Self) + Send) {
        std::thread::scope(|scope| {
            let done = scope.spawn(|| act(&self.start(), self)).join();
            if let Err(panic) = done {
                std::panic::resume_unwind(panic);
            }
        });
    }

    /// The fields for the folder that the server has.
    pub(super) fn fill(&self, bench: &Bench, password: &str) {
        bench.enter(
            "Address of the server",
            &format!("{}/dav", self.dav.typed("")),
        );
        bench.enter("User name", USER);
        bench.type_password("Password", password);
    }

    /// A database whose central file is on the server and in sync. Its page is
    /// shown.
    pub(super) fn synced(&self, bench: &Bench) {
        bench.create_database("Example");
        bench.add_entry("Mail");
        open_fields(bench, "Choose place…");
        self.fill(bench, LOGIN);
        bench.press("Connect");
        assert_eq!(step(bench), Some(SetupStep::Concern));
        bench.press("Use this certificate");
        choose_file(bench);
        assert_eq!((step(bench), &*state(bench)), (None, "synced"));
        self.dav.logins();
    }

    pub(super) fn configuration(&self) -> String {
        fs::read_to_string(self.folder.path().join("config/config.json")).unwrap()
    }
}

pub(super) fn open_fields(bench: &Bench, button: &str) {
    bench.run(Command::DatabaseSettings);
    bench.press(button);
    bench.press("WebDAV");
}

/// Chooses the file of these tests on the page with the folders, or creates it.
pub(super) fn choose_file(bench: &Bench) {
    assert_eq!(step(bench), Some(SetupStep::Folders));
    if page(bench).get_creates() {
        bench.enter("Name of the new central KDBX", "Shared.kdbx");
        bench.press("Create it here");
    } else {
        bench.select_on_top("Shared.kdbx");
        bench.press("Use this file");
    }
}

pub(super) fn page(bench: &Bench) -> CentralSetup<'_> {
    bench.window.global::<CentralSetup>()
}

/// The step that is shown, or `None` without the dialog.
pub(super) fn step(bench: &Bench) -> Option<SetupStep> {
    let is_open = bench.window.global::<Shell>().get_dialog() == Dialog::CentralSetup;
    is_open.then(|| page(bench).get_step())
}

/// The field with a problem, and the code.
pub(super) fn problem(bench: &Bench) -> [String; 2] {
    let page = page(bench);
    [page.get_problem_field().into(), page.get_problem().into()]
}

pub(super) fn info(bench: &Bench) -> SyncInfo {
    bench.window.global::<DatabaseSettings>().get_sync()
}

#[test]
fn every_way_to_a_central_file_begins_with_the_tiles() {
    let home = Home::new();
    let bench = home.start();
    let places = || {
        assert_eq!(step(&bench), Some(SetupStep::Places));
        page(&bench)
            .get_places()
            .iter()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    bench.press("Load central database");
    let mut all = vec!["file".to_owned()];
    all.extend(ServerKind::ALL.iter().map(|kind| kind.code().to_owned()));
    assert_eq!(places(), all);
    for name in [
        "File or folder",
        "WebDAV",
        "SMB (Windows share)",
        "Nextcloud",
        "ownCloud",
    ] {
        assert!(bench.is_enabled(name), "{name}");
    }
    bench.press("Cancel");
    bench.create_database("Example");
    bench.run(Command::DatabaseSettings);
    for (button, creates) in [("Choose file…", false), ("Choose place…", true)] {
        bench.press(button);
        assert_eq!(places(), all);
        assert_eq!(page(&bench).get_creates(), creates);
        bench.key(Key::Escape);
        assert_eq!(step(&bench), None);
    }
}

#[test]
fn the_keyboard_reaches_every_tile() {
    let home = Home::new();
    let bench = home.start();
    bench.press("Load central database");
    bench.key(Key::Tab);
    bench.key(Key::Tab);
    bench.key(Key::Return);
    assert_eq!(page(&bench).get_place(), "webdav");
    // The first field has the keyboard.
    bench.type_text("nas");
    assert_eq!(bench.text_in("Address of the server"), "nas");
}

#[test]
fn a_central_file_on_a_server_and_another_device() {
    let home = Home::new();
    let bench = home.start();
    bench.create_database("Example");
    bench.add_entry("Mail");
    open_fields(&bench, "Choose place…");
    home.fill(&bench, LOGIN);
    bench.press("Connect");
    // The keyboard is still in the dialog.
    bench.key(Key::Escape);
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    bench.press("Connect");
    // Nobody signs in before the user has agreed.
    assert_eq!(step(&bench), Some(SetupStep::Concern));
    assert_eq!(home.dav.logins(), 0);
    let concern = page(&bench).get_concern();
    assert_eq!(concern.fingerprint, home.fingerprint);
    assert!(bench.has_text(&home.fingerprint));
    assert!(concern.issuer.contains("Example") && !concern.valid_until.is_empty());
    bench.press("Use this certificate");
    choose_file(&bench);
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));
    let info = info(&bench);
    assert_eq!(info.place, "webdav");
    assert!(info.path.ends_with("/dav/Shared.kdbx") && info.has_certificate);
    assert!(!info.unencrypted);
    // The password is in the store of the system and nowhere else.
    assert_eq!(home.secrets.secrets(), [LOGIN]);
    assert!(!home.configuration().contains(LOGIN));
    drop(bench);

    home.start_again(|bench, _| {
        bench.press("Example");
        bench.unlock();
        bench.run(Command::DatabaseSettings);
        assert_eq!(state(bench), "synced");
        // If nobody needs it, the password goes.
        bench.press("Stop using it…");
        bench.press_on_top("Stop using it");
    });
    assert_eq!(home.secrets.secrets(), [""; 0]);

    let other = Home {
        folder: Arc::new(TestFolder::new()),
        secrets: MemorySecrets::default(),
        ..home
    };
    other.start_again(|bench, other| {
        bench.press("Load central database");
        bench.press("WebDAV");
        other.fill(bench, LOGIN);
        bench.press("Connect");
        bench.press("Use this certificate");
        choose_file(bench);
        let shell = bench.window.global::<Shell>();
        assert_eq!(shell.get_dialog(), Dialog::LoadCentral);
        bench.press("Load");
        assert_eq!(bench.page(), Page::Unlock);
        bench.unlock();
        assert!(bench.has("Mail"));
        bench.run(Command::DatabaseSettings);
        assert_eq!(state(bench), "synced");
        assert_eq!(other.secrets.secrets(), [LOGIN]);
        // The same one is not loaded twice.
        bench.run(Command::StartPage);
        bench.press("Load central database");
        bench.press("WebDAV");
        other.fill(bench, LOGIN);
        bench.press("Connect");
        bench.press("Use this certificate");
        choose_file(bench);
        assert_eq!((step(bench), bench.page()), (None, Page::DatabaseSettings));
        // A database that is taken out of the list needs no password any more.
        bench.press("Done");
        remove_first(bench);
        assert_eq!(other.secrets.secrets(), [""; 0]);
    });
}

fn remove_first(bench: &Bench) {
    bench.run(Command::StartPage);
    bench.window.global::<StartPage>().invoke_remove(0);
    bench.settle();
    bench.press("Remove from the list");
}

fn change_password(bench: &Bench, is_kept: bool) {
    bench.run(Command::DatabaseSettings);
    bench.press("Change sign-in…");
    page(bench).set_remembers(is_kept);
    bench.type_password("Password", LOGIN);
    bench.press("Save");
    assert_eq!((step(bench), &*state(bench)), (None, "synced"));
}

#[test]
fn a_password_stays_while_another_database_needs_it() {
    let home = Home::new();
    let bench = home.start();
    home.synced(&bench);
    drop(bench);
    // A file beside the database that has taken over its central file.
    let text = home.configuration();
    let start = text.find("\"databases\": [").unwrap() + "\"databases\": [".len();
    let end = start + text[start..].find("\n  ]").unwrap();
    let other = |name| text[start..end].replace("Example", name);
    let (beside, third) = (other("Beside"), other("Third"));
    let text = format!("{},{beside},{third}{}", &text[..end], &text[end..]);
    fs::write(home.folder.path().join("config/config.json"), text).unwrap();
    home.start_again(|bench, home| {
        let page = bench.window.global::<StartPage>();
        assert_eq!(page.get_databases().row_count(), 3);
        // The one gets a login of its own, the others keep the old login.
        bench.press("Example");
        bench.unlock();
        change_password(bench, true);
        assert_eq!(home.secrets.secrets(), [LOGIN, LOGIN]);
        change_password(bench, false);
        for _ in 0..2 {
            assert_eq!(home.secrets.secrets(), [LOGIN]);
            remove_first(bench);
        }
        assert_eq!(home.secrets.secrets(), [LOGIN]);
        remove_first(bench);
        assert_eq!(home.secrets.secrets(), [""; 0]);
    });
}

#[test]
fn nothing_stays_of_a_setup_that_is_cancelled() {
    let home = Home::new();
    let bench = home.start();
    bench.create_database("Example");
    open_fields(&bench, "Choose place…");
    home.fill(&bench, LOGIN);
    let gate = Arc::new(Mutex::new(()));
    let closed = gate.lock().unwrap();
    let of_server = Arc::clone(&gate);
    bench.press("Connect");
    home.dav.door().watch = Box::new(move |_| {
        drop(of_server.lock().unwrap_or_else(PoisonError::into_inner));
    });
    bench.start_to_press("Use this certificate");
    assert!(page(&bench).get_busy());
    assert!(!bench.is_enabled("Connect"));
    // The server is still silent, so it is the question that ends.
    let start = Instant::now();
    bench.press("Cancel");
    assert!(start.elapsed() < Duration::from_secs(20));
    // What was typed can be corrected.
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    assert!(!page(&bench).get_busy());
    assert_eq!(bench.text_in("User name"), USER);
    drop(closed);
    bench.settle();
    // Its answer comes too late for anything.
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    assert_eq!(problem(&bench), ["", ""]);
    bench.press("Back");
    assert_eq!(step(&bench), Some(SetupStep::Places));
    bench.press("Cancel");
    assert_eq!(step(&bench), None);
    assert!(!info(&bench).has_central);
    assert_eq!(home.secrets.secrets(), [""; 0]);
    assert!(!home.configuration().contains("webdav"));

    // Nothing of it is there the next time, and nothing after a lock.
    open_fields(&bench, "Choose place…");
    assert_eq!(bench.text_in("Address of the server"), "");
    bench.press("Connect");
    assert_eq!(problem(&bench), ["address", "setup-address-missing"]);
    home.fill(&bench, "");
    bench.press("Connect");
    assert_eq!(problem(&bench), ["password", "setup-password-missing"]);
    bench.type_password("Password", LOGIN);
    bench.run(Command::Lock);
    assert_eq!((step(&bench), bench.page()), (None, Page::Unlock));
    assert_eq!(page(&bench).get_address(), "");
    let fields = bench.window.global::<SecretFields>();
    assert_eq!(fields.get_server().length, 0);
}

#[test]
fn a_connection_without_encryption_is_marked() {
    let home = Home::with(false);
    let bench = home.start();
    // With a wide font, the fields and the warning need more height.
    bench.resize((DESKTOP.0, 1_400));
    bench.create_database("Example");
    open_fields(&bench, "Choose place…");
    let warning = "Without encryption, others in the network can read along";
    assert!(!bench.has_text(warning));
    home.fill(&bench, LOGIN);
    // An address that says so itself switches as well.
    bench.enter(
        "Address of the server",
        &format!("{}/dav", home.dav.typed("http://")),
    );
    assert!(!page(&bench).get_encrypted() && bench.has_text(warning));
    bench.press("Connect");
    assert_eq!(page(&bench).get_concern().kind, "readable-password");
    assert_eq!(home.dav.logins(), 0);
    bench.press("Back");
    // An agreement counts for this address only.
    home.dav.door().password = "another one";
    bench.press("Connect");
    bench.press("Connect anyway");
    assert_eq!(problem(&bench), ["password", "target-sign-in-refused"]);
    assert_eq!(home.dav.logins(), 1);
    let elsewhere = home.dav.typed("http://").replace("127.0.0.1", "localhost");
    bench.enter("Address of the server", &format!("{elsewhere}/dav"));
    bench.press("Connect");
    assert_eq!(page(&bench).get_concern().kind, "readable-password");
    assert_eq!(home.dav.logins(), 0);
    bench.press("Back");
    home.dav.door().password = LOGIN;
    home.dav.door().asks = Asks::Checksum;
    bench.press("Connect");
    assert_eq!(page(&bench).get_concern().kind, "unencrypted");
    bench.press("Connect anyway");
    choose_file(&bench);
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));
    assert!(info(&bench).unencrypted && !info(&bench).has_certificate);
    assert!(bench.has_text("The connection is not encrypted (HTTP)"));
    // Later it wants the password itself.
    home.dav.door().asks = Asks::Readable;
    home.dav.readable.store(0, Ordering::SeqCst);
    bench.press("Sync now");
    assert_eq!(state(&bench), "target-unprotected");
    assert_eq!(home.dav.readable.load(Ordering::SeqCst), 0);
}

#[test]
fn the_generator_gives_a_password_and_comes_back() {
    let home = Home::new();
    let bench = home.start();
    bench.create_database("Example");
    open_fields(&bench, "Choose place…");
    home.fill(&bench, "");
    bench.press("Generate a password…");
    assert_eq!(
        bench.window.global::<Shell>().get_dialog(),
        Dialog::Generator
    );
    bench.press("Use password");
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    assert_eq!(bench.text_in("User name"), USER);
    let fields = bench.window.global::<SecretFields>();
    assert!(fields.get_server().length >= 12);
}
