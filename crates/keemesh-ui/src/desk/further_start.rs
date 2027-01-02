//! What another start of the program asks for (CFG-06).
//!
//! The other program has ended as soon as its request is accepted, so nothing
//! of it may get lost from then on. Neither may anything that the user has
//! begun here: they can have opened a file in the middle of it.

use std::path::PathBuf;

use keemesh_platform::{Handover, Handovers};

use super::{Desk, Place, dialogs::OpenDialog};

/// A database that is shown as soon as the user is free for it. Its tab is
/// there already.
pub(super) struct Awaited {
    path: PathBuf,
    /// What the window showed when it was asked for.
    from: Place,
}

impl Desk {
    /// Waits for further starts of the program. Without a thread for that, they
    /// are told after a while that this program does not answer.
    pub(crate) fn listen_to_further_starts(&mut self, handovers: Handovers) {
        let _ = self.jobs.listen(handovers, Self::further_start);
    }

    /// Does what the other start was asked for, unless this program is as good
    /// as gone.
    pub(crate) fn further_start(&mut self, handover: Handover) {
        if self.has_quit {
            // The databases are locked and the window is about to close. The
            // other program learns of it and takes the place of this one.
            return;
        }
        // Whoever starts the program does not want it to end. What was asked
        // because of that is asked again the next time.
        self.call_off_the_end();
        let request = handover.request();
        for path in &request.files {
            self.open_when_free(path.clone());
        }
        (self.bring_to_front)(&self.window(), request.mark.clone());
        handover.accept();
    }

    /// Opens a file as at the start. If the user is in the middle of something
    /// that another page would cover, only its tab appears for now.
    fn open_when_free(&mut self, path: PathBuf) {
        // A dialog that only tells something gives way.
        if matches!(self.open_dialog, OpenDialog::About | OpenDialog::Support) {
            self.open_dialog = OpenDialog::None;
        }
        if self.is_engaged() {
            self.tab_for(&path);
            let from = self.place;
            self.awaited = Some(Awaited { path, from });
        } else {
            self.open_database(path);
        }
    }

    /// Whether something is open that the user has to finish first: a question,
    /// a dialog, or the form for a new database with something in it. A new
    /// page would take the keyboard from it or clear it.
    ///
    /// The editor for entries is not among them. It keeps what is in it while
    /// another tab is shown.
    fn is_engaged(&self) -> bool {
        self.is_asking() || self.place == Place::NewDatabase && self.has_begun_new_database()
    }

    /// Shows the database that has waited, once nothing is in its way any more.
    pub(super) fn show_awaited(&mut self) {
        let Some(awaited) = &self.awaited else { return };
        let is_from_form = awaited.from == Place::NewDatabase;
        // Whoever empties the form goes on with it.
        if self.is_engaged() || is_from_form && self.place == Place::NewDatabase {
            return;
        }
        let Some(Awaited { path, .. }) = self.awaited.take() else {
            return;
        };
        // Whoever has left the form for another page is busy there, and the tab can
        // have been closed beside it.
        let has_tab = self.tabs.iter().any(|tab| tab.session.path() == path);
        if !is_from_form || self.place == Place::Start && has_tab {
            self.open_database(path);
        }
    }
}
