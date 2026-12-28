//! Files for a form that is open: an attachment, pictures for an icon.
//!
//! They are read in another thread. What the user has chosen belongs to the
//! form from that moment on, so saving waits for it.

use super::{Desk, dialogs::OpenDialog, tab::TabId};
use crate::presenter::problem;

/// An editor or the dialog of a group. Each one has a number of its own, so
/// that a file never gets into a form that was opened later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FormId {
    pub(super) tab: TabId,
    pub(super) number: u64,
}

/// The files that are being read for a form.
#[derive(Debug, Default)]
pub(super) struct Reads {
    running: usize,
    is_save_wanted: bool,
}

impl Reads {
    pub(super) fn begin(&mut self) {
        self.running += 1;
    }

    pub(super) fn are_running(&self) -> bool {
        self.running > 0
    }

    /// The user wants to save. Returns whether that has to wait; then the form
    /// is saved when everything was read.
    pub(super) fn hold_up(&mut self) -> bool {
        self.is_save_wanted = self.are_running();
        self.is_save_wanted
    }

    /// Whether the user waits for the files.
    pub(super) fn are_awaited(&self) -> bool {
        self.is_save_wanted
    }

    /// Something was read. If it cannot be used, the form stays open to say
    /// so. Returns whether the form is to be saved now.
    fn end(&mut self, is_usable: bool) -> bool {
        self.running = self.running.saturating_sub(1);
        self.is_save_wanted &= is_usable;
        !self.are_running() && std::mem::take(&mut self.is_save_wanted)
    }
}

impl Desk {
    fn reads(&mut self, form: FormId) -> Option<&mut Reads> {
        if let OpenDialog::Group(dialog) = &mut self.open_dialog
            && dialog.id() == form
        {
            return Some(&mut dialog.reads);
        }
        let tab = self.tabs.iter_mut().find(|tab| tab.id == form.tab)?;
        let editor = tab.editor.as_mut();
        let editor = editor.filter(|editor| editor.number == form.number);
        editor.map(|editor| &mut editor.reads)
    }

    pub(super) fn begin_to_read(&mut self, form: FormId) {
        if let Some(reads) = self.reads(form) {
            reads.begin();
        }
    }

    /// Everything of one choice was read. `is_usable` tells whether the form
    /// could take all of it. The error is a code for the window: what the user
    /// has chosen is lost.
    pub(super) fn end_to_read(
        &mut self,
        form: FormId,
        is_usable: bool,
    ) -> Result<(), &'static str> {
        let is_open = self.tab(form.tab).is_some_and(super::Tab::has_content);
        match self.reads(form).map(|reads| reads.end(is_usable)) {
            Some(true) => match &self.open_dialog {
                OpenDialog::Group(dialog) if dialog.id() == form => self.save_group(),
                _ => self.save_editor(form.tab),
            },
            Some(false) => {}
            // The user has closed the form, and the files go with it. The lock
            // has not asked for them.
            None if is_open => {}
            None => return Err(problem::FILES_NOT_ADDED),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_waits_until_everything_was_read() {
        let mut reads = Reads::default();
        assert!(!reads.hold_up());
        reads.begin();
        reads.begin();
        assert!(reads.hold_up() && reads.are_awaited());
        assert!(!reads.end(true));
        assert!(reads.end(true));
        assert!(!reads.are_awaited() && !reads.hold_up());
    }

    #[test]
    fn a_file_that_cannot_be_used_keeps_the_form_open() {
        let mut reads = Reads::default();
        reads.begin();
        reads.begin();
        assert!(reads.hold_up());
        assert!(!reads.end(false));
        assert!(!reads.end(true));
        // The user can try it again.
        assert!(!reads.hold_up());
    }
}
