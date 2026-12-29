//! The setup of a central file: its place, how the server is reached, and what the
//! user has to confirm (9.4). The steps are those of [`ServerSetup`]; here is what
//! happens between them. `central_setup_view` shows it.

use std::{collections::VecDeque, sync::Arc};

use keemesh_core::secret::SecretText;
use keemesh_service::{
    Central, JobControl,
    sync::{
        Concern, EntryField, EntryProblem, Expected, SeenCertificate, ServerEntry, ServerKind,
        ServerSetup, SetupError, TargetId,
    },
};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, dialogs::OpenDialog, files::Purpose, tab::TabId};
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

/// What the dialog is open for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goal {
    /// The database in this tab gets a central file.
    For(TabId, Expected),
    /// A central file gets a local one on this device (DB-05).
    Load,
    /// The login or the certificate of the central file of this database.
    Change(TabId, TargetId),
}

/// The login for a server, on its way to the target that will use it.
pub(super) struct Login {
    pub(super) password: SecretText,
    /// Whether the store of the system is to keep it.
    pub(super) is_kept: bool,
}

/// What was typed. The password is in its own field.
#[derive(Default)]
pub(super) struct Typed {
    pub(super) address: String,
    pub(super) other_address: String,
    pub(super) path: String,
    pub(super) user: String,
    pub(super) is_encrypted: bool,
    pub(super) remembers: bool,
    pub(super) has_further: bool,
}

/// The question that runs. Its answer counts only for the same dialog.
struct Running {
    token: Arc<()>,
    control: Arc<JobControl>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

pub(super) struct SetupDialog {
    pub(super) goal: Goal,
    pub(super) step: SetupStep,
    pub(super) kind: Option<ServerKind>,
    pub(super) typed: Typed,
    /// The setup, while no question runs.
    pub(super) setup: Option<ServerSetup>,
    /// What the user still has to agree to.
    pub(super) concerns: VecDeque<Concern>,
    /// What the user has agreed to for these addresses. It is not asked again
    /// after a correction somewhere else.
    agreed: Vec<Concern>,
    /// The certificate of the central file that is in use.
    pub(super) seen: Option<SeenCertificate>,
    pub(super) problem: EntryProblem,
    pub(super) has_field: bool,
    running: Option<Running>,
}

impl SetupDialog {
    pub(super) fn new(goal: Goal, step: SetupStep) -> Self {
        Self {
            goal,
            step,
            kind: None,
            typed: Typed {
                is_encrypted: true,
                remembers: true,
                ..Typed::default()
            },
            setup: None,
            concerns: VecDeque::new(),
            agreed: Vec::new(),
            seen: None,
            problem: no_problem(),
            has_field: false,
            running: None,
        }
    }

    pub(super) fn tab(&self) -> Option<TabId> {
        match self.goal {
            Goal::For(id, _) | Goal::Change(id, _) => Some(id),
            Goal::Load => None,
        }
    }

    pub(super) fn expected(&self) -> Expected {
        match self.goal {
            Goal::For(_, expected) => expected,
            Goal::Load | Goal::Change(..) => Expected::Database,
        }
    }

    /// The problem is not about a field, or about none that is known.
    pub(super) fn fail(&mut self, code: &'static str) {
        self.problem = EntryProblem {
            code,
            ..no_problem()
        };
        self.has_field = false;
    }

    fn fail_at(&mut self, problem: EntryProblem) {
        self.problem = problem;
        self.has_field = true;
    }

    pub(super) fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Whether the store of the system is to keep the password.
    pub(super) fn remembers(&self) -> bool {
        self.typed.remembers
    }

    fn is_web(&self) -> bool {
        self.kind.is_some_and(|kind| kind != ServerKind::Smb)
    }

    /// What was typed, with the encryption that was chosen.
    fn entry(&self) -> ServerEntry {
        let with_scheme = |address: &str| {
            let address = address.trim();
            let has_none = self.is_web() && !address.is_empty() && !address.contains("://");
            if has_none && !self.typed.is_encrypted {
                format!("http://{address}")
            } else {
                address.to_owned()
            }
        };
        let other = if self.typed.has_further {
            with_scheme(&self.typed.other_address)
        } else {
            String::new()
        };
        ServerEntry {
            address: with_scheme(&self.typed.address),
            other_address: other,
            path: self.typed.path.clone(),
            user: self.typed.user.clone(),
        }
    }
}

fn no_problem() -> EntryProblem {
    EntryProblem {
        field: EntryField::Address,
        code: "",
        detail: String::new(),
    }
}

/// The field to which an error of the server leads, if it is one of them.
fn field_of(error: &SetupError) -> Option<EntryField> {
    match error.code() {
        "target-not-reachable" => Some(EntryField::Address),
        "setup-exists" | "setup-missing" | "target-no-folder" => Some(EntryField::Path),
        "setup-no-user-folder" => Some(EntryField::User),
        _ => None,
    }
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
        let typed = match &self.open_dialog {
            OpenDialog::CentralSetup(dialog) => &dialog.typed,
            _ => &nothing,
        };
        page.set_address(typed.address.as_str().into());
        page.set_other_address(typed.other_address.as_str().into());
        page.set_path(typed.path.as_str().into());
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
            path: page.get_path().into(),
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
        }
        dialog.typed = typed;
    }

    fn edited_setup(&mut self) {
        self.read_setup();
        if let Some(dialog) = self.setup_dialog() {
            dialog.problem = no_problem();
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
            }
            dialog.kind = Some(*kind);
            dialog.problem = no_problem();
            dialog.step = SetupStep::Fields;
            return;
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
        dialog.problem = no_problem();
        let setup = match dialog.entry().read(kind, dialog.expected()) {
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

    /// Lets a step of the setup run in a thread of its own.
    fn ask_server<T: Send + 'static>(
        &mut self,
        ask: impl FnOnce(&mut ServerSetup, &JobControl) -> Result<T, SetupError> + Send + 'static,
        then: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Some(mut setup) = dialog.setup.take() else {
            return;
        };
        let (token, control) = (Arc::new(()), Arc::new(JobControl::default()));
        dialog.running = Some(Running {
            token: Arc::clone(&token),
            control: Arc::clone(&control),
        });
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
                let result = match done {
                    Some((setup, result)) => {
                        dialog.setup = Some(setup);
                        result
                    }
                    None => {
                        dialog.step = SetupStep::Fields;
                        return dialog.fail(problem::JOB_LOST);
                    }
                };
                match result {
                    Ok(value) => then(desk, value),
                    Err(error) => {
                        dialog.step = SetupStep::Fields;
                        dialog.setup = None;
                        match field_of(&error) {
                            Some(field) => dialog.fail_at(EntryProblem {
                                field,
                                code: error.code(),
                                detail: String::new(),
                            }),
                            None => dialog.fail(error.code()),
                        }
                    }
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

    /// A question about something else than a setup begins.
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
    fn go_on_with_setup(&mut self) {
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
        dialog.step = SetupStep::Fields;
        if setup.finish().is_some() {
            return self.finish_setup();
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
        dialog.setup = None;
        dialog.concerns.clear();
        dialog.problem = no_problem();
        dialog.step = match dialog.step {
            SetupStep::Fields if !was_busy => SetupStep::Places,
            _ => SetupStep::Fields,
        };
    }
}
