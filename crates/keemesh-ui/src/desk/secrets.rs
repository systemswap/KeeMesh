//! The fields for the master password (SEC-45).

use keemesh_core::secret::SecretText;
use slint::{ComponentHandle, ModelRc};

use super::{Desk, Handle, connect, convert};
use crate::{
    generated::{MainWindow, SecretFields, SecretInput, SecretView},
    presenter::{problem, strength::Strength},
    secret_input::{self, SecretField},
};

/// The three fields. Only the page that is shown uses its ones, and all of
/// them are emptied when the page changes.
pub(super) struct Secrets {
    unlock: SecretField,
    new_password: SecretField,
    repetition: SecretField,
    server: SecretField,
}

impl Secrets {
    pub(super) fn new() -> Self {
        Self {
            unlock: SecretField::new(),
            new_password: SecretField::new(),
            repetition: SecretField::new(),
            server: SecretField::new(),
        }
    }

    fn field(&self, input: SecretInput) -> &SecretField {
        match input {
            SecretInput::Unlock => &self.unlock,
            SecretInput::NewPassword => &self.new_password,
            SecretInput::Repetition => &self.repetition,
            SecretInput::Server => &self.server,
        }
    }

    pub(super) fn clear(&self) {
        let own = [&self.unlock, &self.new_password, &self.repetition];
        for field in own.into_iter().chain([&self.server]) {
            field.clear();
        }
    }

    pub(super) fn take(&self, input: SecretInput) -> SecretText {
        self.field(input).take()
    }

    /// The content for a job. The field keeps it, in case the user has to correct
    /// something.
    pub(super) fn copy(&self, input: SecretInput) -> SecretText {
        self.field(input).with_text(|text| text.to_owned().into())
    }

    pub(super) fn empty(&self, input: SecretInput) {
        self.field(input).clear();
    }

    pub(super) fn replace(&self, input: SecretInput, text: &str) {
        self.field(input).change(|field| {
            field.clear();
            field.append(text)
        });
    }

    pub(super) fn is_empty(&self, input: SecretInput) -> bool {
        self.field(input).with_text(str::is_empty)
    }

    /// Whether the new password was typed the same way twice.
    pub(super) fn is_repeated(&self) -> bool {
        self.new_password.with_text(|password| {
            self.repetition
                .with_text(|repetition| password == repetition)
        })
    }

    /// How strong the new password is.
    pub(super) fn strength(&self) -> Strength {
        self.new_password.with_text(Strength::of_typed)
    }

    pub(super) fn show(&self, window: &MainWindow) {
        let fields = window.global::<SecretFields>();
        let view = |field: &SecretField| SecretView {
            length: convert::int(field.with_text(|text| text.chars().count())),
            revealed: field.is_revealed(),
            characters: ModelRc::from(field.characters()),
        };
        fields.set_unlock(view(&self.unlock));
        fields.set_new_password(view(&self.new_password));
        fields.set_repetition(view(&self.repetition));
        fields.set_server(view(&self.server));
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<SecretFields>();
        on_typed => |desk, input, text| desk.typed(input, &text);
        on_erase_last => |desk, input| {
            desk.secrets.field(input).change(secret_input::SecretInput::erase_last);
        };
        on_erase_all => |desk, input| desk.secrets.field(input).clear();
        on_reveal => |desk, input, is_revealed| desk.secrets.field(input).reveal(is_revealed);
        on_paste => |desk, input| desk.paste_secret(input);
    }
}

impl Desk {
    fn typed(&mut self, input: SecretInput, text: &str) -> bool {
        self.secrets.field(input).change(|field| field.append(text))
    }

    /// Inserts the clipboard, for example from another password manager.
    fn paste_secret(&mut self, input: SecretInput) {
        let tab = self.current_tab();
        match self.clipboard.clipboard().read() {
            Ok(Some(text)) => {
                // Many programs copy the end of the line as well.
                let text = text.expose().trim_end_matches(['\r', '\n']);
                self.secrets.field(input).change(|field| field.append(text));
            }
            Ok(None) => {}
            Err(_) => self.report_problem(tab, problem::CLIPBOARD),
        }
    }
}
