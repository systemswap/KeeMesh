//! What the setup of a central file knows while its dialog is open
//! ([`super::central_setup`]).

use std::{collections::VecDeque, sync::Arc};

use keemesh_core::secret::SecretText;
use keemesh_service::{
    JobControl,
    sync::{
        Concern, EntryField, EntryProblem, Expected, SeenCertificate, ServerEntry, ServerKind,
        ServerSetup, SetupError, TargetId, ends_the_way,
    },
};

use super::{folder_choice::Folders, tab::TabId};
use crate::generated::SetupStep;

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

impl Goal {
    /// What the user has come for: a file that is there, or a new one.
    pub(super) fn expected(self) -> Expected {
        match self {
            Self::For(_, expected) => expected,
            Self::Load | Self::Change(..) => Expected::Database,
        }
    }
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
pub(super) struct Running {
    pub(super) token: Arc<()>,
    pub(super) control: Arc<JobControl>,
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
    pub(super) setup: Option<ServerSetup>,
    /// The folders of the server. `None` before they were asked for, and if the
    /// address leads to a file already.
    pub(super) folders: Option<Folders>,
    /// The server has said that the file that was to be created is there. It is
    /// never replaced, but the user can take it as it is.
    pub(super) is_present: bool,
    /// What the user still has to agree to.
    pub(super) concerns: VecDeque<Concern>,
    /// What the user has agreed to for these addresses. It is not asked again
    /// after a correction somewhere else.
    pub(super) agreed: Vec<Concern>,
    /// The certificate of the central file that is in use.
    pub(super) seen: Option<SeenCertificate>,
    pub(super) problem: EntryProblem,
    pub(super) has_field: bool,
    pub(super) running: Option<Running>,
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
            folders: None,
            is_present: false,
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

    /// What is to be at the place of the file.
    pub(super) fn expected(&self) -> Expected {
        if self.is_present {
            Expected::Database
        } else {
            self.goal.expected()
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

    pub(super) fn fail_at(&mut self, problem: EntryProblem) {
        self.problem = problem;
        self.has_field = true;
    }

    pub(super) fn forget_problem(&mut self) {
        self.problem = no_problem();
        self.has_field = false;
    }

    /// The server has said no. What is wrong with a file or a folder is corrected
    /// where it was chosen, everything else on the page before.
    pub(super) fn fail_with(&mut self, error: &SetupError) {
        if ends_the_way(error) {
            self.leave_folders();
        } else {
            self.step = self.page_of_choice();
        }
        self.is_present = matches!(error, SetupError::Exists);
        match field_of(error) {
            Some(field) => self.fail_at(EntryProblem {
                field,
                code: error.code(),
                detail: String::new(),
            }),
            None => self.fail(error.code()),
        }
    }

    /// The page on which the file is chosen.
    pub(super) fn page_of_choice(&self) -> SetupStep {
        if self.folders.as_ref().is_some_and(Folders::is_shown) {
            SetupStep::Folders
        } else {
            SetupStep::Fields
        }
    }

    /// Back to the page with the address and the login. The connection ends.
    pub(super) fn leave_folders(&mut self) {
        self.folders = None;
        self.setup = None;
        self.is_present = false;
        self.concerns.clear();
        self.step = SetupStep::Fields;
    }

    pub(super) fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Whether the store of the system is to keep the password.
    pub(super) fn remembers(&self) -> bool {
        self.typed.remembers
    }

    pub(super) fn is_web(&self) -> bool {
        self.kind.is_some_and(|kind| kind != ServerKind::Smb)
    }

    /// What was typed, with the encryption that was chosen.
    pub(super) fn entry(&self) -> ServerEntry {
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
