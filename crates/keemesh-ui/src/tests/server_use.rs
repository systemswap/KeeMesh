//! A central file on a server in daily use: refused logins, other certificates,
//! and a server that is not there (NET-11, NET-13, NET-24).

use std::{
    fs,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use keemesh_platform::testing::StoreState;
use slint::ComponentHandle;

use super::{
    bench::{Bench, Setup},
    central::state,
    sample,
    server_setup::{Home, choose_file, info, open_fields, page, problem, step},
    webdav::{
        disk::Quirks,
        door::{LOGIN, Line, USER},
    },
};
use crate::generated::{
    Command, Commands, DatabaseSettings, Page, Question, SecretFields, SecretInput, SetupStep,
};

#[test]
fn a_refused_login_is_sent_once_and_can_be_corrected() {
    let home = Home::new();
    let bench = home.start();
    bench.create_database("Example");
    open_fields(&bench, "Choose place…");
    home.fill(&bench, "wrong");
    bench.press("Connect");
    bench.press("Use this certificate");
    assert_eq!(problem(&bench), ["password", "target-sign-in-refused"]);
    assert_eq!(home.dav.logins(), 1);
    // What was typed is still there, and the certificate is not asked again.
    assert_eq!(bench.text_in("User name"), USER);
    let fields = bench.window.global::<SecretFields>();
    fields.invoke_erase_all(SecretInput::Server);
    bench.type_password("Password", LOGIN);
    // With a wide font the dialog is higher than the window.
    bench.scroll_to("Connect");
    bench.press("Connect");
    choose_file(&bench);
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));

    // The password is changed at the server.
    home.dav.logins();
    home.dav.door().password = "another one";
    bench.press("Sync now");
    assert_eq!(state(&bench), "target-sign-in-refused");
    assert_eq!(home.dav.logins(), 1);
    bench.wait(120);
    assert_eq!(home.dav.logins(), 0, "only the user can go on");
    bench.press("Enter the password…");
    assert_eq!(step(&bench), Some(SetupStep::Login));
    bench.press("Save");
    assert_eq!(problem(&bench), ["password", "setup-password-missing"]);
    bench.type_password("Password", "another one");
    // It is noted before the server answers: the program could end meanwhile.
    let gate = Arc::new(Mutex::new(()));
    let closed = gate.lock().unwrap();
    let of_server = Arc::clone(&gate);
    home.dav.door().watch = Box::new(move |_| {
        drop(of_server.lock().unwrap_or_else(PoisonError::into_inner));
    });
    assert!(home.configuration().contains("target-sign-in-refused"));
    bench.start_to_press("Save");
    let start = Instant::now();
    while home.configuration().contains("target-sign-in-refused") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "it stays refused"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(closed);
    bench.settle();
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));
    assert_eq!(home.secrets.secrets(), ["another one"]);
}

#[test]
fn without_a_keyring_the_password_is_asked_after_every_start() {
    let home = Home::new();
    home.secrets.set(StoreState::Missing);
    let bench = home.start();
    home.synced(&bench);
    assert!(bench.has_text("This system has no keyring"));
    bench.wait(60);
    bench.press("Sync now");
    assert_eq!(state(&bench), "synced");
    drop(bench);
    home.start_again(|bench, _| {
        bench.press("Example");
        bench.unlock();
        assert!(bench.has("Mail"));
        bench.run(Command::DatabaseSettings);
        assert_eq!(state(bench), "target-no-password");
        bench.press("Enter the password…");
        // The user does not want it to be kept.
        page(bench).set_remembers(false);
        bench.type_password("Password", LOGIN);
        bench.press("Save");
        assert_eq!(state(bench), "synced");
    });
    assert_eq!(home.secrets.secrets(), [""; 0]);
}

/// The database is there at once, whatever the server does (SYNC-01).
#[test]
fn a_server_that_does_not_answer_delays_nothing() {
    let home = Home::new();
    let bench = home.start();
    home.synced(&bench);
    drop(bench);
    home.start_again(|bench, home| {
        let gate = Arc::new(Mutex::new(()));
        let closed = gate.lock().unwrap();
        let of_server = Arc::clone(&gate);
        home.dav.door().watch = Box::new(move |_| {
            drop(of_server.lock().unwrap_or_else(PoisonError::into_inner));
        });
        bench.press("Example");
        bench.type_password("Master password", super::sample::PASSWORD);
        bench.start_to_press("Unlock");
        while bench.page() != Page::Main {
            bench.window.invoke_job_ended();
            std::thread::sleep(Duration::from_millis(2));
        }
        bench.redraw();
        assert!(bench.has("Mail"));
        assert!(info(bench).syncing);
        drop(closed);
        bench.settle();
        bench.run(Command::DatabaseSettings);
        assert_eq!(state(bench), "synced");
    });
    // The server is gone for good.
    let nowhere = home.dav.server.end();
    let folder = Arc::clone(&home.folder);
    let secrets = home.secrets.clone();
    let start = move || {
        let setup = Setup {
            secrets,
            ..Setup::default()
        };
        let bench = Bench::with(folder, setup);
        bench.press("Example");
        bench.unlock();
        bench.run(Command::DatabaseSettings);
        assert_eq!(state(&bench), "target-not-reachable");
    };
    std::thread::spawn(start).join().unwrap();
    drop(nowhere);
}

#[test]
fn another_certificate_is_shown_beside_the_old_one() {
    let home = Home::new();
    let bench = home.start();
    home.synced(&bench);
    bench.press("View certificate…");
    let concern = page(&bench).get_concern();
    assert_eq!(concern.kind, "same-certificate");
    assert_eq!(concern.fingerprint, home.fingerprint);
    // The page has one with this name as well.
    bench.press_on_top("Close");
    assert_eq!(home.dav.logins(), 0);

    let before = "ab".repeat(32);
    let before = keemesh_service::sync::CertificateFingerprint::parse(&before).unwrap();
    bench.desk.borrow_mut().trust_for_test(before);
    bench.press("Sync now");
    assert_eq!(state(&bench), "target-certificate");
    assert_eq!(home.dav.logins(), 0);
    // The button for the solution is above the one that is always there.
    bench.window.global::<DatabaseSettings>().invoke_solve();
    bench.settle();
    let concern = page(&bench).get_concern();
    assert_eq!(concern.kind, "other-certificate");
    assert_eq!(concern.fingerprint_before, before.to_string());
    assert_eq!(concern.fingerprint, home.fingerprint);
    bench.press("Use this certificate");
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));
}

#[test]
fn a_server_that_cannot_replace_is_asked_about_once() {
    let home = Home::new();
    let change = |act: fn(&mut Quirks)| act(&mut home.dav.disk.lock().unwrap().quirks);
    change(|quirks| (quirks.ignores_if_match, quirks.ignores_if_none_match) = (true, true));
    let bench = home.start();
    home.synced(&bench);
    // Until now a finished file could take the place of the old one.
    change(|quirks| quirks.has_no_move = true);
    bench.press("Done");
    bench.add_entry("Bank");
    bench.run(Command::DatabaseSettings);
    bench.press("Sync now");
    assert_eq!(state(&bench), "target-cannot-rename");
    bench.press("Overwrite directly…");
    assert_eq!(bench.question(), Question::OverwriteCentral);
    bench.press("Back");
    assert_eq!(state(&bench), "target-cannot-rename");
    bench.press("Overwrite directly…");
    bench.press("Overwrite directly");
    assert_eq!(state(&bench), "synced");
    // The answer counts for this server from now on.
    bench.press("Done");
    bench.add_entry("Shop");
    bench.run(Command::DatabaseSettings);
    bench.press("Sync now");
    assert_eq!(
        (bench.question(), &*state(&bench)),
        (Question::None, "synced")
    );
}

/// What a sync is about to send is written down before the first byte (SYNC-26). The
/// user locks the database while the file is on its way, and the connection breaks:
/// nobody hears how that sync has ended, but the half file that the server has kept is
/// known as the own one afterwards and is replaced without a question.
#[test]
fn a_half_file_from_before_a_lock_is_replaced() {
    let home = Home::new();
    home.dav.disk.lock().unwrap().quirks.keeps_halves = true;
    home.dav.door().root = "/remote.php/dav/files/maria/";
    let bench = home.start();
    let local = bench.create_database("Example");
    bench.add_entry("Mail");
    bench.run(Command::DatabaseSettings);
    bench.press("Choose place…");
    bench.press("Nextcloud");
    bench.enter("Address of the server", &home.dav.typed(""));
    bench.enter("User name", USER);
    bench.type_password("App password", LOGIN);
    bench.press("Connect");
    assert_eq!(step(&bench), Some(SetupStep::Concern));
    bench.press("Use this certificate");
    choose_file(&bench);
    assert_eq!((step(&bench), &*state(&bench)), (None, "synced"));
    bench.press("Done");
    bench.add_entry("Bank");

    // The server waits in the middle of the file until the database is locked.
    let gate = Arc::new(Mutex::new(()));
    let closed = gate.lock().unwrap();
    let (of_server, arrived) = (Arc::clone(&gate), Arc::new(AtomicBool::new(false)));
    {
        let arrived = Arc::clone(&arrived);
        let mut door = home.dav.door();
        door.line = Line::FailsInAFile;
        door.watch = Box::new(move |request| {
            if request.method == "PUT" {
                arrived.store(true, Ordering::SeqCst);
                drop(of_server.lock().unwrap_or_else(PoisonError::into_inner));
            }
        });
    }
    bench.window.global::<DatabaseSettings>().invoke_sync_now();
    let start = Instant::now();
    while !arrived.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(60), "nothing is sent");
        bench.window.invoke_job_ended();
        std::thread::sleep(Duration::from_millis(2));
    }
    bench.window.global::<Commands>().invoke_run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    drop(closed);
    bench.settle();
    let whole = fs::read(&local).unwrap();
    let half = home
        .dav
        .disk
        .lock()
        .unwrap()
        .get("Shared.kdbx")
        .unwrap()
        .to_vec();
    assert!(half.len() < whole.len() && whole.starts_with(&half));

    // The server stays away until the user has changed something else. Only what
    // was written down tells then that the half file is from here.
    bench.unlock();
    bench.add_entry("Shop");
    home.dav.door().line = Line::Good;
    bench.run(Command::DatabaseSettings);
    bench.press("Sync now");
    assert_eq!(
        (bench.question(), &*state(&bench)),
        (Question::None, "synced")
    );
    let copy = home.folder.path().join("from-the-server.kdbx");
    let there = home
        .dav
        .disk
        .lock()
        .unwrap()
        .get("Shared.kdbx")
        .unwrap()
        .to_vec();
    fs::write(&copy, there).unwrap();
    assert_eq!(sample::titles_in(&copy), ["Mail", "Bank", "Shop"]);
}
