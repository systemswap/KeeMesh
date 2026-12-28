//! The program as `keemesh-app` starts it.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use slint::{CloseRequestResponse, ComponentHandle, PlatformError};

use crate::{desk::Desk, generated::MainWindow, system::System};

/// The window with everything behind it.
pub struct App {
    window: MainWindow,
    desk: Rc<RefCell<Desk>>,
}

impl App {
    /// Reads the configuration and makes the window. `app_id` is the name
    /// under which the desktop knows the program.
    ///
    /// # Errors
    ///
    /// There is no screen on which the window could be shown.
    pub fn new(system: System, app_id: &str) -> Result<Self, PlatformError> {
        let window = MainWindow::new()?;
        slint::set_xdg_app_id(app_id)?;
        let desk = Desk::start(&window, system);
        let weak = window.as_weak();
        window.window().on_close_requested(move || {
            // The desk may have to save or to ask first. It ends the program
            // itself when it is ready.
            if weak
                .upgrade()
                .is_none_or(|window| window.invoke_close_asked())
            {
                CloseRequestResponse::HideWindow
            } else {
                CloseRequestResponse::KeepWindowShown
            }
        });
        Ok(Self { window, desk })
    }

    /// Opens a database that was named when the program was started.
    pub fn open(&self, path: PathBuf) {
        self.desk.borrow_mut().open_at_start(path);
    }

    /// Shows the window until the user closes it.
    ///
    /// # Errors
    ///
    /// The window cannot be shown.
    pub fn run(&self) -> Result<(), PlatformError> {
        self.window.run()
    }
}
