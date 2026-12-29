//! The page of the setup on which the user goes through the folders of the server
//! and chooses the central file (9.4, step 5). `central_setup_view` shows it.
//!
//! There is one connection for all folders. A click that comes while a folder is
//! on its way waits for its answer, which is dropped then: to stop it would mean to
//! sign in again.

use keemesh_service::{
    JobControl, file_name,
    sync::{EntryProblem, Expected, ServerBrowser, ends_the_way},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    convert::{index, place},
    folder_choice::{Answer, Choice, Folders, row_after},
    setup_dialog::SetupDialog,
};
use crate::{
    generated::{CentralSetup, MainWindow, SecretInput, SetupStep, TreeMove},
    presenter::problem,
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<CentralSetup>();
        on_open_item => |desk, row| desk.open_server_item(row);
        on_navigate => |desk, step, page| desk.step_in_server_folder(step, page);
        on_accept_item => |desk| desk.accept_server_item();
        on_go_up => |desk| desk.go_up_on_server();
        on_go_to => |desk, level| desk.go_to_server_folder(level);
        on_name_edited => |desk| desk.edited_server_name();
        on_open_path => |desk, is_open| desk.open_server_path(is_open);
        on_path_edited => |desk| desk.edited_server_path();
        on_use_file => |desk| desk.use_server_file();
    }
}

impl Desk {
    /// The server is known, and the user has agreed to what there was. Now the login
    /// is sent, with the question for the first folder.
    pub(super) fn ask_for_first_folder(&mut self) {
        let suggested = self.suggested_server_name();
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Some(kind) = dialog.kind else { return };
        let folder = dialog.entry().folder(kind);
        dialog.folders = Some(Folders::default());
        self.ask_for_folder(
            move |browser, control| match browser.begin(folder, control) {
                Ok((path, folder)) => (path, Ok(folder)),
                Err(error) => (Vec::new(), Err(error)),
            },
            move |dialog, answer| {
                dialog.show_first_folder(answer, suggested);
                dialog.step = SetupStep::Folders;
            },
        );
    }

    /// The name for a new central file.
    fn suggested_server_name(&mut self) -> String {
        let id = self.setup_dialog().and_then(|dialog| dialog.tab());
        let tab = id.and_then(|id| self.tab(id));
        let name = tab.map(|tab| file_name::suggestion(tab.session.path(), ""));
        name.unwrap_or_default()
    }

    /// Asks the server in a thread of its own.
    fn ask_for_folder(
        &mut self,
        ask: impl FnOnce(&mut ServerBrowser, &JobControl) -> Answer + Send + 'static,
        then: impl FnOnce(&mut SetupDialog, Answer) + Send + 'static,
    ) {
        let password = self.secrets.copy(SecretInput::Server);
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let (Some(setup), Some(folders)) = (&dialog.setup, &mut dialog.folders) else {
            return;
        };
        // After the user has stopped it, there is no connection any more.
        let browser = folders.browser.take();
        let browser = browser.map_or_else(|| setup.browse(&password), Ok);
        let mut browser = match browser {
            Ok(browser) => browser,
            Err(error) => return dialog.fail_with(&error),
        };
        let Some((token, control)) = self.begin_question() else {
            return;
        };
        self.jobs.run(
            move || {
                let answer = ask(&mut browser, &control);
                (browser, answer)
            },
            move |desk, done| {
                // The user may have stopped it or closed the dialog.
                let Some(dialog) = desk.setup_dialog_for(&token) else {
                    return;
                };
                let Some((browser, answer)) = done else {
                    dialog.leave_folders();
                    return dialog.fail(problem::JOB_LOST);
                };
                // Then the login must not be sent once more, whatever was clicked.
                if let Err(error) = &answer.1
                    && ends_the_way(error)
                {
                    return dialog.fail_with(error);
                }
                let Some(folders) = &mut dialog.folders else {
                    return;
                };
                folders.browser = Some(browser);
                folders.asked = None;
                if let Some(wanted) = folders.wanted.take() {
                    return desk.open_server_folder(wanted);
                }
                then(dialog, answer);
                desk.fill_setup();
            },
        );
    }

    fn open_server_folder(&mut self, path: Vec<String>) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let is_busy = dialog.is_busy();
        let Some(folders) = &mut dialog.folders else {
            return;
        };
        if is_busy {
            // Something else than a folder is asked if there is none on its way.
            if let Some(asked) = &folders.asked {
                folders.wanted = Some(path).filter(|path| path != asked);
            }
            return;
        }
        folders.asked = Some(path.clone());
        dialog.forget_problem();
        self.ask_for_folder(
            move |browser, control| {
                let result = browser.list(&path, control);
                (path, result)
            },
            SetupDialog::show_folder,
        );
    }

    /// A click on a row: a folder opens, a file is chosen.
    fn open_server_item(&mut self, row: i32) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let (Some(folders), Some(row)) = (&dialog.folders, place(row)) else {
            return;
        };
        let Some(item) = folders.shown.items.get(row) else {
            return;
        };
        if item.is_folder {
            let mut path = folders.path.clone();
            path.push(item.name.clone());
            self.open_server_folder(path);
        } else if !dialog.is_busy() {
            dialog.go_to_row(row);
            self.fill_setup();
        }
    }

    fn step_in_server_folder(&mut self, step: TreeMove, page: i32) -> i32 {
        let Some(dialog) = self.setup_dialog().filter(|dialog| !dialog.is_busy()) else {
            return -1;
        };
        let Some(folders) = &dialog.folders else {
            return -1;
        };
        let (count, page) = (folders.shown.items.len(), place(page).unwrap_or(1));
        let row = row_after(folders.current, count, step, page);
        if let Some(row) = row {
            dialog.look_at_row(row);
            self.fill_setup();
        }
        index(row)
    }

    /// Enter on a row: the same as a click, and on the file that is chosen already it
    /// goes on.
    fn accept_server_item(&mut self) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Some(folders) = &dialog.folders else {
            return;
        };
        let Some(row) = folders.current else { return };
        if dialog.has_chosen(row) {
            self.use_server_file();
        } else {
            self.open_server_item(index(Some(row)));
        }
    }

    fn go_up_on_server(&mut self) {
        let Some(folders) = self
            .setup_dialog()
            .and_then(|dialog| dialog.folders.as_ref())
        else {
            return;
        };
        // From the folder that is already on its way, if there is one.
        let path = folders.wanted.as_ref().or(folders.asked.as_ref());
        let mut path = path.unwrap_or(&folders.path).clone();
        if path.pop().is_some() {
            self.open_server_folder(path);
        }
    }

    /// Opens a folder of the way. `level` is the number of folders before it.
    fn go_to_server_folder(&mut self, level: i32) {
        let Some(folders) = self
            .setup_dialog()
            .and_then(|dialog| dialog.folders.as_ref())
        else {
            return;
        };
        let pieces = place(level).and_then(|level| folders.path.get(..level));
        if let Some(path) = pieces.map(<[String]>::to_vec) {
            self.open_server_folder(path);
        }
    }

    fn edited_server_name(&mut self) {
        let name = self.window().global::<CentralSetup>().get_name();
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let (Some(folders), Some(kind)) = (&mut dialog.folders, dialog.kind) else {
            return;
        };
        folders.name = name.into();
        folders.current = folders.present_row(kind);
        dialog.follow_choice();
        self.fill_setup();
    }

    /// The path in the field counts from the first key on, until something else is
    /// chosen or the field is closed.
    fn edited_server_path(&mut self) {
        let path = self.window().global::<CentralSetup>().get_path();
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        dialog.typed.path = path.into();
        dialog.is_present = false;
        dialog.forget_problem();
        if let Some(folders) = &mut dialog.folders {
            folders.is_typed = true;
            folders.current = None;
        }
    }

    fn open_server_path(&mut self, is_open: bool) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Some(folders) = &mut dialog.folders else {
            return;
        };
        folders.is_open = is_open;
        if !is_open && folders.is_typed {
            dialog.follow_choice();
            self.fill_setup();
        }
    }

    /// The file is chosen. From here on everything is as if its path had been typed
    /// at the beginning.
    fn use_server_file(&mut self) {
        let password = self.secrets.copy(SecretInput::Server);
        let Some(dialog) = self.setup_dialog().filter(|dialog| !dialog.is_busy()) else {
            return;
        };
        dialog.forget_problem();
        let Some(choice) = dialog.choice() else {
            return;
        };
        let expected = dialog.expected();
        if let Some(setup) = dialog.setup.as_mut().filter(|_| dialog.is_present) {
            // It is the file about which the server has just said so.
            setup.choose_present();
            return self.go_on_with_setup();
        }
        let (Some(setup), Some(folders)) = (&mut dialog.setup, &mut dialog.folders) else {
            return;
        };
        let (name, expected) = match choice {
            Choice::Typed => {
                let read = setup.choose_typed(&dialog.typed.path, expected);
                return self.go_on_after_choice(read);
            }
            Choice::Present(name) => (name, Expected::Database),
            Choice::New(name) => (name, expected),
        };
        let browser = folders.browser.take();
        let browser = browser.map_or_else(|| setup.browse(&password), Ok);
        let read = match browser {
            Ok(browser) => {
                let read = setup.choose(&browser, &folders.path, &name, expected);
                folders.browser = Some(browser);
                read
            }
            Err(error) => return dialog.fail_with(&error),
        };
        self.go_on_after_choice(read);
    }

    fn go_on_after_choice(&mut self, read: Result<(), EntryProblem>) {
        match read {
            Ok(()) => self.go_on_with_setup(),
            Err(problem) => {
                if let Some(dialog) = self.setup_dialog() {
                    dialog.fail_at(problem);
                }
            }
        }
    }
}
