//! The tree with its entries, and the editor and the history beside it (UI-12,
//! UI-15).

use keemesh_core::{edit, model::Time};
use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf, start_again},
    sample,
};
use crate::generated::{Browser, Command, EntryEditor, ListContent, Page, Question};

/// Shops ( Books, Garden ), Bank ( Cards ( Credit, which has expired ) ), and
/// Mail at the top. Books has an earlier version, Garden and Credit have an
/// attachment.
fn with_groups() -> (Bench, std::path::PathBuf) {
    let opened = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let shops = sample::group(database, root, "Shops", 1, now)?;
        let bank = sample::group(database, root, "Bank", 1, now)?;
        let cards = sample::group(database, bank, "Cards", 1, now)?;
        for (group, title) in [
            (root, "Mail"),
            (shops, "Garden"),
            (shops, "Books"),
            (cards, "Credit"),
        ] {
            let usual = sample::usual(title, title, "", 0);
            let entry = sample::entry(database, group, &usual, now, |version| {
                if title == "Credit" {
                    let times = version.times.get_or_insert_default();
                    times.expires = keemesh_core::model::Value::Known(true);
                    let earlier = Time::from_seconds(now.seconds() - 1_000);
                    times.expiry = keemesh_core::model::Value::Known(earlier);
                }
                if title == "Credit" || title == "Garden" {
                    let text = keemesh_core::secret::SecretBytes::copy_of(b"plan")?;
                    let file = keemesh_core::kdbx::Attachment::new(text, false);
                    version.set_attachment("plan.txt", file);
                }
                Ok(())
            })?;
            if title == "Books" {
                let mut version = database.entry(entry).expect("just added").current.copy()?;
                let text = keemesh_core::secret::SharedText::copy_of("new-invented-9")?;
                version.set_field("Password", text, true);
                edit::change_entry(database, entry, version, now)?;
            }
        }
        Ok(())
    });
    // Each test opens what it needs.
    let (bench, _) = &opened;
    for group in ["Shops", "Cards", "Bank"] {
        bench.toggle(group);
    }
    assert_eq!(bench.rows(TREE), ["Example", "Shops", "Bank", "Mail"]);
    opened
}

fn search_text(bench: &Bench) -> String {
    let browser = bench.window.global::<Browser>();
    browser.get_search_text().into()
}

/// Opens the editor for "Books" and enters something.
fn edit_books(bench: &Bench) {
    bench.select_in_tree("Shops");
    bench.select("Books");
    bench.run(Command::EditEntry);
    bench.type_text("New ");
    assert_eq!(bench.text_in("Title"), "New Books");
}

#[test]
fn the_tree_shows_the_entries_below_their_group() {
    let (bench, _) = with_groups();
    bench.toggle("Shops");
    bench.toggle("Bank");
    bench.toggle("Cards");
    let all = [
        "Example", "Shops", "Books", "Garden", "Bank", "Cards", "Credit", "Mail",
    ];
    assert_eq!(bench.rows(TREE), all);
    let state = |name| bench.row(name, TREE).accessible_description().unwrap();
    assert_eq!(
        (state("Credit").as_str(), state("Mail").as_str()),
        ("Expired, With attachments", "Mail")
    );
    assert_eq!(state("Garden"), "Garden, With attachments");
    // Also a group that has only entries stays open the next time.
    start_again(&bench.folder, move |bench| {
        bench.press("Example");
        bench.unlock();
        assert_eq!(bench.rows(TREE), all);
    });
}

#[test]
fn a_filter_shows_the_entries_with_attachments() {
    let (bench, _) = with_groups();
    let browser = bench.window.global::<Browser>();
    assert_eq!(browser.get_attached_count(), 2);
    bench.press("Attachments");
    assert_eq!(bench.rows(LIST), ["Credit", "Garden"]);
    // The list and the number follow every change.
    bench.select("Garden");
    bench.run(Command::DeleteEntry);
    assert_eq!(bench.rows(LIST), ["Credit"]);
    assert_eq!(browser.get_attached_count(), 1);
    bench.select("Credit");
    bench.run(Command::EditEntry);
    bench.select_tab("Fields and files");
    bench.press("Remove plan.txt");
    bench.press("Save");
    // The entry stays selected, now in the list of its group.
    assert_eq!(browser.get_content(), ListContent::Group);
    assert_eq!(bench.marked(LIST).as_deref(), Some("Credit"));
    assert_eq!(browser.get_attached_count(), 0);
    bench.press("Attachments");
    assert!(bench.rows(LIST).is_empty() && bench.has("No entry has an attachment."));
    bench.press("Expired");
    assert_eq!(bench.rows(LIST), ["Credit"]);
    bench.select_in_tree("Shops");
    assert_eq!(bench.rows(LIST), ["Books"]);
    assert_eq!(browser.get_content(), ListContent::Group);
}

#[test]
fn an_entry_in_the_tree_is_shown_in_the_list_of_its_group() {
    let (bench, _) = with_groups();
    bench.toggle("Shops");
    bench.select_in_tree("Garden");
    assert_eq!(bench.rows(LIST), ["Books", "Garden"]);
    assert_eq!(bench.marked(LIST).as_deref(), Some("Garden"));
    assert_eq!(bench.marked(TREE).as_deref(), Some("Garden"));
    // The usual keys act on it while the tree has the keyboard.
    bench.click_at(&bench.row("Books", TREE), 1);
    bench.control_key('b');
    assert_eq!(bench.clipboard.text().as_deref(), Some("Books"));
    bench.key(Key::DownArrow);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Garden"));
    bench.key(Key::LeftArrow);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Shops"));
    assert_eq!(bench.marked(LIST), None);
}

#[test]
fn what_is_selected_in_the_list_is_marked_in_the_tree() {
    let (bench, _) = with_groups();
    bench.select_in_tree("Shops");
    bench.select("Books");
    // The group is closed, so it stands for its entry.
    assert_eq!(bench.marked(TREE).as_deref(), Some("Shops"));
    bench.toggle("Shops");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Books"));
    bench.toggle("Shops");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Shops"));
    assert_eq!(bench.marked(LIST).as_deref(), Some("Books"));
    // What a search has found is to be seen as well.
    bench.enter("Search", "cred");
    assert_eq!(bench.marked(TREE), None);
    bench.select("Credit");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    // Something new goes where the mark is.
    bench.run(Command::NewEntry);
    let editor = bench.window.global::<EntryEditor>();
    assert_eq!(editor.get_group(), "Example / Bank / Cards");
}

#[test]
fn a_double_click_and_enter_open_an_entry_of_the_tree() {
    let (bench, _) = with_groups();
    bench.click_at(&bench.row("Mail", TREE), 2);
    assert_eq!(
        (bench.page(), bench.text_in("Title").as_str()),
        (Page::EntryEditor, "Mail")
    );
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Main);
    bench.toggle("Shops");
    bench.click_at(&bench.row("Shops", TREE), 1);
    bench.key(Key::DownArrow);
    bench.key(Key::Return);
    assert_eq!(bench.text_in("Title"), "Books");
    // What is typed goes into the editor.
    bench.type_text("New ");
    assert_eq!(bench.text_in("Title"), "New Books");
}

#[test]
fn an_entry_of_the_tree_is_deleted_and_dragged_like_one_of_the_list() {
    let (bench, file) = with_groups();
    bench.toggle("Shops");
    bench.drag(&bench.row("Books", TREE), "Bank");
    // An entry is no place for something else.
    bench.drag(&bench.row("Garden", TREE), "Mail");
    bench.click_at(&bench.row("Mail", TREE), 1);
    bench.key(Key::Delete);
    sample::read(&file, |database| {
        assert_eq!(database.root.entries.len(), 0);
        let count = |place: usize| database.root.groups[place].entries.len();
        assert_eq!((count(0), count(1)), (1, 1));
    });
}

#[test]
fn the_tree_leads_to_what_is_edited() {
    let (bench, _) = with_groups();
    bench.enter("Search", "cred");
    bench.select("Credit");
    bench.run(Command::EditEntry);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Credit"));
    // The search and the filter are still there.
    assert_eq!(search_text(&bench), "cred");
    assert!(bench.has("Expired") && bench.rows(LIST).is_empty());
    // A closed group stands for what is edited in it.
    bench.toggle("Bank");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    bench.key(Key::Escape);
    assert_eq!(bench.rows(LIST), ["Credit"]);

    bench.select_in_tree("Shops");
    bench.run(Command::NewEntry);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Shops"));
    bench.type_text("Zoo");
    bench.press("Save");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Zoo"));
}

#[test]
fn without_a_change_the_editor_is_left_at_once() {
    let (bench, _) = with_groups();
    bench.toggle("Shops");
    let open = || {
        bench.select_in_tree("Books");
        bench.run(Command::EditEntry);
        assert_eq!(bench.page(), Page::EntryEditor);
    };
    let is_left = || {
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::None, Page::Main)
        );
    };
    open();
    // The entry that is open is no reason to leave.
    bench.select_in_tree("Books");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.select_in_tree("Garden");
    is_left();
    assert_eq!(bench.marked(LIST).as_deref(), Some("Garden"));
    open();
    bench.select_in_tree("Bank");
    is_left();
    open();
    bench.press("Expired");
    is_left();
    assert_eq!(bench.rows(LIST), ["Credit"]);
    open();
    bench.control_key('f');
    assert_eq!(bench.page(), Page::EntryEditor);
    // A blank asks for nothing; every letter goes into the search.
    bench.type_text(" ");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.type_text("gard");
    is_left();
    assert_eq!(
        (search_text(&bench).as_str(), bench.rows(LIST)),
        (" gard", vec!["Garden".to_owned()])
    );
}

#[test]
fn with_changes_the_choice_waits_for_the_answer() {
    let (bench, file) = with_groups();
    bench.toggle("Shops");
    edit_books(&bench);
    bench.select_in_tree("Mail");
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.press("Discard");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(bench.marked(LIST).as_deref(), Some("Mail"));

    edit_books(&bench);
    bench.press("Expired");
    bench.key(Key::Return);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Main)
    );
    assert_eq!(bench.rows(LIST), ["Credit"]);
    let titles = |database: &keemesh_core::model::Database| {
        let entries = database.root.groups[0].entries.iter();
        let titles = entries.map(|entry| entry.current.title().to_owned());
        titles.collect::<Vec<_>>()
    };
    let mut saved = sample::read(&file, titles);
    saved.sort();
    assert_eq!(saved, ["Garden", "New Books"]);
}

#[test]
fn a_new_entry_asks_about_the_one_that_is_edited() {
    let (bench, _) = with_groups();
    edit_books(&bench);
    bench.press("New entry");
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.key(Key::Return);
    assert_eq!(
        (bench.page(), bench.text_in("Title").as_str()),
        (Page::EntryEditor, "")
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Shops"));
}

#[test]
fn back_leaves_everything_as_it_was() {
    let (bench, _) = with_groups();
    bench.toggle("Shops");
    edit_books(&bench);
    let is_untouched = || {
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::None, Page::EntryEditor)
        );
        assert_eq!(bench.text_in("Title"), "New Books");
        assert_eq!(bench.marked(TREE).as_deref(), Some("Books"));
        assert_eq!(search_text(&bench), "");
    };
    bench.select_in_tree("Bank");
    bench.key(Key::Escape);
    is_untouched();
    bench.control_key('f');
    bench.type_text("g");
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.key(Key::Escape);
    is_untouched();
    // The key is not in the search any more, and nothing waits any longer.
    bench.type_text("x");
    is_untouched();
    bench.press("Save");
    assert_eq!(bench.marked(LIST).as_deref(), Some("New Books"));
}

#[test]
fn a_mistake_keeps_the_editor_open_and_ends_the_choice() {
    let (bench, _) = with_groups();
    edit_books(&bench);
    bench.select_tab("Fields and files");
    bench.press("Add field");
    bench.enter("Value of New field", "a value");
    bench.select_in_tree("Bank");
    bench.key(Key::Return);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::EntryEditor)
    );
    assert!(bench.has("Enter a name."));
    bench.enter("Name of the field", "Number");
    bench.press("Save");
    // Not the group that was chosen before.
    assert_eq!(bench.marked(LIST).as_deref(), Some("New Books"));
}

#[test]
fn whoever_types_a_search_goes_on_typing_after_the_question() {
    let (bench, _) = with_groups();
    edit_books(&bench);
    bench.control_key('f');
    bench.type_text("g");
    bench.press("Discard");
    // The caret comes back a moment after the dialog has gone.
    bench.redraw();
    bench.type_text("ard");
    assert_eq!(search_text(&bench), "gard");
    assert_eq!(bench.rows(LIST), ["Garden"]);
}

/// The list is not there, so nobody sees what a key would act on.
#[test]
fn no_key_acts_on_the_list_behind_the_editor() {
    let (bench, file) = with_groups();
    edit_books(&bench);
    for command in [
        Command::DeleteEntry,
        Command::CopyPassword,
        Command::CopyUserName,
        Command::MoveEntry,
        Command::EditEntry,
    ] {
        bench.run(command);
    }
    assert_eq!(bench.clipboard.text(), None);
    assert_eq!(bench.text_in("Title"), "New Books");
    let count = sample::read(&file, |database| database.root.groups[0].entries.len());
    assert_eq!(count, 2);
}

#[test]
fn the_history_is_beside_the_tree_as_well() {
    let (bench, _) = with_groups();
    bench.select_in_tree("Shops");
    bench.select("Books");
    bench.run(Command::History);
    assert_eq!(bench.page(), Page::History);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Books"));
    bench.select_in_tree("Garden");
    assert_eq!(
        (bench.page(), bench.marked(LIST).as_deref()),
        (Page::Main, Some("Garden"))
    );
    bench.select("Books");
    bench.run(Command::History);
    bench.enter("Search", "mail");
    assert_eq!(
        (bench.page(), bench.rows(LIST)),
        (Page::Main, vec!["Mail".to_owned()])
    );
}

#[test]
fn the_sections_are_reached_with_the_arrow_keys() {
    let (bench, _) = with_groups();
    bench.select("Mail");
    bench.run(Command::EditEntry);
    let tabs = bench.all("Sections").remove(0);
    assert_eq!(
        tabs.accessible_role(),
        Some(i_slint_backend_testing::AccessibleRole::TabList)
    );
    // From the title back to the row of the sections.
    bench.key(Key::Backtab);
    bench.key(Key::End);
    assert!(bench.has("There is no earlier version yet. Every change adds one."));
    bench.key(Key::LeftArrow);
    bench.key(Key::LeftArrow);
    assert!(bench.has("Key or address"));
    bench.key(Key::Home);
    // The keyboard stays in the row.
    bench.key(Key::RightArrow);
    assert!(bench.has("Add field"));
    // Escape works from everywhere.
    bench.select_tab("Icon");
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Main);
}
