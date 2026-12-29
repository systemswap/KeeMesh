//! The password generator (UI-51).

use keemesh_core::{
    generator::{self, CharacterGroup, Settings},
    secret::SecretText,
};
use slint::{ComponentHandle, SharedString};

use super::{
    Desk, Handle, central_setup::SetupDialog, connect, convert, dialogs::OpenDialog, tab::TabId,
};
use crate::{
    generated::{self, MainWindow},
    presenter::strength::Strength,
};

/// The dialog with the password that it shows. The settings are those of the
/// configuration.
pub(super) struct GeneratorDialog {
    /// The database in whose editor the password field is that the password
    /// is for. `None`: it can only be copied.
    pub(super) for_editor_of: Option<TabId>,
    password: SecretText,
    problem: &'static str,
    /// The setup of a central file that this one was opened from. It comes back.
    below: Option<Box<SetupDialog>>,
}

impl GeneratorDialog {
    pub(super) fn tab(&self) -> Option<TabId> {
        let below = self.below.as_ref();
        self.for_editor_of
            .or_else(|| below.and_then(|below| below.tab()))
    }

    pub(super) fn has_setup_below(&self) -> bool {
        self.below.is_some()
    }

    fn has_field(&self) -> bool {
        self.for_editor_of.is_some() || self.has_setup_below()
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::Generator>();
        on_set_length => |desk, length| desk.change_generator(|settings| {
            settings.length = u16::try_from(length).unwrap_or(generator::MAX_LENGTH);
        });
        on_set_group => |desk, index, is_selected| desk.change_generator(|settings| {
            let group = convert::place(index).and_then(|index| CharacterGroup::ALL.get(index));
            if let Some(group) = group {
                settings.groups.set(*group, is_selected);
            }
        });
        on_set_also_include => |desk, text| desk.change_generator(|settings| {
            settings.also_include = text.into();
        });
        on_set_exclude => |desk, text| desk.change_generator(|settings| {
            settings.exclude = text.into();
        });
        on_set_exclude_look_alikes => |desk, is_on| desk.change_generator(|settings| {
            settings.exclude_look_alikes = is_on;
        });
        on_set_every_group => |desk, is_on| desk.change_generator(|settings| {
            settings.every_group = is_on;
        });
        on_set_no_repetition => |desk, is_on| desk.change_generator(|settings| {
            settings.no_repetition = is_on;
        });
        on_again => |desk| desk.generate();
        on_copy => |desk| desk.copy_generated();
        on_use => |desk| desk.use_generated();
        on_close => |desk| desk.close_generator();
    }
}

impl Desk {
    pub(super) fn open_generator(&mut self, for_editor_of: Option<TabId>) {
        self.open_dialog = OpenDialog::Generator(GeneratorDialog {
            for_editor_of,
            password: SecretText::default(),
            problem: "",
            below: None,
        });
        self.fill_generator();
    }

    /// Opens the generator for the password in the dialog that is open.
    pub(super) fn open_generator_above(&mut self) {
        let OpenDialog::CentralSetup(below) = std::mem::take(&mut self.open_dialog) else {
            return;
        };
        self.open_dialog = OpenDialog::Generator(GeneratorDialog {
            for_editor_of: None,
            password: SecretText::default(),
            problem: "",
            below: Some(below),
        });
        self.fill_generator();
    }

    fn fill_generator(&mut self) {
        let window = self.window();
        let page = window.global::<generated::Generator>();
        page.set_also_include(self.config.generator.also_include.as_str().into());
        page.set_exclude(self.config.generator.exclude.as_str().into());
        self.generate();
    }

    /// Every change shows a new password at once.
    fn change_generator(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.config.generator);
        self.generate();
    }

    fn generate(&mut self) {
        let result = generator::generate(&self.config.generator);
        if let OpenDialog::Generator(dialog) = &mut self.open_dialog {
            match result {
                Ok(password) => {
                    dialog.password = password;
                    dialog.problem = "";
                }
                Err(error) => {
                    dialog.password = SecretText::default();
                    dialog.problem = error.code();
                }
            }
        }
    }

    fn copy_generated(&mut self) {
        let OpenDialog::Generator(dialog) = &self.open_dialog else {
            return;
        };
        if dialog.password.is_empty() {
            return;
        }
        let password = SharedString::from(dialog.password.expose());
        self.copy(&password);
    }

    fn use_generated(&mut self) {
        let OpenDialog::Generator(dialog) = &mut self.open_dialog else {
            return;
        };
        if !dialog.has_field() || dialog.password.is_empty() {
            return;
        }
        let password = std::mem::take(&mut dialog.password);
        let is_for_server = dialog.has_setup_below();
        self.close_generator();
        if is_for_server {
            self.use_generated_for_server(&password);
        } else {
            self.set_generated_password(&password);
        }
    }

    /// The last settings are remembered, a password never.
    pub(super) fn close_generator(&mut self) {
        let below = match std::mem::take(&mut self.open_dialog) {
            OpenDialog::Generator(dialog) => dialog.below,
            _ => None,
        };
        if let Some(below) = below {
            self.open_dialog = OpenDialog::CentralSetup(below);
            self.fill_setup();
        }
        self.save_config();
    }

    pub(super) fn show_generator(&self, window: &MainWindow) {
        let OpenDialog::Generator(dialog) = &self.open_dialog else {
            return;
        };
        let page = window.global::<generated::Generator>();
        let settings = &self.config.generator;
        page.set_for_field(dialog.has_field());
        page.set_password(dialog.password.expose().into());
        // The strength of a generated password follows from the number of
        // passwords that the settings allow, not from how it looks.
        let strength = if dialog.password.is_empty() {
            Strength::NONE
        } else {
            generator::strength(settings).map_or(Strength::NONE, Strength::of_bits)
        };
        page.set_strength(convert::strength(strength));
        page.set_length(settings.length.into());
        page.set_maximum_length(generator::MAX_LENGTH.into());
        let groups = CharacterGroup::ALL
            .iter()
            .map(|group| settings.groups.contains(*group));
        self.lists.character_groups.set(groups.collect());
        page.set_exclude_look_alikes(settings.exclude_look_alikes);
        page.set_every_group(settings.every_group);
        page.set_no_repetition(settings.no_repetition);
        page.set_problem(dialog.problem.into());
    }

    pub(super) fn clear_generator(&self, window: &MainWindow) {
        let page = window.global::<generated::Generator>();
        page.set_password("".into());
        page.set_strength(convert::strength(Strength::NONE));
    }
}
