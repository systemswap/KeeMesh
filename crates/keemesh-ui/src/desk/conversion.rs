//! A database whose local file has the old format KDBX 3.1 (KDBX-02).
//!
//! It can be looked at, and it is not written before the user has agreed to KDBX 4.
//! So they are asked right after the unlocking, and as soon as another program has put
//! such a file in the place of an open one (DB-09). The configuration remembers a "yes"
//! for good, and the session a "no" until the next unlocking. Every write waits for the
//! answer in `keemesh-service`; here is only who is asked when, and what becomes of
//! changes that must not reach the file.

use keemesh_service::{Conversion, Error, Occasion};

use super::{
    Desk,
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::generated::{Answer, Question};

impl Desk {
    /// Asks about the database that is shown, as soon as the user can answer: what they
    /// have open comes first. Called after everything that happens.
    pub(super) fn ask_about_conversion(&mut self) {
        let is_open = |id: &TabId| {
            let tab = self.tab(*id);
            tab.is_some_and(|tab| tab.session.conversion() == Some(Conversion::Open))
        };
        let id = self.usable_tab().filter(is_open);
        if let Some(id) = id.filter(|id| self.has_nothing_else_open(*id)) {
            self.ask_to_convert(id);
        }
    }

    /// The button on the page with the settings of the database.
    pub(super) fn ask_to_convert_after_all(&mut self) {
        let id = self.usable_tab().filter(|id| {
            let tab = self.tab(*id);
            tab.is_some_and(|tab| tab.session.conversion().is_some())
        });
        if let Some(id) = id {
            self.ask_to_convert(id);
        }
    }

    fn ask_to_convert(&mut self, id: TabId) {
        self.ask(Pending::about(Question::ConvertDatabase, Subject::Tab(id)));
    }

    pub(super) fn answered_about_conversion(&mut self, id: TabId, answer: Answer) {
        let Some(tab) = self.tab(id) else { return };
        match tab.session.conversion() {
            // Another program has written KDBX 4 in the meantime.
            None => {}
            Some(_) if answer == Answer::Yes => {
                self.allow_conversion(id);
                if self.tab(id).is_some_and(|tab| tab.leaving.is_some()) {
                    // The file gets the changes now. That was part of the question.
                    self.save_and_leave(id);
                    return;
                }
            }
            // What is in an editor could not be saved any more. The question comes again
            // after that.
            Some(Conversion::Open) if tab.editor.is_none() => self.refuse_conversion(id),
            Some(_) => {}
        }
        self.go_on_leaving(id);
    }

    /// The consent is for this database and for good. The file becomes one of KDBX 4 with
    /// the next save, and not now.
    fn allow_conversion(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        self.config.allow_conversion(tab.session.path());
        tab.session.allow_conversion();
        tab.saving.succeeded();
        self.save_config();
        self.save_if_due(id, Occasion::Change);
        self.sync_after_opening(id);
    }

    /// The database can only be looked at from now on. Changes that were made before the
    /// other file came go into a copy at once: they will not reach the file.
    fn refuse_conversion(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        tab.session.refuse_conversion();
        let is_settled = tab.session.is_settled();
        if !is_settled {
            self.rescue(id);
        }
    }

    /// A step of leaving a database whose file must not be written. Returns whether
    /// something has to happen first: an answer, or a copy of the changes.
    pub(super) fn waits_for_conversion(&mut self, id: TabId, occasion: Occasion) -> bool {
        let Some(tab) = self.tab(id) else {
            return false;
        };
        let Some(conversion) = tab.session.conversion() else {
            return false;
        };
        if tab.session.is_settled() {
            return false;
        }
        if conversion == Conversion::Open && occasion.is_attended() {
            self.show_tab(id);
            self.ask_to_convert(id);
        } else {
            self.hide_before_lock(id, occasion);
            self.rescue(id);
        }
        true
    }

    /// The page of a database that was just locked names the copy that has its last
    /// changes, unless the user has closed the message about it.
    pub(super) fn show_copy_after_lock(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let copies = self.config.rescued(tab.session.path());
        let Some(copy) = copies.last().map(|copy| copy.path.clone()) else {
            return;
        };
        if let Some(tab) = self.tab_mut(id) {
            let because = Error::OldFormat.code().to_owned();
            tab.unlock.show_rescued(&copy, because);
        }
    }
}
