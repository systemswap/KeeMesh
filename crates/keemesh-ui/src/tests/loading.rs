//! "Load central database" on the start page: this device gets a working copy
//! of a database that others use already (DB-05).

use std::{
    fs,
    path::{Path, PathBuf},
};

use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, TREE},
    central::{AFTER_A_SAVE, FILE, state},
    fingers::PHONE,
    sample,
};
use crate::generated::{Dialog, LoadCentral, Page, Shell, StartPage};

/// A program without a database, and a central file with one entry.
fn beside_a_central_file() -> (Bench, PathBuf) {
    let bench = Bench::new();
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    sample::create(&central, "Family", |database, now| {
        let group = database.root.uuid;
        let usual = sample::usual("Mail", "anna", "https://mail.example", 0);
        sample::entry(database, group, &usual, now, |_| Ok(()))?;
        Ok(())
    });
    (bench, central)
}

fn begin_to_load(bench: &Bench, central: &Path) {
    bench.dialog.answer_later(vec![central.to_owned()]);
    bench.press("Load central database");
    bench.press(FILE);
}

fn dialog(bench: &Bench) -> Dialog {
    bench.window.global::<Shell>().get_dialog()
}

/// The path of the working copy and the codes of what is wrong with it and with
/// the central file.
fn entered(bench: &Bench) -> [String; 3] {
    let page = bench.window.global::<LoadCentral>();
    [page.get_path(), page.get_path_problem(), page.get_problem()].map(String::from)
}

fn listed(bench: &Bench) -> usize {
    bench
        .window
        .global::<StartPage>()
        .get_databases()
        .row_count()
}

#[test]
fn a_central_database_gets_a_working_copy_and_stays_in_sync() {
    let (bench, central) = beside_a_central_file();
    begin_to_load(&bench, &central);
    assert_eq!(dialog(&bench), Dialog::LoadCentral);
    assert!(bench.has_text(&central.to_string_lossy()));
    // The place is only a suggestion until the user agrees.
    let local = bench.folder.path().join("data").join("Family.kdbx");
    assert_eq!(entered(&bench), [local.to_str().unwrap(), "", ""]);
    assert!(!local.exists());
    bench.press_on_top("Load");
    assert_eq!(dialog(&bench), Dialog::None);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(fs::read(&local).unwrap(), fs::read(&central).unwrap());
    bench.unlock();
    assert_eq!(bench.rows(TREE), ["Family", "Mail"]);
    assert_eq!(state(&bench), "synced");
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
}

#[test]
fn a_file_that_is_there_is_not_replaced() {
    let (bench, central) = beside_a_central_file();
    let taken = bench.folder.path().join("Taken.kdbx");
    fs::write(&taken, b"mine").unwrap();
    begin_to_load(&bench, &central);
    bench.dialog.answer_later(vec![taken.clone()]);
    bench.press_on_top("Choose…");
    let request = bench.dialog.requests().pop().unwrap();
    assert_eq!(request.file_name.as_deref(), Some("Family.kdbx"));
    assert_eq!(request.folder, Some(bench.folder.path().join("data")));
    bench.press_on_top("Load");
    assert_eq!(entered(&bench)[1], "write-exists");
    assert_eq!(fs::read(&taken).unwrap(), b"mine");
    // The central file itself is no place for the working copy.
    let before = fs::read(&central).unwrap();
    bench.dialog.answer_later(vec![central.clone()]);
    bench.press_on_top("Choose…");
    bench.press_on_top("Load");
    assert_eq!(entered(&bench)[1], "target-is-working-copy");
    assert_eq!(fs::read(&central).unwrap(), before);
    // The user goes back, and nothing has happened.
    bench.key(Key::Escape);
    assert_eq!(dialog(&bench), Dialog::None);
    assert_eq!(listed(&bench), 0);
    assert!(!bench.folder.path().join("data").exists());
}

#[test]
fn a_file_that_is_no_database_is_refused_at_once() {
    let (bench, central) = beside_a_central_file();
    fs::write(&central, b"No database at all, but long enough to be read.").unwrap();
    begin_to_load(&bench, &central);
    assert_eq!(entered(&bench), ["", "", "not-kdbx"]);
    assert!(!bench.is_enabled("Load"));
    bench.press("Cancel");
    assert_eq!(listed(&bench), 0);
}

/// A second working copy on the same device would only confuse.
#[test]
fn a_central_database_that_is_used_already_is_shown() {
    let (bench, central) = beside_a_central_file();
    begin_to_load(&bench, &central);
    bench.press_on_top("Load");
    bench.run(crate::generated::Command::CloseTab);
    assert_eq!((bench.page(), listed(&bench)), (Page::Start, 1));
    begin_to_load(&bench, &central);
    assert_eq!(dialog(&bench), Dialog::None);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(listed(&bench), 1);
    let data = fs::read_dir(bench.folder.path().join("data")).unwrap();
    assert_eq!(data.count(), 1);
}

/// It was there when the user chose it.
#[test]
fn a_central_file_that_is_gone_before_the_first_sync_is_not_created() {
    let (bench, central) = beside_a_central_file();
    begin_to_load(&bench, &central);
    bench.press_on_top("Load");
    fs::remove_file(&central).unwrap();
    bench.unlock();
    assert_eq!(bench.rows(TREE), ["Family", "Mail"]);
    assert_eq!(state(&bench), "target-missing");
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert!(!central.exists());
}

#[test]
fn everything_is_in_reach_on_a_phone() {
    let (bench, central) = beside_a_central_file();
    bench.resize(PHONE);
    let width = f32::from(u16::try_from(PHONE.0).unwrap());
    let is_inside = |name: &str| {
        let button = bench.all(name).pop().unwrap();
        let (left, size) = (button.absolute_position().x, button.size());
        left >= 0.0 && left + size.width <= width
    };
    for name in [
        "New database",
        "Load local database",
        "Load central database",
    ] {
        assert!(is_inside(name), "{name}");
    }
    begin_to_load(&bench, &central);
    for name in ["Choose…", "Cancel", "Load"] {
        assert!(is_inside(name), "{name}");
    }
    bench.press_on_top("Load");
    assert_eq!(bench.page(), Page::Unlock);
}
