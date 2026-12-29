//! The setup of a central file: its place, how the server is reached, and what the
//! user has to confirm (9.4). The steps are those of [`ServerSetup`]; here is what
//! happens between them. `server_folders` has the page on which the file is chosen,
//! and `central_setup_view` shows everything.

use std::sync::Arc;

use keemesh_service::{
    Central, JobControl,
    sync::{EntryField, Expected, ServerKind, ServerSetup, SetupError},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    dialogs::OpenDialog,
    files::Purpose,
    setup_dialog::{Goal, Login, Running, SetupDialog, Typed},
};
use crate::{
    generated::{CentralSetup, MainWindow, SecretInput, SetupStep},
    presenter::problem,
};

/// The code of the place that is no server.
const FILE: &str = "file";

/// The places in the order of the tiles.
pub(super) fn places() -> impl Iterator<Item = &'static str> {
    core::iter::once(FILE).chain(ServerKind::ALL.iter().map(|kind| kind.code()))
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<CentralSetup>();
        on_choose => |desk, place| desk.choose_place(&place);
        on_edited => |desk| desk.edited_setup();
        on_generate => |desk| desk.generate_for_server();
        on_connect => |desk| desk.connect_to_server();
        on_agree => |desk| desk.agree_to_concern();
        on_save_login => |desk| desk.save_server_login();
        on_back => |desk| desk.setup_back();
        on_cancel => |desk| desk.close_dialog();
    }
}

impl Desk {
    pub(super) fn setup_dialog(&mut self) -> Option<&mut SetupDialog> {
        match &mut self.open_dialog {
            OpenDialog::CentralSetup(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// The user is to say where the central file is, before anything else.
    pub(super) fn open_central_setup(&mut self, goal: Goal) {
        self.secrets.empty(SecretInput::Server);
        let dialog = SetupDialog::new(goal, SetupStep::Places);
        self.open_dialog = OpenDialog::CentralSetup(Box::new(dialog));
        self.fill_setup();
    }

    /// Puts what was typed into the fields.
    pub(super) fn fill_setup(&mut self) {
        let window = self.window();
        let page = window.global::<CentralSetup>();
        let nothing = Typed::default();
        let (typed, folders) = match &self.open_dialog {
            OpenDialog::CentralSetup(dialog) => (&dialog.typed, dialog.folders.as_ref()),
            _ => (&nothing, None),
        };
        let name = folders.map_or("", |folders| &folders.name);
        page.set_address(typed.address.as_str().into());
        page.set_other_address(typed.other_address.as_str().into());
        page.set_path(typed.path.as_str().into());
        page.set_name(name.into());
        page.set_user(typed.user.as_str().into());
        page.set_encrypted(typed.is_encrypted);
        page.set_remembers(typed.remembers);
        page.set_further(typed.has_further);
    }

    /// Reads the fields. An address that says itself how it is reached decides
    /// about the encryption.
    pub(super) fn read_setup(&mut self) {
        let window = self.window();
        let page = window.global::<CentralSetup>();
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let mut typed = Typed {
            address: page.get_address().into(),
            other_address: page.get_other_address().into(),
            path: dialog.typed.path.clone(),
            user: page.get_user().into(),
            is_encrypted: page.get_encrypted(),
            remembers: page.get_remembers(),
            has_further: page.get_further(),
        };
        let scheme = typed.address.trim().split_once("://").map(|(it, _)| it);
        if let Some(scheme) = scheme.filter(|_| dialog.is_web()) {
            let is_encrypted = !scheme.eq_ignore_ascii_case("http");
            if typed.is_encrypted != is_encrypted && typed.address == dialog.typed.address {
                // The switch was used, so it is the address that has to follow.
                let rest = typed.address.trim().split_once("://");
                typed.address = rest.map(|(_, rest)| rest.to_owned()).unwrap_or_default();
                page.set_address(typed.address.as_str().into());
            } else {
                typed.is_encrypted = is_encrypted;
                page.set_encrypted(is_encrypted);
            }
        }
        let is_same_server = typed.address == dialog.typed.address
            && typed.other_address == dialog.typed.other_address
            && typed.has_further == dialog.typed.has_further
            && typed.is_encrypted == dialog.typed.is_encrypted;
        if !is_same_server {
            dialog.agreed.clear();
            // Another server has other folders.
            typed.path.clear();
            page.set_path("".into());
        }
        dialog.typed = typed;
    }

    fn edited_setup(&mut self) {
        self.read_setup();
        if let Some(dialog) = self.setup_dialog() {
            dialog.is_present = false;
            dialog.forget_problem();
        }
    }

    fn choose_place(&mut self, place: &str) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let kind = ServerKind::ALL.iter().find(|kind| kind.code() == place);
        if let Some(kind) = kind {
            if dialog.kind != Some(*kind) {
                dialog.agreed.clear();
                dialog.typed.path.clear();
            }
            dialog.kind = Some(*kind);
            dialog.forget_problem();
            dialog.step = SetupStep::Fields;
            return self.fill_setup();
        }
        let purpose = match dialog.goal {
            Goal::Load => Purpose::CentralToLoad,
            Goal::For(_, Expected::Nothing) => Purpose::NewCentralFile,
            Goal::For(..) | Goal::Change(..) => Purpose::CentralFile,
        };
        self.open_dialog = OpenDialog::None;
        self.choose_file(purpose);
    }

    /// The generator is a dialog as well. This one comes back after it.
    fn generate_for_server(&mut self) {
        self.read_setup();
        if self.setup_dialog().is_some_and(|dialog| !dialog.is_busy()) {
            self.open_generator_above();
        }
    }

    fn connect_to_server(&mut self) {
        self.read_setup();
        let has_password = !self.secrets.is_empty(SecretInput::Server);
        let Some(dialog) = self.setup_dialog().filter(|dialog| !dialog.is_busy()) else {
            return;
        };
        let Some(kind) = dialog.kind else { return };
        dialog.forget_problem();
        let entry = dialog.entry();
        // An address that somebody has copied can be that of the file itself.
        let setup = if entry.has_file_in_address() {
            entry.read(kind, dialog.expected())
        } else {
            entry.read_server(kind)
        };
        let setup = match setup {
            Ok(setup) => setup,
            Err(problem) => {
                if problem.field == EntryField::OtherAddress {
                    dialog.typed.has_further = true;
                }
                return dialog.fail_at(problem);
            }
        };
        if !has_password {
            return dialog.fail("setup-password-missing");
        }
        dialog.setup = Some(setup);
        dialog.folders = None;
        dialog.concerns.clear();
        self.ask_server(
            |setup, control| setup.look(control),
            |desk, concerns| {
                if let Some(dialog) = desk.setup_dialog() {
                    dialog.concerns = concerns.into();
                }
                desk.go_on_with_setup();
            },
        );
    }

    /// Lets a step of the setup run in a thread of its own. Until it has ended, the
    /// setup stays as it was before.
    fn ask_server<T: Send + 'static>(
        &mut self,
        ask: impl FnOnce(&mut ServerSetup, &JobControl) -> Result<T, SetupError> + Send + 'static,
        then: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let setup = self.setup_dialog().and_then(|dialog| dialog.setup.clone());
        let Some(mut setup) = setup else { return };
        let Some((token, control)) = self.begin_question() else {
            return;
        };
        self.jobs.run(
            move || {
                let result = ask(&mut setup, &control);
                (setup, result)
            },
            move |desk, done| {
                // The user may have stopped it or closed the dialog.
                let Some(dialog) = desk.setup_dialog_for(&token) else {
                    return;
                };
                let Some((setup, result)) = done else {
                    dialog.leave_folders();
                    return dialog.fail(problem::JOB_LOST);
                };
                dialog.setup = Some(setup);
                match result {
                    Ok(value) => then(desk, value),
                    Err(error) => dialog.fail_with(&error),
                }
            },
        );
    }

    /// The dialog that waits for this question.
    pub(super) fn setup_dialog_for(&mut self, token: &Arc<()>) -> Option<&mut SetupDialog> {
        let dialog = self.setup_dialog()?;
        let running = dialog.running.as_ref();
        let is_same = running.is_some_and(|own| Arc::ptr_eq(&own.token, token));
        is_same.then(|| {
            dialog.running = None;
            dialog
        })
    }

    /// A question to the server begins.
    pub(super) fn begin_question(&mut self) -> Option<(Arc<()>, Arc<JobControl>)> {
        let dialog = self.setup_dialog()?;
        let (token, control) = (Arc::new(()), Arc::new(JobControl::default()));
        dialog.running = Some(Running {
            token: Arc::clone(&token),
            control: Arc::clone(&control),
        });
        Some((token, control))
    }

    /// Asks the user the next question, or goes on with the next step.
    pub(super) fn go_on_with_setup(&mut self) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Some(setup) = dialog.setup.as_mut() else {
            return;
        };
        while let Some(concern) = dialog.concerns.front() {
            if !dialog.agreed.contains(concern) {
                dialog.step = SetupStep::Concern;
                return;
            }
            setup.agree(concern);
            dialog.concerns.pop_front();
        }
        let is_done = setup.finish().is_some();
        dialog.step = dialog.page_of_choice();
        if is_done {
            return self.finish_setup();
        }
        let is_chosen = dialog.folders.is_some() || dialog.entry().has_file_in_address();
        if !is_chosen {
            return self.ask_for_first_folder();
        }
        let password = self.secrets.copy(SecretInput::Server);
        self.ask_server(
            move |setup, control| setup.sign_in(&password, control),
            |desk, concern| {
                if let Some(dialog) = desk.setup_dialog() {
                    dialog.concerns.extend(concern);
                }
                desk.go_on_with_setup();
            },
        );
    }

    fn agree_to_concern(&mut self) {
        let Some(dialog) = self.setup_dialog().filter(|dialog| !dialog.is_busy()) else {
            return;
        };
        if let Goal::Change(id, target) = dialog.goal {
            return self.accept_certificate(id, target);
        }
        if let Some(concern) = dialog.concerns.front().cloned() {
            dialog.agreed.push(concern);
        }
        self.go_on_with_setup();
    }

    /// The server is known and has what is needed. Only now something is stored.
    fn finish_setup(&mut self) {
        let password = self.secrets.take(SecretInput::Server);
        let OpenDialog::CentralSetup(mut dialog) = std::mem::take(&mut self.open_dialog) else {
            return;
        };
        let login = Login {
            password,
            is_kept: dialog.typed.remembers,
        };
        let Some(setup) = dialog.setup.take() else {
            return;
        };
        match dialog.goal {
            Goal::For(id, _) => {
                if let Some(checked) = setup.finish() {
                    self.use_central(id, checked, Some(login));
                }
            }
            Goal::Load => self.load_from(Central::Server(Arc::new(setup)), Some(login)),
            Goal::Change(..) => {}
        }
    }

    /// Whether a step back leads to an earlier step of the setup.
    pub(super) fn is_inside_setup(&self) -> bool {
        matches!(&self.open_dialog, OpenDialog::CentralSetup(dialog)
            if dialog.step != SetupStep::Places && !matches!(dialog.goal, Goal::Change(..)))
    }

    pub(super) fn setup_back(&mut self) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        if matches!(dialog.goal, Goal::Change(..)) {
            return self.close_dialog();
        }
        let was_busy = dialog.running.take().is_some();
        dialog.forget_problem();
        dialog.concerns.clear();
        let page = dialog.page_of_choice();
        match (dialog.step, &mut dialog.folders) {
            // What was shown before is still there, and the file can be another one.
            (SetupStep::Folders, Some(folders)) if was_busy => folders.stop(),
            (SetupStep::Concern, _) if page == SetupStep::Folders => dialog.step = page,
            (SetupStep::Fields, _) if !was_busy => dialog.step = SetupStep::Places,
            _ => dialog.leave_folders(),
        }
    }
}
