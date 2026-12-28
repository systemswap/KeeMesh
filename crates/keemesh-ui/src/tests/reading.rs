//! Files that are still being read for a form when the user goes on: nothing of
//! what was chosen gets lost without a word (SEC-03).

use std::path::{Path, PathBuf};

use slint::ComponentHandle;

use super::{
    bench::{Bench, LONG, open_filled_on_shelf},
    sample,
};
use crate::generated::{EntryEditor, Page, Question};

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
