//! Pictures of the page with the settings of a database, for people to look
//! at.

use std::time::Duration;

use slint::{ComponentHandle, ModelRc};

use super::{
    central::{FILE, choose_central, create_central, state},
    fingers::{DESKTOP, PHONE},
    pictures::{Look, Tour, check, take},
    webdav::{
        disk::Quirks,
        door::{Dav, LOGIN, USER},
        support::certificate::{Identity, Text},
    },
};
use crate::generated::{CentralSetup, Command, DatabaseSettings, ServerItem, SetupStep};

fn central(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let picture = |name: &str| {
        for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
            bench.resize(size);
            tour.picture(&format!("{name}-{layout}"));
        }
    };
    let local = tour.open_family();
    bench.unlock();
    picture("d0-sign-without-central");
    bench.run(Command::DatabaseSettings);
    picture("d1-none");
    choose_central(bench, &local);
    picture("d2-refused");
    let shared = bench.folder.path().join("Share");
    std::fs::create_dir(&shared).unwrap();
    let central = shared.join(local.file_name().unwrap());
    create_central(bench, &central);
    assert_eq!(state(bench), "synced");
    picture("d3-synced");
    std::fs::remove_file(&central).unwrap();
    bench.press("Sync now");
    picture("d4-gone");
    bench.press("Create it again…");
    picture("d5-question");
    bench.press("Back");
    bench.press("Done");
    picture("d6-notice");
    std::fs::copy(&local, &central).unwrap();
    bench.run(Command::StartPage);
    picture("e0-start");
    let other = shared.join(tour.name("Holiday.kdbx", "Ferienhaus.kdbx"));
    std::fs::copy(&local, &other).unwrap();
    bench.dialog.answer_later(vec![other]);
    bench.press("Load central database");
    bench.press(FILE);
    picture("e1-load");
}

/// The setup of a central file on a server. The address of the test server is not
/// shown.
fn setup(look: &Look) {
    let identity = Identity::alone(&Text::default());
    let dav = Dav::new(Some(&identity), Quirks::default(), || Duration::ZERO);
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let picture_as = |name: &str, change: &dyn Fn(&CentralSetup<'_>)| {
        for (size, layout) in [((360, 1_160), "narrow"), ((1100, 900), "wide")] {
            bench.resize(size);
            let page = bench.window.global::<CentralSetup>();
            if page.get_step() == SetupStep::Folders {
                page.set_shown("192.168.1.10:5006/home".into());
            }
            change(&page);
            tour.picture(&format!("{name}-{layout}"));
        }
    };
    let picture = |name: &str| picture_as(name, &|_| {});
    tour.open_family();
    bench.unlock();
    bench.run(Command::DatabaseSettings);
    bench.press("Choose place…");
    picture("g0-tiles");
    for (place, name) in [
        ("SMB (Windows share)", "g1-smb"),
        ("Nextcloud", "g2-nextcloud"),
        ("WebDAV", "g3-webdav"),
    ] {
        bench.press(place);
        picture(name);
        bench.press("Back");
    }
    bench.press("WebDAV");
    let address = format!("{}/dav", dav.typed(""));
    bench.enter("Address of the server", &address);
    let path = tour.name("Family.kdbx", "Familie.kdbx");
    bench.enter("User name", USER);
    bench.type_password("Password", LOGIN);
    bench.press("Connect");
    let page = bench.window.global::<CentralSetup>();
    let mut concern = page.get_concern();
    concern.address = format!("https://192.168.1.10:5006/home/{path}").into();
    page.set_concern(concern);
    picture("g4-certificate");
    let folders = |parts: &[(&'static str, &'static str)]| {
        let mut disk = dav.disk.lock().unwrap();
        for (english, german) in parts {
            disk.folders
                .insert(format!("{}/", tour.name(english, german)));
        }
    };
    folders(&[
        ("Backups", "Sicherungen"),
        ("Documents", "Dokumente"),
        ("Music", "Musik"),
        ("Pictures", "Bilder"),
        ("Documents/Contracts", "Dokumente/Verträge"),
        ("Documents/Passwords", "Dokumente/Passwörter"),
        ("Documents/School", "Dokumente/Schule"),
    ]);
    let present = tour.name("Documents/Holiday.kdbx", "Dokumente/Ferienhaus.kdbx");
    dav.disk.lock().unwrap().put(present, b"not looked at");
    bench.press("Use this certificate");
    picture("g5-folders");
    bench.select_on_top(tour.name("Documents", "Dokumente"));
    picture("g5a-folder");
    bench.resize((700, 430));
    bench.settle();
    let page = bench.window.global::<CentralSetup>();
    page.set_shown("192.168.1.10:5006/home".into());
    tour.picture("g5a-folder-low");
    bench.resize(DESKTOP);
    bench.select_on_top(tour.name("Holiday.kdbx", "Ferienhaus.kdbx"));
    bench.press("Enter the path directly");
    picture("g5b-file-that-is-there");
    let name = "Name of the new central KDBX";
    bench.enter(name, tour.name("Family?", "Familie?"));
    bench.press("Create it here");
    picture("g5c-wrong-name");
    bench.enter(name, path);
    dav.disk.lock().unwrap().quirks.hides_content = true;
    bench.select_on_top(tour.name("Passwords", "Passwörter"));
    picture("g5d-hidden");
    dav.disk.lock().unwrap().quirks.hides_content = false;
    bench.press("One level up");
    bench.press("Enter the path directly");
    // What a server for SMB says, which these tests do not have.
    let page = bench.window.global::<CentralSetup>();
    let lists = (page.get_items(), page.get_way());
    picture_as("g5e-shares", &|page| {
        let shares = [("Family", "Familie"), ("home", "home"), ("Media", "Medien")];
        let shares = shares.map(|(english, german)| ServerItem {
            name: tour.name(english, german).into(),
            is_folder: true,
        });
        page.set_items(shares.as_slice().into());
        page.set_way(ModelRc::default());
        page.set_shown("192.168.1.10".into());
        page.set_takes_files(false);
        page.set_has_choice(false);
    });
    page.set_items(lists.0);
    page.set_way(lists.1);
    bench.press("Enter the path directly");
    bench.press("Create it here");
    let page = bench.window.global::<DatabaseSettings>();
    let mut sync = page.get_sync();
    assert_eq!(sync.state, "synced");
    sync.path = format!("https://192.168.1.10:5006/home/{path}").into();
    page.set_sync(sync);
    picture("g6-synced");
}

fn moving(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let picture = |name: &str| {
        for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
            bench.resize(size);
            tour.picture(&format!("{name}-{layout}"));
        }
    };
    let local = tour.open_family();
    bench.unlock();
    let folder = |name: &str| {
        let folder = bench.folder.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        folder
    };
    let [one, two] = ["Documents", "Share"].map(folder);
    let name = local.file_name().unwrap();
    let move_to = |path: std::path::PathBuf| {
        bench.dialog.answer_later(vec![path]);
        bench.press("Change place…");
    };
    bench.run(Command::DatabaseSettings);
    move_to(one.join(name));
    picture("f0-former-file");
    bench.press("Move to trash");
    picture("f1-no-trash");
    bench.press("Keep it");
    std::fs::write(two.join(name), b"").unwrap();
    std::fs::create_dir(one.join(".stfolder")).unwrap();
    move_to(two.join(name));
    picture("f2-other-name");
    bench.press("Use this name");
    picture("f3-as-central");
    bench.press("Use as central file");
    picture("f4-moved");
}

fn new_database(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    bench.press("New database");
    bench.type_text(tour.name("Family", "Familie"));
    bench.type_password("Master password", super::sample::PASSWORD);
    bench.type_password("Repeat master password", super::sample::PASSWORD);
    bench.press("Create");
    for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
        bench.resize(size);
        tour.picture(&format!("g0-new-database-{layout}"));
    }
}

/// A name that is not possible on every device: the one that was chosen for a new
/// place, and the one of the file that is there.
fn file_name(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let picture = |name: &str| {
        for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
            bench.resize(size);
            tour.picture(&format!("{name}-{layout}"));
        }
    };
    let local = tour.open_family();
    bench.unlock();
    bench.run(Command::DatabaseSettings);
    let wrong = tour.name("Family: new?.kdbx", "Familie: neu?.kdbx");
    bench.dialog.answer_later(vec![local.with_file_name(wrong)]);
    bench.press("Change place…");
    picture("h0-file-name");
    bench.press_on_top("Cancel");
    bench.run(Command::CloseTab);
    let old = local.with_file_name(tour.name("Family?.kdbx", "Familie?.kdbx"));
    std::fs::rename(&local, &old).unwrap();
    bench.desk.borrow_mut().open_at_start(old);
    bench.settle();
    bench.unlock();
    picture("h1-file-name-that-is-there");
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_central_file() {
    take(&[central, moving, new_database, file_name]);
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_setup_on_a_server() {
    take(&[setup]);
}

#[test]
fn everything_about_the_central_file_fits() {
    check(&[central, moving, new_database, file_name, setup], &[0, 6]);
}
