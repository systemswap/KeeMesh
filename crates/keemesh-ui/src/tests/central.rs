//! The settings of a database and its central file (SYNC-29 to SYNC-32a).

use std::{collections::BTreeSet, fs, path::Path};

use keemesh_service::sync::{Problem, Question as SyncQuestion, Status, TargetError, TargetState};
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, open_on_shelf, start_again},
    fingers::PHONE,
    sample,
};
use crate::generated::{
    Browser, Command, Commands, Compact, CompactMenu, DatabaseSettings, Page, Preferences,
    Question, SyncInfo, SyncLevel, SyncTexts,
};

/// The tile for a central file that this device has a path to.
pub(super) const FILE: &str = "File or folder";

/// How long it takes until a save has gone to the central file.
pub(super) const AFTER_A_SAVE: u64 = 6;
/// How long it takes until an attempt that has failed is repeated.
const RETRY: u64 = 31;

/// What the sign in the bar says without a central file.
pub(super) const NO_CENTRAL: &str = "No central file: changes stay on this device only";

fn info(bench: &Bench) -> SyncInfo {
    bench.window.global::<DatabaseSettings>().get_sync()
}

/// The code of the state after the last sync.
pub(super) fn state(bench: &Bench) -> String {
    info(bench).state.into()
}

/// The code of the reason why the chosen place is not used.
fn problem(bench: &Bench) -> String {
    let page = bench.window.global::<DatabaseSettings>();
    page.get_problem().into()
}

/// Chooses a file that is there. The page stays open.
pub(super) fn choose_central(bench: &Bench, path: &Path) {
    bench.run(Command::DatabaseSettings);
    bench.dialog.answer_later(vec![path.to_owned()]);
    bench.press("Choose file…");
    bench.press(FILE);
}

/// Lets a new one be created. The page stays open.
pub(super) fn create_central(bench: &Bench, path: &Path) {
    bench.run(Command::DatabaseSettings);
    bench.dialog.answer_later(vec![path.to_owned()]);
    bench.press("Choose place…");
    bench.press(FILE);
}

/// An open database with one entry, and the place for its central file. The
/// folder of that is there.
fn beside_a_place() -> (Bench, std::path::PathBuf, std::path::PathBuf) {
    let (bench, local) = open_on_shelf(Vec::new());
    bench.add_entry("Mail");
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    (bench, local, shared.join("Family.kdbx"))
}

/// The same with a central file that is in sync. The page is closed.
fn synced() -> (Bench, std::path::PathBuf, std::path::PathBuf) {
    let (bench, local, central) = beside_a_place();
    create_central(&bench, &central);
    assert_eq!(state(&bench), "synced");
    bench.press("Done");
    (bench, local, central)
}

#[test]
fn a_new_central_file_is_created_by_the_first_sync() {
    let (bench, local, central) = beside_a_place();
    // The name can be given without its ending.
    create_central(&bench, &central.with_extension(""));
    assert_eq!(bench.page(), Page::DatabaseSettings);
    assert_eq!(
        (state(&bench), problem(&bench)),
        ("synced".into(), "".into())
    );
    assert_eq!(sample::titles_in(&central), ["Mail"]);
    assert!(bench.has_text("Synced: 2"));
    // Both places are there to read.
    assert!(bench.has_text(&central.to_string_lossy()));
    assert!(bench.has_text(&local.to_string_lossy()));
    // The dialog suggests the name, but not the folder of the local file.
    let request = bench.dialog.requests().pop().unwrap();
    assert_eq!(request.file_name.as_deref(), Some("Example.kdbx"));
    assert_eq!(request.folder, None);
    // And from now on every save goes there by itself.
    bench.press("Done");
    bench.add_entry("Bank");
    assert_eq!(state(&bench), "pending");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
}

/// A new database, seen at the question whether others are to have it.
fn just_created() -> Bench {
    let bench = Bench::new();
    bench.press("New database");
    bench.type_text("Family");
    bench.type_password("Master password", sample::PASSWORD);
    bench.type_password("Repeat master password", sample::PASSWORD);
    bench.press("Create");
    assert_eq!(bench.question(), Question::SetUpCentral);
    assert!(bench.has_text("Use “Family” on several devices?"));
    bench
}

#[test]
fn a_new_database_gets_a_central_file_if_the_user_wants_one() {
    let bench = just_created();
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    bench.dialog.answer_later(vec![central.clone()]);
    bench.press("Create central file…");
    bench.press(FILE);
    let request = bench.dialog.requests().pop().unwrap();
    assert_eq!(request.file_name.as_deref(), Some("Family.kdbx"));
    // The page shows what has become of it.
    assert_eq!(bench.page(), Page::DatabaseSettings);
    assert_eq!(state(&bench), "synced");
    bench.press("Done");
    bench.add_entry("Mail");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(sample::titles_in(&central), ["Mail"]);
}

#[test]
fn a_new_database_does_not_need_a_central_file() {
    let bench = just_created();
    bench.press("Later");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(bench.page(), Page::Main);
    assert!(!info(&bench).has_central);
    assert!(bench.dialog.requests().is_empty());
    // The question comes only once.
    bench.run(Command::Lock);
    bench.unlock();
    assert_eq!(bench.question(), Question::None);
}

#[test]
fn a_central_file_without_a_place_is_none() {
    let bench = just_created();
    bench.dialog.answer_later(Vec::new());
    bench.press("Create central file…");
    bench.press(FILE);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(bench.page(), Page::DatabaseSettings);
    assert!(!info(&bench).has_central);
    assert!(bench.has_text("There is none"));
}

#[test]
fn a_place_that_cannot_be_used_changes_nothing() {
    let (bench, local, central) = beside_a_place();
    let before = fs::read(&local).unwrap();
    choose_central(&bench, &local);
    assert_eq!(problem(&bench), "target-is-working-copy");
    assert!(bench.has_text("This is the local file itself."));
    // Also over a link.
    let link = central.with_file_name("Link.kdbx");
    std::os::unix::fs::symlink(&local, &link).unwrap();
    choose_central(&bench, &link);
    assert_eq!(problem(&bench), "target-is-working-copy");

    fs::write(&central, b"No database at all, but long enough to be read.").unwrap();
    choose_central(&bench, &central);
    assert_eq!(problem(&bench), "not-kdbx");
    create_central(&bench, &central);
    assert_eq!(problem(&bench), "write-exists");
    assert!(bench.has_text("KeeMesh does not replace it"));
    assert_eq!(
        fs::read(&central).unwrap(),
        b"No database at all, but long enough to be read."
    );
    choose_central(&bench, &central.with_file_name("Nothing.kdbx"));
    assert!(problem(&bench).starts_with("read-"), "{}", problem(&bench));

    assert!(!info(&bench).has_central);
    assert!(bench.has_text("There is none"));
    assert_eq!(fs::read(&local).unwrap(), before);
    // The next look at the page begins without the old message.
    bench.press("Done");
    bench.run(Command::DatabaseSettings);
    assert_eq!(problem(&bench), "");
}

/// It has the same name, but is not the same database.
#[test]
fn another_database_is_neither_changed_nor_merged() {
    let (bench, local, central) = beside_a_place();
    sample::create_other(&central);
    let before = fs::read(&central).unwrap();
    choose_central(&bench, &central);
    assert_eq!(state(&bench), "target-other-database");
    bench.press("Done");
    assert!(bench.has_text("The central file is another database"));
    bench.add_entry("Bank");
    bench.wait(LONG / 2);
    assert_eq!(fs::read(&central).unwrap(), before);
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
}

#[test]
fn a_central_file_that_is_gone_is_only_created_again_after_a_yes() {
    let (bench, local, central) = synced();
    fs::remove_file(&central).unwrap();
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    // The user learns of it wherever they are, and can go on working.
    assert!(bench.has_text("The central file is gone"));
    assert_eq!(state(&bench), "target-missing");
    bench.add_entry("Doctor");
    bench.wait(RETRY);
    bench.press("Show…");
    bench.press("Sync now");
    assert!(!central.exists());

    bench.press("Create it again…");
    assert_eq!(bench.question(), Question::CreateCentralAgain);
    // The keyboard is on the harmless answer.
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    bench.wait(RETRY);
    assert!(!central.exists());

    bench.press("Create it again…");
    bench.press_on_top("Create it again");
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank", "Doctor"]);
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank", "Doctor"]);
    // The answer was for that one time.
    fs::remove_file(&central).unwrap();
    bench.press("Sync now");
    assert_eq!(state(&bench), "target-missing");
    assert!(!central.exists());
}

/// This is also so after another start of the program.
#[test]
fn a_central_file_that_is_gone_is_remembered() {
    let (bench, local, central) = synced();
    fs::remove_file(&central).unwrap();
    let folder = bench.folder.clone();
    drop(bench);
    start_again(&folder, move |bench| {
        bench.desk.borrow_mut().open_at_start(local);
        bench.settle();
        bench.unlock();
        assert_eq!(state(bench), "target-missing");
        assert!(bench.has_text("The central file is gone"));
        assert!(!central.exists());
    });
}

#[test]
fn a_damaged_central_file_is_kept_and_only_replaced_after_a_yes() {
    let (bench, _, central) = synced();
    let half = fs::read(&central).unwrap()[..700].to_vec();
    fs::write(&central, &half).unwrap();
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "target-unreadable");
    assert_eq!(fs::read(&central).unwrap(), half);
    bench.press("Show…");
    // The page says it itself.
    assert!(!bench.has_text("The database is not in sync"));
    bench.press("Replace it…");
    assert_eq!(bench.question(), Question::ReplaceCentral);
    assert_eq!(fs::read(&central).unwrap(), half);
    bench.press_on_top("Replace");
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
    let folder = fs::read_dir(central.parent().unwrap()).unwrap();
    let mut others = folder.map(|file| file.unwrap().path());
    assert!(others.any(|file| file != central && fs::read(file).unwrap() == half));
}

#[test]
fn a_central_file_that_is_no_longer_used_stays_as_it_is() {
    let (bench, local, central) = synced();
    let before = fs::read(&central).unwrap();
    bench.run(Command::DatabaseSettings);
    bench.press("Stop using it…");
    assert_eq!(bench.question(), Question::ForgetCentral);
    bench.press_on_top("Back");
    assert!(info(&bench).has_central);
    bench.press("Stop using it…");
    bench.press_on_top("Stop using it");
    assert!(!info(&bench).has_central);
    bench.press("Done");
    bench.add_entry("Bank");
    bench.wait(LONG / 2);
    assert_eq!(fs::read(&central).unwrap(), before);
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
}

/// Another place takes the changes from now on, and the old one stays.
#[test]
fn another_central_file_takes_the_place_of_the_first() {
    let (bench, _, central) = synced();
    let before = fs::read(&central).unwrap();
    let other = central.with_file_name("Other.kdbx");
    create_central(&bench, &other);
    assert_eq!(state(&bench), "synced");
    bench.press("Done");
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(sample::titles_in(&other), ["Mail", "Bank"]);
    assert_eq!(fs::read(&central).unwrap(), before);
}

/// The drive is not there for a while.
#[test]
fn a_sync_that_has_failed_is_tried_again() {
    let (bench, _, central) = synced();
    let shared = central.parent().unwrap();
    let away = shared.with_file_name("away");
    fs::rename(shared, &away).unwrap();
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "target-no-folder");
    assert!(!shared.exists());
    // It helps itself, so nobody is asked.
    assert!(!bench.has_text("The database is not in sync"));
    fs::rename(&away, shared).unwrap();
    bench.wait(RETRY);
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
}

/// Saving is up to the user then, and a sync would save (DB-08a).
#[test]
fn without_automatic_saving_nothing_is_synced_that_is_not_saved() {
    let (bench, local, central) = synced();
    let settings = bench.window.global::<Preferences>();
    settings.invoke_set_save_automatically(false);
    bench.add_entry("Bank");
    bench.wait(RETRY);
    assert_eq!(sample::titles_in(&local), ["Mail"]);
    assert_eq!(sample::titles_in(&central), ["Mail"]);
    bench.run(Command::DatabaseSettings);
    bench.press("Sync now");
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
}

#[test]
fn closing_waits_for_the_last_sync() {
    let (bench, _, central) = synced();
    bench.add_entry("Bank");
    bench.run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Start);
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
    // Nobody but the sync itself has written there.
    assert_eq!(fs::read_dir(central.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn the_end_of_the_program_waits_for_the_last_sync() {
    let (bench, _, central) = synced();
    bench.add_entry("Bank");
    bench.window.invoke_close_asked();
    assert!(!bench.desk.borrow().has_quit());
    bench.settle();
    assert!(bench.desk.borrow().has_quit());
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
}

/// A drive can hang. The changes are in the local file (SYNC-02).
#[test]
fn closing_does_not_wait_for_ever() {
    let (bench, local, _) = synced();
    bench.add_entry("Bank");
    let commands = bench.window.global::<Commands>();
    // From here on no result comes back.
    commands.invoke_run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Main);
    assert!(bench.has_text("One moment"));
    bench.pass(9);
    assert_eq!(bench.page(), Page::Main);
    bench.pass(2);
    assert_eq!(bench.page(), Page::Start);
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
}

#[test]
fn a_lock_during_a_sync_waits_for_nothing() {
    let (bench, local, central) = synced();
    bench.add_entry("Bank");
    let page = bench.window.global::<DatabaseSettings>();
    page.invoke_sync_now();
    assert!(info(&bench).syncing);
    let commands = bench.window.global::<Commands>();
    commands.invoke_run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(info(&bench), SyncInfo::default());
    bench.settle();
    assert_eq!(sample::titles_in(&local), ["Mail", "Bank"]);
    bench.unlock();
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
}

#[test]
fn the_page_is_in_the_menu_and_behind_the_sign() {
    let (bench, _) = open_on_shelf(Vec::new());
    let menu = bench.window.global::<Browser>().get_main_menu();
    assert!(
        menu.iter()
            .any(|row| row.command == Command::DatabaseSettings)
    );
    bench.press(NO_CENTRAL);
    assert_eq!(bench.page(), Page::DatabaseSettings);
    // Commands for what is below the page do nothing.
    bench.run(Command::NewEntry);
    bench.run(Command::Search);
    assert_eq!(bench.page(), Page::DatabaseSettings);
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Main);

    bench.resize(PHONE);
    let compact = bench.window.global::<Compact>();
    compact.invoke_open_menu(CompactMenu::More);
    bench.settle();
    let menu = compact.get_menu_entries();
    assert!(
        menu.iter()
            .any(|row| row.command == Command::DatabaseSettings)
    );
    bench.key(Key::Escape);
    bench.press(NO_CENTRAL);
    assert_eq!(bench.page(), Page::DatabaseSettings);
    for name in ["Choose file…", "Choose place…", "Done"] {
        assert!(bench.has(name), "{name}");
    }
    bench.press("Done");
    assert_eq!(bench.page(), Page::Main);
}

/// The codes of every state that a sync can end in.
fn codes() -> BTreeSet<String> {
    let questions = [
        SyncQuestion::Certificate,
        SyncQuestion::Cost(Vec::new()),
        SyncQuestion::MasterKey,
        SyncQuestion::Conversion,
    ];
    let errors = [
        TargetError::NotReachable,
        TargetError::SignInRefused,
        TargetError::Certificate,
        TargetError::NotAllowed,
        TargetError::Full,
        TargetError::Missing,
        TargetError::NoFolder,
        TargetError::Changed,
        TargetError::TooLarge,
        TargetError::Cancelled,
        TargetError::Unknown,
        TargetError::Refused,
    ];
    let problems = [
        Problem::Unreadable(keemesh_core::Error::NotKdbx),
        Problem::OtherDatabase,
        Problem::WorkingCopy,
        Problem::NotVerified,
        Problem::TooManyChanges,
    ];
    let mut all = vec![
        Status::Synced,
        Status::Pending,
        Status::Locked,
        Status::NotReachable,
        Status::Missing,
        Status::ReadOnly,
        Status::Cancelled,
    ];
    all.extend(questions.map(Status::Confirm));
    all.extend(errors.map(|error| Status::Failed(Problem::Target(error))));
    all.extend(problems.map(Status::Failed));
    let mut all: Vec<_> = all.into_iter().map(TargetState::Asked).collect();
    all.extend([TargetState::NoTrustedNetwork, TargetState::IsWorkingCopy]);
    let mut codes: BTreeSet<_> = all.iter().map(|state| state.code().to_owned()).collect();
    let others = [
        "confirm-clocks",
        "confirm-future",
        "old-format",
        "job-lost",
        "",
    ];
    codes.extend(others.map(str::to_owned));
    codes
}

#[test]
fn every_state_has_words_of_its_own() {
    let bench = Bench::new();
    let texts = bench.window.global::<SyncTexts>();
    let mut titles = BTreeSet::new();
    let of_a_file = texts.invoke_title("not-kdbx".into());
    for code in codes() {
        let info = |reason: &str| SyncInfo {
            has_central: true,
            state: code.as_str().into(),
            reason: reason.into(),
            device_time: "the time here".into(),
            other_time: "the time there".into(),
            ..SyncInfo::default()
        };
        let title = texts.invoke_title(code.as_str().into());
        assert_ne!(title, of_a_file, "{code}");
        assert!(titles.insert(title), "{code}");
        // What to do about it, with what is known.
        let detail = texts.invoke_detail(info("write-permission-denied"));
        assert_eq!(detail.is_empty(), code == "synced", "{code}");
        if ["confirm-clocks", "confirm-future"].contains(&code.as_str()) {
            assert!(detail.contains("the time here"), "{code}");
            assert!(detail.contains("the time there"), "{code}");
        }
        // Only what is in sync looks so.
        let is_good = texts.invoke_level(info("")) == SyncLevel::Good;
        assert_eq!(is_good, code == "synced", "{code}");
    }
    let of_a_file = SyncInfo {
        has_central: true,
        state: "not-kdbx".into(),
        ..SyncInfo::default()
    };
    assert!(!texts.invoke_detail(of_a_file).is_empty());
}
