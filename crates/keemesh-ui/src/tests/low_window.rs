//! Dialogs in the lowest window: the content is moved, the title and the buttons
//! stay in sight (UI-05a).

use std::sync::Arc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, LogicalSize, ModelRc, VecModel, platform::Key};

use super::{
    bench::{Bench, Setup},
    fingers::SMALLEST,
    fitting::with_text_sizes,
};
use crate::generated::{
    CentralSetup, Dialog, Generator, GroupForm, IconRenaming, LoadCentral, PathDialog, Question,
    Questions, ServerItem, SetupConcern, SetupStep, Shell, TargetGroup,
};

/// The dialog after this one. A new one has to be added here, otherwise the
/// tests cannot be built.
fn next_dialog(dialog: Dialog) -> Option<Dialog> {
    Some(match dialog {
        Dialog::None => Dialog::About,
        Dialog::About => Dialog::Support,
        Dialog::Support => Dialog::Generator,
        Dialog::Generator => Dialog::Group,
        Dialog::Group => Dialog::TargetGroup,
        Dialog::TargetGroup => Dialog::LoadCentral,
        Dialog::LoadCentral => Dialog::CentralSetup,
        Dialog::CentralSetup => return None,
    })
}

/// The same for the steps of the setup.
fn next_step(step: SetupStep) -> Option<SetupStep> {
    Some(match step {
        SetupStep::Places => SetupStep::Fields,
        SetupStep::Fields => SetupStep::Folders,
        SetupStep::Folders => SetupStep::Concern,
        SetupStep::Concern => SetupStep::Login,
        SetupStep::Login => return None,
    })
}

/// The same for the questions.
fn next_question(question: Question) -> Option<Question> {
    Some(match question {
        Question::None => Question::FirstNote,
        Question::FirstNote => Question::LeaveEditor,
        Question::LeaveEditor => Question::LeaveGroupForm,
        Question::LeaveGroupForm => Question::UnsavedLock,
        Question::UnsavedLock => Question::UnsavedClose,
        Question::UnsavedClose => Question::UnsavedQuit,
        Question::UnsavedQuit => Question::DiscardChanges,
        Question::DiscardChanges => Question::DeleteEntryForGood,
        Question::DeleteEntryForGood => Question::DeleteGroupForGood,
        Question::DeleteGroupForGood => Question::EmptyRecycleBin,
        Question::EmptyRecycleBin => Question::RemoveDatabase,
        Question::RemoveDatabase => Question::RemoveMissingDatabase,
        Question::RemoveMissingDatabase => Question::TrashFile,
        Question::TrashFile => Question::TrashLinkedFile,
        Question::TrashLinkedFile => Question::DeleteFileForGood,
        Question::DeleteFileForGood => Question::NeverLock,
        Question::NeverLock => Question::RemoveIcons,
        Question::RemoveIcons => Question::RemoveUnusedIcons,
        Question::RemoveUnusedIcons => Question::ReplaceIcon,
        Question::ReplaceIcon => Question::LeaveIconName,
        Question::LeaveIconName => Question::SetUpCentral,
        Question::SetUpCentral => Question::CreateCentralAgain,
        Question::CreateCentralAgain => Question::ReplaceCentral,
        Question::ReplaceCentral => Question::OpenCostlyCentral,
        Question::OpenCostlyCentral => Question::ConvertCentral,
        Question::ConvertCentral => Question::OverwriteCentral,
        Question::OverwriteCentral => Question::ConvertDatabase,
        Question::ConvertDatabase => Question::SyncWithOtherClock,
        Question::SyncWithOtherClock => Question::ForgetCentral,
        Question::ForgetCentral => Question::OtherName,
        Question::OtherName => Question::FormerFile,
        Question::FormerFile => Question::SharedFormerFile,
        Question::SharedFormerFile => Question::FormerFileAsCentral,
        Question::FormerFileAsCentral => Question::FormerFileOnlyAsCentral,
        Question::FormerFileOnlyAsCentral => Question::FormerFileForGood,
        Question::FormerFileForGood => return None,
    })
}

const LONG_NAME: &str = "Passwords of the family, common database for all of us";
const LONG_PATH: &str =
    "/home/user/Documents/Databases of the family/Common/Passwords of all of us.kdbx";

impl Bench {
    pub(super) fn elements(&self, type_name: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_element_type_name(&self.window, type_name).collect()
    }

    fn window_size(&self) -> LogicalSize {
        let window = self.window.window();
        window.size().to_logical(window.scale_factor())
    }

    /// What is wrong with the dialog on top: a title or a button that cannot be
    /// seen in full, or no room for the content.
    pub(super) fn hidden_parts(&self) -> Vec<String> {
        let window = self.window_size();
        let Some(buttons) = self.elements("CardButtons").pop() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut check = |what: &str, element: &ElementHandle| {
            let (corner, size) = (element.absolute_position(), element.size());
            let is_inside = corner.x >= 0.0
                && corner.y >= 0.0
                && corner.x + size.width <= window.width
                && corner.y + size.height <= window.height;
            if !is_inside {
                let name = element.accessible_label().unwrap_or_default();
                out.push(format!("{what} \"{name}\" at {corner:?} with {size:?}"));
            }
        };
        let is_button =
            |element: &ElementHandle| element.accessible_role() == Some(AccessibleRole::Button);
        let query = buttons.query_descendants().match_predicate(is_button);
        let found = query.find_all();
        assert!(!found.is_empty(), "a dialog has a button");
        check("the row of buttons", &buttons);
        for button in &found {
            check("the button", button);
        }
        let end_of =
            |element: &ElementHandle| element.absolute_position().y + element.size().height;
        let last = found.iter().map(end_of).fold(0.0, f32::max);
        if let Some(title) = self.elements("Heading").iter().rfind(|title| {
            // The one of the dialog, not one of the page below it.
            title.absolute_position().y < buttons.absolute_position().y
        }) {
            check("the title", title);
        }
        let content = self.elements("CardContent").pop();
        let content = content.expect("a dialog has a content");
        check("the content", &content);
        let end = end_of(&buttons);
        if end - last < 10.0 {
            out.push(format!("only {} px below the buttons", end - last));
        }
        // A short content has all the room that it needs.
        if content.size().height < 40.0 && end > window.height - 40.0 {
            out.push(format!("only {} px for the content", content.size().height));
        }
        out
    }

    fn show_question(&self, question: Question) {
        let questions = self.window.global::<Questions>();
        questions.set_name(LONG_NAME.into());
        questions.set_path(LONG_PATH.into());
        questions.set_link(LONG_PATH.into());
        questions.set_time("2026-12-29 12:00".into());
        questions.set_count(2);
        questions.set_open(question);
        self.redraw();
    }

    fn show_dialog(&self, dialog: Dialog) {
        let window = &self.window;
        let texts = window.global::<LoadCentral>();
        texts.set_central(LONG_PATH.into());
        texts.set_path(LONG_PATH.into());
        texts.set_path_problem("write-exists".into());
        let generator = window.global::<Generator>();
        generator.set_for_field(true);
        generator.set_groups(ModelRc::new(VecModel::from(vec![true; 9])));
        window.global::<GroupForm>().set_parent(LONG_NAME.into());
        window.global::<TargetGroup>().set_object(LONG_NAME.into());
        window.global::<Shell>().set_dialog(dialog);
        self.redraw();
    }

    fn show_step(&self, step: SetupStep) {
        let setup = self.window.global::<CentralSetup>();
        setup.set_place("webdav".into());
        setup.set_further(true);
        setup.set_encrypted(false);
        setup.set_shown(LONG_PATH.into());
        setup.set_concern(SetupConcern {
            kind: "other-certificate".into(),
            address: "https://192.0.2.10:5006".into(),
            owner: "server".into(),
            issuer: "Example".into(),
            valid_from: "2026-01-01".into(),
            valid_until: "2036-01-01".into(),
            fingerprint: "0F ".repeat(32).trim_end().into(),
            fingerprint_before: "A1 ".repeat(32).trim_end().into(),
        });
        setup.set_creates(true);
        setup.set_takes_files(true);
        setup.set_uses_present_file(true);
        setup.set_has_more(true);
        setup.set_path_open(true);
        setup.set_way(ModelRc::new(VecModel::from(vec![LONG_NAME.into(); 3])));
        let items = (0..40).map(|number| ServerItem {
            name: format!("{number} {LONG_NAME}").into(),
            is_folder: number < 20,
        });
        setup.set_items(ModelRc::new(VecModel::from_iter(items)));
        setup.set_step(step);
        self.redraw();
    }
}

/// Every dialog and every question in the lowest windows of both layouts.
fn the_buttons_stay(language: Option<&'static str>, text_size: i32) {
    let setup = Setup {
        language,
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    bench.enlarge(text_size);
    let mut out = Vec::new();
    let mut looked_at = 0;
    let mut look = |bench: &Bench, what: String| {
        looked_at += 1;
        assert!(!bench.elements("CardButtons").is_empty(), "{what}");
        for part in bench.hidden_parts() {
            out.push(format!("{what}, {:?}: {part}", bench.window_size()));
        }
    };
    let lowest = SMALLEST.1;
    let wide = (bench.narrowest_wide().0, lowest);
    for size in [SMALLEST, wide] {
        bench.resize(size);
        let mut question = Question::None;
        while let Some(next) = next_question(question) {
            question = next;
            bench.show_question(question);
            look(&bench, format!("{question:?}"));
        }
        bench.show_question(Question::None);
        let mut dialog = Dialog::None;
        while let Some(next) = next_dialog(dialog) {
            dialog = next;
            bench.show_dialog(dialog);
            look(&bench, format!("{dialog:?}"));
        }
        let mut step = Some(SetupStep::Places);
        while let Some(shown) = step {
            bench.show_step(shown);
            look(&bench, format!("{shown:?}"));
            step = next_step(shown);
        }
        bench.show_dialog(Dialog::None);
        let naming = bench.window.global::<IconRenaming>();
        naming.set_problem("name-missing".into());
        naming.set_open(true);
        bench.redraw();
        look(&bench, "the name of an icon".into());
        naming.set_open(false);
        let path = bench.window.global::<PathDialog>();
        path.set_correcting(true);
        path.set_path(LONG_PATH.into());
        path.set_open(true);
        bench.redraw();
        look(&bench, "a path".into());
        path.set_open(false);
        bench.redraw();
    }
    assert!(looked_at > 80, "{looked_at}");
    assert!(out.is_empty(), "{}", out.join("\n"));
}

#[test]
fn title_and_buttons_stay_in_the_lowest_window() {
    with_text_sizes(|text_size| the_buttons_stay(None, text_size));
}

#[test]
fn title_and_buttons_stay_in_the_lowest_window_in_german() {
    with_text_sizes(|text_size| the_buttons_stay(Some("de_DE"), text_size));
}

/// Whoever goes on with the Tab key sees the field that has the keyboard,
/// also where the dialog does not show all of them.
#[test]
fn the_field_with_the_keyboard_comes_into_sight() {
    with_text_sizes(|text_size| {
        let bench = Bench::new();
        bench.enlarge(text_size);
        bench.resize(SMALLEST);
        bench.press("Load central database");
        let setup = bench.window.global::<CentralSetup>();
        // The tile itself can be out of sight.
        setup.invoke_choose("webdav".into());
        setup.set_further(true);
        setup.invoke_edited();
        bench.redraw();
        let is_shown = |name: &str| {
            let area = bench.elements("CardContent").pop().unwrap();
            // What is entirely out of sight is not found.
            let Some(field) = bench.all(name).pop() else {
                return false;
            };
            let (top, height) = (area.absolute_position().y, area.size().height);
            let (y, own) = (field.absolute_position().y, field.size().height);
            y >= top - 0.5 && y + own <= top + height + 0.5
        };
        let go_to = |name: &str, key: Key| {
            for _ in 0..12 {
                bench.key(key);
                bench.type_text("x");
                bench.redraw();
                if is_shown(name) && bench.text_in(name).ends_with('x') {
                    bench.key(Key::Backspace);
                    return;
                }
            }
            panic!("{name} does not come into sight with {text_size:+}");
        };
        let last = "Another address of the same server";
        assert!(!is_shown(last), "the test needs a low window");
        go_to("User name", Key::Tab);
        go_to(last, Key::Tab);
        assert!(!is_shown("Address of the server"));
        go_to("User name", Key::Backtab);
        go_to("Address of the server", Key::Backtab);
    });
}
