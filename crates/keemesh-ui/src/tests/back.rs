//! One step back at a time (UI-22, UI-28): Escape, and what a phone will call.

use slint::{ComponentHandle, platform::Key};

use super::bench::{Bench, open_on_shelf};
use crate::generated::{
    Command, DateOwner, DatePicker, Dialog, EntryEditor, Page, PathDialog, Question, Shell,
};

impl Bench {
    /// Goes one step back as a phone does. Returns whether there was one.
    pub(super) fn go_back(&self) -> bool {
        let was_step = self.window.global::<Shell>().invoke_back();
        self.settle();
        was_step
    }

    pub(super) fn dialog(&self) -> Dialog {
        self.window.global::<Shell>().get_dialog()
    }

    fn has_calendar(&self) -> bool {
        self.window.global::<DatePicker>().get_owner() != DateOwner::None
    }
}

#[test]
fn a_step_back_closes_only_what_lies_on_top() {
    let (bench, _) = open_on_shelf(Vec::new());
    bench.add_entry("Bakery");
    bench.press("Edit");
    bench
        .window
        .global::<EntryEditor>()
        .invoke_set_expires(true);
    bench.settle();
    bench.click_at(&bench.all("Expiry date")[0], 1);
    assert!(bench.has_calendar());

    // The calendar, then the page. It holds something new, so the step is a
    // question, and one more step takes that back.
    assert!(bench.go_back());
    assert!(!bench.has_calendar());
    assert_eq!(
        (bench.page(), bench.question()),
        (Page::EntryEditor, Question::None)
    );
    assert!(bench.go_back());
    assert_eq!(bench.question(), Question::LeaveEditor);
    assert!(bench.go_back());
    assert_eq!(
        (bench.page(), bench.question()),
        (Page::EntryEditor, Question::None)
    );
    assert!(bench.has("Expiry date"));

    // The generator above the editor.
    bench.press("Generate password");
    assert_eq!(bench.dialog(), Dialog::Generator);
    assert!(bench.go_back());
    assert_eq!(
        (bench.page(), bench.dialog()),
        (Page::EntryEditor, Dialog::None)
    );
}

#[test]
fn the_page_is_left_after_everything_above_it() {
    // The dialog for files cannot be shown, so the window asks for a path.
    let (bench, _) = open_on_shelf(vec![None]);
    bench.add_entry("Bakery");
    bench.press("Edit");
    bench.enter("Title", "Baker");
    bench.press("Save");

    bench.run(Command::History);
    assert_eq!(bench.page(), Page::History);
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Main);

    bench.run(Command::NewGroup);
    bench.type_text("Shops");
    assert!(bench.go_back());
    assert_eq!(bench.question(), Question::LeaveGroupForm);
    bench.press_on_top("Discard");
    assert_eq!(bench.dialog(), Dialog::None);

    bench.run(Command::Preferences);
    assert_eq!(bench.page(), Page::Preferences);
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Main);

    // Nothing is left to close: the system has to act.
    assert!(!bench.go_back());
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn both_keys_go_one_step_back() {
    let (bench, _) = open_on_shelf(Vec::new());
    for key in [Key::Escape, Key::Back] {
        bench.run(Command::Preferences);
        bench.run(Command::About);
        bench.key(key);
        assert_eq!(
            (bench.page(), bench.dialog()),
            (Page::Preferences, Dialog::None)
        );
        bench.key(key);
        assert_eq!(bench.page(), Page::Main);
    }
}

#[test]
fn a_path_that_is_asked_for_is_taken_back_first() {
    let bench = Bench::new();
    bench.press("New database");
    bench.press("Choose…");
    let is_asking = || bench.window.global::<PathDialog>().get_open();
    assert!(is_asking());
    assert!(bench.go_back());
    assert!(!is_asking());
    assert_eq!(bench.page(), Page::NewDatabase);
}
