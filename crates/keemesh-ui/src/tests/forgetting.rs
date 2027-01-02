//! After locking, nothing of the content is left in the window: not on the
//! screen, not in a field, not in a list (SEC-03).

use std::fmt::Debug;

use keemesh_core::{
    kdbx::Attachment,
    model::{Database, Time, Value},
    secret::{SecretBytes, SharedText},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, platform::Key};

use super::{
    bench::{Bench, LONG, TREE, open_filled_on_shelf},
    fingers::PHONE,
    icons::{GREEN, RED, add_group_with, add_icon},
    sample,
};
#[allow(clippy::wildcard_imports)]
use crate::generated::*;

/// Part of every text of the database in this test.
const MARK: &str = "quokka";

/// What a property of the window can hold.
trait Held {
    fn held(&self) -> String;
}

impl Held for SharedString {
    fn held(&self) -> String {
        self.to_string()
    }
}

impl Held for SetupConcern {
    fn held(&self) -> String {
        format!("{self:?}")
    }
}

impl Held for SyncInfo {
    fn held(&self) -> String {
        format!("{self:?}")
    }
}

impl Held for ObjectIcon {
    fn held(&self) -> String {
        format!("{self:?}")
    }
}

impl<T: Debug + 'static> Held for ModelRc<T> {
    fn held(&self) -> String {
        format!("{:?}", self.iter().collect::<Vec<_>>())
    }
}

/// Lists the texts, lists and pictures of globals with their values.
macro_rules! properties {
    ($window:expr; $($global:ident: $($get:ident)+;)*) => {
        vec![$($((
            format!("{}.{}", stringify!($global), &stringify!($get)["get_".len()..]),
            $window.global::<$global>().$get().held(),
        ),)+)*]
    };
}

/// Every text, every list and every picture that the program gives to the
/// window. Dates are texts as well.
fn properties(window: &MainWindow) -> Vec<(String, String)> {
    properties! { window;
        Browser: get_tree get_entries get_search_text get_group_menu get_entry_menu
            get_main_menu get_dragged_name;
        Compact: get_way get_menu_title get_menu_entries;
        LoadCentral: get_central get_path get_path_problem get_path_problem_detail
            get_problem;
        CentralSetup: get_places get_place get_shown get_address get_other_address get_path
            get_user get_problem_field get_problem get_problem_detail get_concern get_way
            get_items get_name get_failure;
        DatabaseSettings: get_path get_place_problem get_problem get_sync;
        Details: get_title get_path get_fields get_notes get_tags get_attachments get_codes
            get_created get_modified get_expiry get_icon;
        IconPicker: get_search get_own get_built_in get_notes;
        IconRemoval: get_replacements get_search;
        IconMenu: get_entries;
        IconList: get_databases get_search get_rows get_notes;
        IconRenaming: get_name get_problem get_icon;
        GroupForm: get_parent get_name get_notes get_expiry get_name_problem
            get_expiry_problem get_problem get_icon;
        TargetGroup: get_object get_groups;
        Generator: get_password get_groups get_also_include get_exclude get_problem;
        Questions: get_name get_error get_time get_path get_link get_rescued;
        PathDialog: get_title get_path get_problem get_problem_detail;
        EntryEditor: get_group get_name get_title get_user_name get_password get_address
            get_tags get_expiry get_notes get_fields get_attachments get_large_attachment
            get_code_key get_expiry_problem get_code_problem get_problem get_icon;
        DatePicker: get_days;
        ErrorTexts: get_date_example get_forbidden_characters;
        History: get_title get_versions get_parts get_problem;
        Preferences: get_unwatched;
        Shell: get_version get_repository get_window_title get_tabs get_notices;
        StartPage: get_databases;
        Support: get_page;
        NewDatabase: get_name get_path get_key_file get_name_problem get_path_problem
            get_path_problem_detail get_password_problem get_problem;
        Unlock: get_name get_path get_key_file get_problem get_costs get_rescued_path
            get_rescued_because get_waiting_because;
    }
}

/// The names of the texts, lists and pictures in the files of the window.
fn declared() -> Vec<String> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/ui/state");
    let mut names = Vec::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        let mut global = String::new();
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("export global ") {
                name.trim_end_matches(" {").clone_into(&mut global);
            }
            let line = line.trim_start();
            let rest = line.strip_prefix("in property <");
            let rest = rest.or_else(|| line.strip_prefix("in-out property <"));
            if let Some((kind, name)) = rest.and_then(|rest| rest.split_once("> "))
                && (["string", "ObjectIcon", "SyncInfo", "SetupConcern"].contains(&kind)
                    || kind.starts_with('['))
            {
                let end = name.find([';', ':']).unwrap();
                names.push(format!("{global}.{}", name[..end].replace('-', "_")));
            }
        }
    }
    names.sort();
    names
}

#[test]
fn every_text_and_list_of_the_window_is_looked_at() {
    let bench = Bench::new();
    let mut names: Vec<_> = properties(&bench.window)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort();
    assert_eq!(names, declared());
}

fn fill(database: &mut Database, now: Time) -> keemesh_core::Result<()> {
    let text = |text: &str| SharedText::copy_of(&format!("{text} {MARK}")).unwrap();
    let icon = add_icon(database, "Icon quokka", RED, now);
    add_icon(database, "Unused quokka", GREEN, now);
    let group = add_group_with(database, "Group quokka", icon, now)?;
    sample::group(database, group, "Inner quokka", 1, now)?;
    let usual = sample::usual("Title quokka", "User quokka", "https://quokka.example", 0);
    let entry = sample::entry(database, group, &usual, now, |version| {
        version.set_field("Notes", text("Notes"), false);
        version.set_field("Own quokka", text("Value"), true);
        let content = SecretBytes::from(MARK.as_bytes().to_vec());
        version.set_attachment("quokka.txt", Attachment::new(content, false));
        version.tags = Some(text("tag"));
        version.custom_icon = Value::Known(icon);
        Ok(())
    })?;
    let mut version = database.entry(entry).unwrap().current.copy()?;
    version.set_field("Password", text("Password"), true);
    keemesh_core::edit::change_entry(database, entry, version, now)?;
    Ok(())
}

/// Where the mark or a picture of the database is still to be found.
fn traces(bench: &Bench) -> Vec<String> {
    bench.redraw();
    let ready = format!("state: {:?}", PictureState::Ready);
    let mut found: Vec<_> = properties(&bench.window)
        .into_iter()
        .filter(|(_, value)| value.contains(MARK) || value.contains(&ready))
        .map(|(name, _)| name)
        .collect();
    let names = bench.names();
    found.extend(names.into_iter().filter(|name| name.contains(MARK)));
    found
}

/// Opens the database, lets `act` show something of it and locks by time.
/// After that the page of the database asks for its password.
#[track_caller]
fn shows_and_forgets(act: impl FnOnce(&Bench)) {
    shows_and_forgets_on(Page::Unlock, act);
}

#[track_caller]
fn shows_and_forgets_on(page: Page, act: impl FnOnce(&Bench)) {
    let (bench, _) = open_filled_on_shelf(Vec::new(), fill);
    bench.select("Group quokka");
    if bench.row("Group quokka", TREE).accessible_expanded() == Some(false) {
        bench.toggle("Group quokka");
    }
    // The tree has the name of the entry as well.
    assert_eq!(bench.rows(TREE).last().unwrap(), "Title quokka");
    bench.select("Title quokka");
    act(&bench);
    assert!(!traces(&bench).is_empty());
    bench.wait(LONG);
    assert_eq!(bench.page(), page);
    assert_eq!(traces(&bench), Vec::<String>::new());
}

#[test]
fn the_main_view_is_forgotten() {
    shows_and_forgets(|bench| {
        bench.press("Show Password");
        bench.press("Show Own quokka");
        let shown = traces(bench);
        assert!(shown.contains(&"Details.fields".to_owned()), "{shown:?}");
    });
}

#[test]
fn a_search_is_forgotten() {
    shows_and_forgets(|bench| bench.enter("Search", MARK));
}

#[test]
fn the_editor_is_forgotten() {
    shows_and_forgets(|bench| {
        bench.press("Edit");
        bench.press("Show password");
        for section in ["Fields and files", "One-time code", "Icon", "History"] {
            bench.select_tab(section);
        }
        for name in ["EntryEditor.password", "EntryEditor.icon", "Browser.tree"] {
            assert!(traces(bench).contains(&name.to_owned()), "{name}");
        }
    });
}

/// Names and pictures of the icons, wherever they are shown (ICON-20).
#[test]
fn icons_are_forgotten() {
    shows_and_forgets(|bench| {
        bench.press("Edit");
        bench.select_tab("Icon");
        assert!(traces(bench).contains(&"IconPicker.own".to_owned()));
        bench.press("Remove icon");
        assert_eq!(bench.question(), Question::RemoveIcons);
        assert!(traces(bench).contains(&"IconRemoval.replacements".to_owned()));
    });
    let list = |act: fn(&Bench)| {
        move |bench: &Bench| {
            bench.run(Command::Preferences);
            bench.open_section("Icons");
            bench.select("Icon quokka");
            assert!(traces(bench).contains(&"IconList.rows".to_owned()));
            act(bench);
        }
    };
    let acts: [fn(&Bench); 3] = [
        |bench| bench.enter("Search icons", MARK),
        |bench| {
            bench.press("Rename…");
            assert!(traces(bench).contains(&"IconRenaming.icon".to_owned()));
        },
        |bench| bench.press("Remove…"),
    ];
    for act in acts {
        std::thread::spawn(move || shows_and_forgets_on(Page::Preferences, list(act)))
            .join()
            .unwrap();
    }
}

#[test]
fn the_history_is_forgotten() {
    shows_and_forgets(|bench| {
        bench.press("History (1)");
        assert_eq!(bench.page(), Page::History);
        bench.press("Show Password");
        assert!(traces(bench).contains(&"History.parts".to_owned()));
    });
}

#[test]
fn the_dialogs_for_groups_are_forgotten() {
    shows_and_forgets(|bench| bench.run(Command::EditGroup));
    shows_and_forgets_in_a_thread(|bench| bench.run(Command::MoveEntry));
}

/// A second program needs a thread of its own, see `start_again`.
fn shows_and_forgets_in_a_thread(act: impl FnOnce(&Bench) + Send + 'static) {
    std::thread::spawn(|| shows_and_forgets(act))
        .join()
        .unwrap();
}

/// The name of an attachment is in the path that is suggested.
#[test]
fn a_suggested_path_is_forgotten() {
    shows_and_forgets(|bench| {
        bench.press("Save quokka.txt as…");
        assert!(traces(bench).contains(&"PathDialog.path".to_owned()));
    });
}

#[test]
fn questions_are_forgotten() {
    shows_and_forgets(|bench| {
        bench.run(Command::DeleteEntry);
        bench.select("Recycle bin");
        bench.select("Title quokka");
        bench.key(Key::Delete);
        assert_eq!(bench.question(), Question::DeleteEntryForGood);
    });
}

/// The page of an entry, its menu and the matches (UI-22, UI-23, UI-25).
#[test]
fn the_compact_layout_is_forgotten() {
    let on_a_phone = |act: fn(&Bench)| {
        shows_and_forgets_in_a_thread(move |bench| {
            bench.resize(PHONE);
            assert_eq!(bench.page(), Page::Entry);
            act(bench);
        });
    };
    on_a_phone(|bench| {
        bench.press("Show Password");
        // The bar has the title as well.
        bench.swipe(-600.0);
        let shown = traces(bench);
        assert!(shown.contains(&"Details.fields".to_owned()), "{shown:?}");
    });
    on_a_phone(|bench| {
        assert!(bench.go_back());
        bench.hold(&bench.row("Title quokka", TREE));
        assert!(traces(bench).contains(&"Compact.menu_title".to_owned()));
    });
    on_a_phone(|bench| {
        assert!(bench.go_back());
        bench.change_form();
        let shown = traces(bench);
        assert!(shown.contains(&"Compact.way".to_owned()), "{shown:?}");
    });
    on_a_phone(|bench| {
        bench.run(Command::Search);
        bench.type_text(MARK);
        let shown = traces(bench);
        assert!(shown.contains(&"Browser.entries".to_owned()), "{shown:?}");
        assert!(shown.contains(&"Browser.search_text".to_owned()));
    });
}
