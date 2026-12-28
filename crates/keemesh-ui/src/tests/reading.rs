//! Files that are still being read for a form when the user goes on: nothing of
//! what was chosen gets lost without a word (SEC-03, ICON-21a).

use std::path::{Path, PathBuf};

use slint::ComponentHandle;

use super::{
    bench::{Bench, LONG, open_filled_on_shelf},
    icons::{BLUE, RED, icon_of, names_in},
    sample,
};
use crate::{
    generated::{Command, EntryEditor, GroupForm, IconPicker, Page, Question},
    presenter::icon_choice::testing::picture,
};

/// A program with an editor for a new entry "One".
fn with_new_entry() -> (Bench, PathBuf) {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |_, _| Ok(()));
    bench.press("New entry");
    bench.type_text("One");
    (bench, file)
}

impl Bench {
    /// Chooses an attachment and comes back while it is being read.
    fn begin_to_add_attachment(&self, name: &str, content: &[u8]) {
        self.choose_next(&[(name, content)]);
        self.window.global::<EntryEditor>().invoke_add_attachment();
        // The dialog has answered.
        self.desk.borrow_mut().take_over_one();
    }

    /// Chooses pictures for the icon and comes back while the first one is
    /// being read.
    fn begin_to_add_pictures(&self, files: &[(&str, &[u8])]) {
        self.choose_next(files);
        let picker = self.window.global::<IconPicker>();
        picker.invoke_add();
        while !picker.get_importing() {
            self.desk.borrow_mut().take_over_one();
        }
    }
}

fn attachments_in(file: &Path) -> Vec<String> {
    sample::read(file, |database| {
        let entries = database.root.entries.iter();
        let files = entries.flat_map(|entry| &entry.current.attachments);
        files.map(|file| file.name.expose().to_owned()).collect()
    })
}

#[test]
fn saving_waits_for_an_attachment() {
    let (bench, file) = with_new_entry();
    bench.begin_to_add_attachment("contract.txt", b"invented");
    bench.window.global::<EntryEditor>().invoke_save();
    assert_eq!(bench.page(), Page::EntryEditor);
    assert!(!bench.is_enabled("Save"));
    bench.settle();
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(attachments_in(&file), ["contract.txt"]);
}

/// Otherwise nobody would read why.
#[test]
fn an_editor_stays_open_if_a_file_cannot_be_read() {
    let (bench, file) = with_new_entry();
    // It is deleted before it is read.
    let gone = bench.folder.path().join("gone.txt");
    bench.dialog.answer_later(vec![gone]);
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_add_attachment();
    bench.desk.borrow_mut().take_over_one();
    editor.invoke_save();
    bench.settle();
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_ne!(editor.get_problem(), "");
    assert!(sample::titles_in(&file).is_empty());
    bench.press("Save");
    assert_eq!(sample::titles_in(&file), ["One"]);
}

#[test]
fn leaving_asks_while_a_file_is_being_read() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let usual = sample::usual("One", "somebody", "", 0);
        sample::entry(database, root, &usual, now, |_| Ok(())).map(|_| ())
    });
    bench.select("One");
    bench.press("Edit");
    bench.begin_to_add_attachment("contract.txt", b"invented");
    bench.window.global::<EntryEditor>().invoke_cancel();
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.press_on_top("Save");
    assert_eq!(attachments_in(&file), ["contract.txt"]);
}

/// The lock does not wait. It saves what was entered and says what is missing.
#[test]
fn the_lock_tells_that_a_file_was_not_added() {
    let (bench, file) = with_new_entry();
    bench.begin_to_add_attachment("contract.txt", b"invented");
    bench.pass(LONG);
    bench.settle();
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(sample::titles_in(&file), ["One"]);
    assert!(attachments_in(&file).is_empty());
    let text = "The database was locked before the chosen files were read.";
    assert!(bench.has_text(text), "{:?}", bench.names());
}

#[test]
fn saving_waits_for_pictures() {
    let (bench, file) = with_new_entry();
    bench.select_tab("Icon");
    bench.begin_to_add_pictures(&[("red.png", &picture(RED)), ("blue.png", &picture(BLUE))]);
    bench.window.global::<EntryEditor>().invoke_save();
    assert_eq!(bench.page(), Page::EntryEditor);
    assert!(!bench.is_enabled("Save"));
    bench.settle();
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(names_in(&file), ["red", "blue"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("blue"));
}

#[test]
fn an_editor_stays_open_if_a_picture_cannot_be_used() {
    let (bench, file) = with_new_entry();
    bench.select_tab("Icon");
    bench.begin_to_add_pictures(&[("red.png", &picture(RED)), ("notes.txt", b"no picture")]);
    bench.window.global::<EntryEditor>().invoke_save();
    bench.settle();
    assert_eq!(bench.page(), Page::EntryEditor);
    assert!(bench.has_text("Not added: notes.txt."));
    assert!(names_in(&file).is_empty());
    bench.press("Save");
    assert_eq!(names_in(&file), ["red"]);
}

#[test]
fn a_group_waits_for_its_picture() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |_, _| Ok(()));
    bench.run(Command::NewGroup);
    bench.enter("Name", "Money");
    bench.begin_to_add_pictures(&[("red.png", &picture(RED))]);
    bench.window.global::<GroupForm>().invoke_save();
    let count = |file: &Path| sample::read(file, |database| database.root.groups.len());
    assert_eq!(count(&file), 0);
    bench.settle();
    assert_eq!((count(&file), names_in(&file).len()), (1, 1));
}
