//! The dialog about supporting KeeMesh comes by itself: rarely, and only when the
//! user has just finished something (UI-60).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, LONG, Setup, for_each, start_again},
    central::{choose_central, create_central, state},
    fingers::PHONE,
    sample,
};
use crate::generated::{
    Browser, Command, Commands, Compact, CompactMenu, DatabaseSettings, Dialog, EditorField,
    EntryEditor, Page, Preferences, Question, Shell,
};

/// The first day with the program.
const FIRST: &str = "2027-01-02";
/// 29 days later.
const TOO_EARLY: &str = "2027-01-31";
/// 30 days later.
const DUE: &str = "2027-02-01";

const AGAIN: &str = "no_invitation_before";

/// What the configuration on the disk says about a day.
fn noted(bench: &Bench, key: &str) -> Option<String> {
    let text = fs::read_to_string(config_file(bench.folder.path())).ok()?;
    let after = text.split(&format!("\"{key}\": \"")).nth(1)?;
    Some(after.split('"').next()?.to_owned())
}

fn config_file(folder: &Path) -> PathBuf {
    folder.join("config/config.json")
}

/// An open database with the entry "Mail". The first day with the program was
/// [`FIRST`], and today is `today`.
fn known_until(today: &str) -> (Bench, PathBuf) {
    let folder = Arc::new(TestFolder::new());
    let shelf = folder.path().join("shelf");
    fs::create_dir(&shelf).unwrap();
    let path = shelf.join("Example.kdbx");
    sample::create(&path, "Example", |database, now| {
        let usual = sample::usual("Mail", "somebody", "https://site.example", 0);
        let root = database.root.uuid;
        sample::entry(database, root, &usual, now, |_| Ok(()))?;
        Ok(())
    });
    let setup = Setup {
        day: Some(FIRST),
        ..Setup::default()
    };
    let bench = Bench::with(folder, setup);
    assert_eq!(noted(&bench, "first_day").as_deref(), Some(FIRST));
    bench.set_day(today);
    bench.desk.borrow_mut().open_at_start(path.clone());
    bench.settle();
    bench.unlock();
    (bench, path)
}

impl Bench {
    /// Adds an entry and looks whether the dialog has come. If it has, it is
    /// closed.
    fn is_invited_after(&self, title: &str) -> bool {
        self.add_entry(title);
        let is_invited = self.dialog() == Dialog::Support;
        if is_invited {
            self.press("Maybe later");
            assert_eq!(self.dialog(), Dialog::None);
        }
        is_invited
    }

    fn save_by_hand(&self) {
        let preferences = self.window.global::<Preferences>();
        preferences.invoke_set_save_automatically(false);
        self.settle();
    }
}

/// Opens the database of [`known_until`] in another start of the program.
fn open_again(bench: &Bench, path: &Path, today: &str) {
    bench.set_day(today);
    bench.desk.borrow_mut().open_at_start(path.to_owned());
    bench.settle();
    bench.unlock();
}

#[test]
fn it_comes_once_when_it_is_time_and_then_after_months() {
    let (bench, path) = known_until(TOO_EARLY);
    assert!(!bench.is_invited_after("One"));
    bench.set_day(DUE);
    // Another day alone is no reason, and neither is a look at something.
    bench.wait(60);
    bench.select("Mail");
    assert_eq!(bench.dialog(), Dialog::None);
    bench.add_entry("Two");
    assert_eq!(bench.dialog(), Dialog::Support);
    assert!(bench.has("Thank you for using KeeMesh."));
    // The change is in the file already.
    assert_eq!(sample::titles_in(&path), ["Mail", "One", "Two"]);
    bench.press("Maybe later");
    assert_eq!((bench.dialog(), bench.page()), (Dialog::None, Page::Main));
    assert_eq!(noted(&bench, AGAIN).as_deref(), Some("2027-11-01"));
    // Once since the start, whatever day it is.
    bench.set_day("2028-11-01");
    assert!(!bench.is_invited_after("Three"));

    let folder = bench.folder.clone();
    drop(bench);
    start_again(&folder, move |bench| {
        open_again(bench, &path, "2027-10-31");
        assert!(!bench.is_invited_after("Four"));
        bench.set_day("2027-11-01");
        bench.add_entry("Five");
        assert_eq!(bench.dialog(), Dialog::Support);
        bench.press("Support");
        assert_eq!(bench.dialog(), Dialog::None);
        assert_eq!(noted(bench, AGAIN).as_deref(), Some("2029-05-01"));
        assert_eq!(noted(bench, "first_day").as_deref(), Some(FIRST));
    });
}

#[test]
fn each_way_to_close_it_counts_as_later() {
    let ways = ["Escape", "Close", "the end of the program", "a lock"];
    for_each(ways, |way| {
        let (bench, _) = known_until(DUE);
        bench.add_entry("One");
        assert_eq!(bench.dialog(), Dialog::Support, "{way}");
        match way {
            "Escape" => bench.key(Key::Escape),
            "Close" => bench.press_on_top("Close"),
            "a lock" => {
                bench.wait(LONG);
                assert_eq!(bench.page(), Page::Unlock);
            }
            _ => {
                bench.window.invoke_close_asked();
                bench.settle();
                assert!(bench.desk.borrow().has_quit());
            }
        }
        if way != "the end of the program" {
            assert_eq!(bench.dialog(), Dialog::None, "{way}");
        }
        assert_eq!(noted(&bench, AGAIN).as_deref(), Some("2027-11-01"), "{way}");
    });
}

/// An editor that is closed with a change, and nothing else.
#[test]
fn it_comes_after_an_editor_with_a_change() {
    type Act = fn(&Bench);
    let change_entry = |bench: &Bench| {
        bench.select("Mail");
        bench.run(Command::EditEntry);
        bench.type_text("box");
        bench.control_key('s');
    };
    let new_group = |bench: &Bench| {
        bench.run(Command::NewGroup);
        bench.type_text("Bank");
        bench.press_on_top("Create");
    };
    let change_group = |bench: &Bench| {
        bench.run(Command::EditGroup);
        bench.type_text("s");
        bench.press_on_top("Save");
    };
    let only_look = |bench: &Bench| {
        bench.select("Mail");
        bench.run(Command::EditEntry);
        bench.press("Save");
    };
    let give_up = |bench: &Bench| {
        bench.select("Mail");
        bench.run(Command::EditEntry);
        bench.type_text("box");
        bench.press("Cancel");
        bench.press_on_top("Discard");
    };
    let give_up_group = |bench: &Bench| {
        bench.run(Command::NewGroup);
        bench.press_on_top("Cancel");
    };
    let delete = |bench: &Bench| {
        bench.select("Mail");
        bench.run(Command::DeleteEntry);
    };
    let ways: [(&str, Act, bool); 7] = [
        ("a changed entry", change_entry, true),
        ("a new group", new_group, true),
        ("a changed group", change_group, true),
        ("an entry as it was", only_look, false),
        ("an entry given up", give_up, false),
        ("a group given up", give_up_group, false),
        ("a deleted entry", delete, false),
    ];
    for_each(ways, |(name, act, is_expected)| {
        let (bench, _) = known_until(DUE);
        act(&bench);
        assert_eq!(bench.question(), Question::None, "{name}");
        assert_eq!(bench.page(), Page::Main, "{name}");
        let is_invited = bench.dialog() == Dialog::Support;
        assert_eq!(is_invited, is_expected, "{name}: {:?}", bench.dialog());
        assert_eq!(noted(&bench, AGAIN).is_some(), is_expected, "{name}");
    });
}

/// Also on the page of an entry of the compact layout, to which the editor goes
/// back.
#[test]
fn it_comes_on_a_phone() {
    let (bench, _) = known_until(DUE);
    bench.resize(PHONE);
    bench.tap_row("Mail");
    assert_eq!(bench.page(), Page::Entry);
    bench.run(Command::EditEntry);
    bench.enter("Title", "Mailbox");
    bench.press("Save");
    assert_eq!(
        (bench.page(), bench.dialog()),
        (Page::Entry, Dialog::Support)
    );
}

/// What the user does while the change is still being written. The moment is over
/// then, and it is not made up for.
#[test]
fn it_never_comes_in_between() {
    fn run(bench: &Bench, command: Command) {
        bench.window.global::<Commands>().invoke_run(command);
    }
    type Act = fn(&Bench);
    let ways: [(&str, Act, Dialog); 12] = [
        (
            "an editor",
            |bench| run(bench, Command::NewEntry),
            Dialog::None,
        ),
        (
            "a form",
            |bench| run(bench, Command::NewGroup),
            Dialog::Group,
        ),
        (
            "the generator",
            |bench| run(bench, Command::Generator),
            Dialog::Generator,
        ),
        ("about", |bench| run(bench, Command::About), Dialog::About),
        (
            "the settings",
            |bench| run(bench, Command::Preferences),
            Dialog::None,
        ),
        (
            "the settings of the database",
            |bench| run(bench, Command::DatabaseSettings),
            Dialog::None,
        ),
        (
            "the start page",
            |bench| run(bench, Command::StartPage),
            Dialog::None,
        ),
        (
            "a dialog of the system",
            |bench| bench.window.global::<Shell>().invoke_save_copy(),
            Dialog::None,
        ),
        (
            "something that is dragged",
            |bench| bench.window.global::<Browser>().invoke_drag_row(1),
            Dialog::None,
        ),
        (
            "a search",
            |bench| bench.window.global::<Browser>().invoke_search("ma".into()),
            Dialog::None,
        ),
        ("a lock", |bench| run(bench, Command::Lock), Dialog::None),
        (
            "a closed database",
            |bench| run(bench, Command::CloseTab),
            Dialog::None,
        ),
    ];
    for_each(ways, |(name, act, dialog)| {
        let (bench, path) = known_until(DUE);
        bench.press("New entry");
        bench.type_text("One");
        bench.start_to_press("Save");
        assert!(bench.desk.borrow().is_busy(), "{name}: it is being saved");
        act(&bench);
        bench.settle();
        assert_eq!(bench.dialog(), dialog, "{name}");
        assert_eq!(noted(&bench, AGAIN), None, "{name}");
        assert_eq!(sample::titles_in(&path), ["Mail", "One"], "{name}");
    });
}

/// The user has gone to another database, which has nothing to do with the change.
#[test]
fn it_does_not_come_over_another_database() {
    let (bench, path) = known_until(DUE);
    bench.run(Command::StartPage);
    bench.create_database("Other");
    bench.select_tab("Example");
    bench.press("New entry");
    bench.type_text("One");
    bench.start_to_press("Save");
    bench
        .window
        .global::<Commands>()
        .invoke_run(Command::NextTab);
    bench.settle();
    assert_eq!(sample::titles_in(&path), ["Mail", "One"]);
    assert_eq!((bench.page(), bench.dialog()), (Page::Main, Dialog::None));
    assert_eq!(noted(&bench, AGAIN), None);
}

#[test]
fn it_does_not_come_over_a_menu_or_a_search_on_a_phone() {
    type Act = fn(&Bench);
    let ways: [(&str, Act); 2] = [
        ("a menu", |bench| {
            let compact = bench.window.global::<Compact>();
            compact.invoke_open_menu(CompactMenu::More);
        }),
        ("the field for a search", |bench| {
            bench
                .window
                .global::<Commands>()
                .invoke_run(Command::Search);
        }),
    ];
    for_each(ways, |(name, act)| {
        let (bench, path) = known_until(DUE);
        bench.resize(PHONE);
        bench.run(Command::NewEntry);
        bench.type_text("One");
        bench.start_to_press("Save");
        act(&bench);
        bench.settle();
        assert_eq!(bench.dialog(), Dialog::None, "{name}");
        assert_eq!(noted(&bench, AGAIN), None, "{name}");
        assert_eq!(sample::titles_in(&path), ["Mail", "One"], "{name}");
    });
}

#[test]
fn it_never_comes_at_the_start_or_over_a_locked_database() {
    let (bench, path) = known_until(DUE);
    let folder = bench.folder.clone();
    bench.run(Command::Lock);
    assert_eq!((bench.page(), bench.dialog()), (Page::Unlock, Dialog::None));
    bench.unlock();
    assert_eq!(bench.dialog(), Dialog::None);
    // A form with a change is saved by the lock, and nobody is there.
    bench.run(Command::NewGroup);
    bench.type_text("Bank");
    bench.wait(LONG);
    assert_eq!((bench.page(), bench.dialog()), (Page::Unlock, Dialog::None));
    bench.unlock();
    bench.wait(60);
    assert_eq!((bench.page(), bench.dialog()), (Page::Main, Dialog::None));
    assert!(bench.has("Bank"));
    drop(bench);
    start_again(&folder, move |bench| {
        assert_eq!(bench.dialog(), Dialog::None);
        open_again(bench, &path, DUE);
        bench.wait(60);
        assert_eq!(bench.dialog(), Dialog::None);
        assert_eq!(noted(bench, AGAIN), None);
    });
}

/// The message about it is enough for this moment, and so is that of the save that
/// succeeds later.
#[test]
fn it_does_not_come_after_a_save_that_has_failed() {
    let (bench, path) = known_until(DUE);
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    assert_eq!(bench.dialog(), Dialog::None);
    drop(blocked);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["Mail", "One"]);
    assert_eq!(bench.dialog(), Dialog::None);
    assert_eq!(noted(&bench, AGAIN), None);
    assert!(bench.is_invited_after("Two"));
}

#[test]
fn it_does_not_come_together_with_news_from_another_program() {
    let (bench, path) = known_until(DUE);
    bench.press("New entry");
    bench.type_text("One");
    // So late that only the save finds it.
    sample::add_outside(&path, "From outside");
    bench.press("Save");
    assert!(bench.has_text("KeeMesh has merged both states."));
    assert_eq!(bench.dialog(), Dialog::None);
    assert_eq!(noted(&bench, AGAIN), None);
    assert!(bench.is_invited_after("Two"));
}

#[test]
fn it_does_not_come_while_the_sync_asks_something() {
    let (bench, _) = known_until(TOO_EARLY);
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Example.kdbx");
    sample::create_other(&central);
    choose_central(&bench, &central);
    assert_eq!(state(&bench), "target-other-database");
    bench.press("Done");
    bench.set_day(DUE);
    assert!(!bench.is_invited_after("One"));
    assert_eq!(noted(&bench, AGAIN), None);
    // With another central file there is no question any more.
    create_central(&bench, &shared.join("Family.kdbx"));
    assert_eq!(state(&bench), "synced");
    bench.press("Done");
    assert!(bench.is_invited_after("Two"));
}

/// Closing waits for the last sync, and the list is still there as long as that runs.
#[test]
fn it_does_not_come_while_the_database_is_being_closed() {
    let (bench, _) = known_until(TOO_EARLY);
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    create_central(&bench, &shared.join("Example.kdbx"));
    bench.press("Done");
    bench.set_day(DUE);
    bench.press("New entry");
    bench.type_text("One");
    bench.start_to_press("Save");
    bench
        .window
        .global::<Commands>()
        .invoke_run(Command::CloseTab);
    bench.settle();
    assert_eq!((bench.page(), bench.dialog()), (Page::Start, Dialog::None));
    assert_eq!(noted(&bench, AGAIN), None);
}

/// A question about the former file follows when it has moved.
#[test]
fn it_does_not_come_while_the_file_moves() {
    let (bench, _) = known_until(DUE);
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    bench.save_by_hand();
    bench.add_entry("One");
    bench.run(Command::DatabaseSettings);
    bench.dialog.answer_later(vec![new.join("Example.kdbx")]);
    bench.window.global::<DatabaseSettings>().invoke_relocate();
    bench.start_to_press("Done");
    assert_eq!(bench.page(), Page::Main);
    bench.settle();
    assert_eq!(
        sample::titles_in(&new.join("Example.kdbx")),
        ["Mail", "One"]
    );
    assert_ne!(bench.question(), Question::None);
    assert_eq!(bench.dialog(), Dialog::None);
    assert_eq!(noted(&bench, AGAIN), None);
}

/// Whoever saves by hand has finished something when they have done that.
#[test]
fn by_hand_it_comes_after_the_save() {
    let (bench, path) = known_until(DUE);
    bench.save_by_hand();
    bench.add_entry("One");
    bench.wait(60);
    assert_eq!(bench.dialog(), Dialog::None);
    assert_eq!(sample::titles_in(&path), ["Mail"]);
    bench.run(Command::Save);
    assert_eq!(sample::titles_in(&path), ["Mail", "One"]);
    assert_eq!(bench.dialog(), Dialog::Support);
}

/// A save that ends says nothing about a change that was finished only after its
/// beginning.
#[test]
fn it_waits_until_the_last_change_is_saved() {
    let (bench, path) = known_until(TOO_EARLY);
    bench.save_by_hand();
    bench.add_entry("One");
    bench.set_day(DUE);
    let commands = bench.window.global::<Commands>();
    commands.invoke_run(Command::Save);
    commands.invoke_run(Command::NewEntry);
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_edited(EditorField::Title, "Two".into());
    editor.invoke_save();
    assert_eq!(bench.page(), Page::Main);
    bench.settle();
    assert_eq!(sample::titles_in(&path), ["Mail", "One"]);
    assert_eq!(bench.dialog(), Dialog::None);
    bench.run(Command::Save);
    assert_eq!(sample::titles_in(&path), ["Mail", "One", "Two"]);
    assert_eq!(bench.dialog(), Dialog::Support);
}

/// What was finished before a lock is over, also if it was thrown away.
#[test]
fn a_change_that_was_thrown_away_does_not_count_later() {
    let (bench, path) = known_until(DUE);
    bench.save_by_hand();
    bench.add_entry("One");
    bench.run(Command::Lock);
    bench.press("Discard");
    bench.unlock();
    bench.select("Mail");
    bench.run(Command::DeleteEntry);
    bench.run(Command::Save);
    assert!(!sample::titles_in(&path).contains(&"One".to_owned()));
    assert_eq!(bench.dialog(), Dialog::None);
    assert_eq!(noted(&bench, AGAIN), None);
}

/// A change that is saved on the way to something else is no end of anything.
#[test]
fn it_does_not_come_when_the_user_leaves_the_editor_for_something_else() {
    let (bench, path) = known_until(DUE);
    bench.select("Mail");
    bench.run(Command::EditEntry);
    bench.type_text("box");
    bench.select_in_tree("Example");
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.press_on_top("Save");
    assert_eq!(sample::titles_in(&path), ["boxMail"]);
    assert_eq!((bench.page(), bench.dialog()), (Page::Main, Dialog::None));
    assert_eq!(noted(&bench, AGAIN), None);
}

/// The button is for those who want it. It changes no day, but nobody is shown the
/// same dialog twice in a row.
#[test]
fn the_button_moves_no_day_without_support() {
    let (bench, path) = known_until(DUE);
    let file = config_file(bench.folder.path());
    let before = fs::read(&file).unwrap();
    bench.press("Support KeeMesh");
    assert_eq!(bench.dialog(), Dialog::Support);
    bench.press("Maybe later");
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(!bench.is_invited_after("One"));
    assert_eq!(fs::read(&file).unwrap(), before);
    let folder = bench.folder.clone();
    drop(bench);
    start_again(&folder, move |bench| {
        open_again(bench, &path, DUE);
        assert!(bench.is_invited_after("Two"));
        bench.press("Support KeeMesh");
        bench.press("Support");
        assert_eq!(noted(bench, AGAIN).as_deref(), Some("2028-08-01"));
    });
}

/// The first start writes nothing before the user agrees. The day on which they do is
/// the first one.
#[test]
fn the_first_day_is_that_of_the_first_use() {
    let setup = Setup {
        is_first_start: true,
        day: Some("2027-01-01"),
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    let file = config_file(bench.folder.path());
    assert_eq!(bench.question(), Question::FirstNote);
    assert!(!file.exists());
    bench.set_day(FIRST);
    bench.press("Understood");
    assert_eq!(noted(&bench, "first_day").as_deref(), Some(FIRST));
    assert_eq!(noted(&bench, AGAIN), None);
    bench.set_day(DUE);
    bench.save_by_hand();
    assert_eq!(noted(&bench, "first_day").as_deref(), Some(FIRST));
}

/// So nobody who has the program for a long time is asked after the first change with a
/// new version.
#[test]
fn settings_without_a_first_day_get_one_with_the_next_write() {
    let (bench, path) = known_until(DUE);
    let file = config_file(bench.folder.path());
    let folder = bench.folder.clone();
    drop(bench);
    let text = fs::read_to_string(&file).unwrap();
    let day = text.lines().find(|line| line.contains("\"first_day\""));
    let older = text.replace(&format!("{}\n", day.unwrap()), "");
    fs::write(&file, &older).unwrap();
    start_again(&folder, move |bench| {
        open_again(bench, &path, "2027-06-01");
        assert!(!bench.is_invited_after("One"));
        bench.save_by_hand();
        assert_eq!(noted(bench, "first_day").as_deref(), Some("2027-06-01"));
    });
}
