//! Another picture for an icon of the database (ICON-21, ICON-21b).

use keemesh_core::{
    edit::{self, IconUses},
    model::Uuid,
    secret::SecretBytes,
};
use slint::ComponentHandle;

use super::{
    Desk,
    convert::int,
    forms::FormId,
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{IconReplacement as Page, MainWindow, Question},
    presenter::icon_choice::NewIcon,
};

/// A picture that takes the place of another one if the user says yes.
pub(super) struct IconReplacement {
    tab: TabId,
    icon: Uuid,
    new: NewIcon,
    uses: IconUses,
}

impl Desk {
    /// Gives an icon another picture. If something uses the icon, the user is
    /// asked before.
    pub(super) fn replace_picture(
        &mut self,
        id: TabId,
        form: Option<FormId>,
        icon: Uuid,
        new: NewIcon,
    ) -> Result<(), &'static str> {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let Some(database) = database else {
            return Ok(());
        };
        let is_there = database.meta.custom_icon(icon).is_some();
        let uses = edit::icon_uses(database).map_err(|error| error.code())?;
        let uses = uses.get(&icon).copied().unwrap_or_default();
        if !is_there && form.is_some_and(|form| self.icon_form(form).is_none()) {
            // Only the form had it. The user has closed that in the meantime.
            return Ok(());
        }
        let replacement = IconReplacement {
            tab: id,
            icon,
            new,
            uses,
        };
        if uses.is_unused() {
            return self.store_picture(&replacement);
        }
        let name = self.icon_name(id, icon).unwrap_or_default();
        let pending = Pending::about(Question::ReplaceIcon, Subject::Object(id, icon));
        self.ask(pending.named(name.expose()));
        self.icon_replacement = Some(replacement);
        Ok(())
    }

    /// The user has said yes.
    pub(super) fn replace_icon(&mut self) {
        if let Some(replacement) = self.icon_replacement.take() {
            let result = self.store_picture(&replacement);
            self.report(replacement.tab, result);
        }
    }

    fn store_picture(&mut self, replacement: &IconReplacement) -> Result<(), &'static str> {
        self.change(replacement.tab, |database, now| {
            let file = SecretBytes::copy_of(replacement.new.file.expose())?;
            edit::replace_icon_image(database, replacement.icon, file, now).map(|_| ())
        })
    }

    /// Shows what belongs to the open question.
    pub(super) fn show_icon_replacement(&mut self, window: &MainWindow) {
        let mut questions = self.questions.iter();
        if !questions.any(|pending| pending.question == Question::ReplaceIcon) {
            self.icon_replacement = None;
        }
        let uses = self.icon_replacement.as_ref();
        let uses = uses.map(|replacement| replacement.uses).unwrap_or_default();
        let page = window.global::<Page>();
        page.set_entries(int(uses.entries));
        page.set_groups(int(uses.groups));
        page.set_earlier_versions(int(uses.earlier_versions));
    }
}
