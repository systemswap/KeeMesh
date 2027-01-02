//! The dialog about supporting KeeMesh (UI-59).

use keemesh_platform::WebAddress;
use slint::ComponentHandle;

use super::{Desk, Handle, connect, dialogs::OpenDialog};
use crate::generated::{MainWindow, Support};

/// The page for donations to the author of KeeMesh. The program only hands it to the
/// browser, and only when the user wants that (G-08).
pub(super) const DONATION_PAGE: &str = "https://ko-fi.com/systemswap";

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Support>();
        on_open => |desk| desk.open_support();
        on_open_page => |desk| desk.open_donation_page();
    }
}

impl Desk {
    fn open_support(&mut self) {
        if !self.is_asking() {
            self.open_dialog = OpenDialog::Support;
        }
    }

    /// The user wants to support the program. The browser opens the page.
    fn open_donation_page(&mut self) {
        if !matches!(self.open_dialog, OpenDialog::Support) {
            return;
        }
        self.open_dialog = OpenDialog::None;
        self.open_address(WebAddress::new(DONATION_PAGE));
    }
}
