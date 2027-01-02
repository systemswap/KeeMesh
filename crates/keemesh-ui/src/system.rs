//! What the user interface needs of the system.
//!
//! Everything comes from outside, so that a test can run without the desktop
//! and without the real clipboard.

use std::{io, sync::Arc};

use chrono::{Local, TimeZone};
use keemesh_core::model::Time;
use keemesh_platform::{
    AppPaths, Clipboard, FileDialog, Moment, SecretStore, StartMark, SystemEvents, Trash,
    WebAddress, open_web_address, system_clipboard, system_events, system_file_dialog,
    system_language, system_secret_store, system_trash,
};

use crate::generated::MainWindow;

/// How far the local time is ahead of UTC.
pub trait LocalTime {
    /// The seconds at a point in time that is given in seconds since 1970.
    fn offset_at(&self, unix: i64) -> i32;
}

/// Brings the window to the front, see `front.rs`.
pub(crate) type BringToFront = Box<dyn Fn(&MainWindow, Option<StartMark>)>;

fn bring_to_front() -> BringToFront {
    #[cfg(not(target_os = "android"))]
    return Box::new(crate::front::bring_to_front);
    // There is one program anyway, and the system brings it to the front.
    #[cfg(target_os = "android")]
    Box::new(|_, _| {})
}

/// The system as the user interface sees it.
pub struct System {
    /// The folders of the program.
    pub paths: AppPaths,
    /// The clipboard.
    pub clipboard: Box<dyn Clipboard + Send>,
    /// The dialogs for choosing a file.
    pub dialog: Arc<dyn FileDialog>,
    /// Takes files that the user can bring back.
    pub trash: Arc<dyn Trash>,
    /// Keeps the passwords for servers (SEC-43).
    pub secrets: Arc<dyn SecretStore>,
    /// Opens an address in the browser. Runs in a thread of its own.
    pub open_address: fn(&WebAddress) -> io::Result<()>,
    /// Brings the window to the front, with the mark of a further start.
    pub(crate) bring_to_front: BringToFront,
    /// Tells when the screen is locked, the computer goes to standby and so on.
    pub events: SystemEvents,
    /// The clock for periods such as the one without activity.
    pub clock: Box<dyn Fn() -> Moment>,
    /// The clock with the date, for what depends on the day that it is.
    pub date: Box<dyn Fn() -> Time>,
    /// The time zone of the user.
    pub local_time: Box<dyn LocalTime>,
    /// The language of the system, such as `de_DE`.
    pub language: Option<String>,
}

impl System {
    /// The system on which the program runs.
    #[must_use]
    pub fn real(paths: AppPaths) -> Self {
        Self {
            trash: Arc::from(system_trash(&paths, offset_at)),
            secrets: Arc::from(system_secret_store()),
            paths,
            clipboard: system_clipboard().unwrap_or_else(|_| Box::new(NoClipboard)),
            dialog: Arc::from(system_file_dialog()),
            open_address: open_web_address,
            bring_to_front: bring_to_front(),
            events: system_events(),
            clock: Box::new(Moment::now),
            date: Box::new(Time::now),
            local_time: Box::new(ZoneOfUser),
            language: system_language(),
        }
    }
}

/// Stands in where there is no clipboard. The user learns of it when
/// something is to be copied.
struct NoClipboard;

impl Clipboard for NoClipboard {
    fn copy(&mut self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn clear_own(&mut self) -> io::Result<bool> {
        Ok(false)
    }
}

/// The time zone that is set in the system.
struct ZoneOfUser;

impl LocalTime for ZoneOfUser {
    fn offset_at(&self, unix: i64) -> i32 {
        offset_at(unix)
    }
}

fn offset_at(unix: i64) -> i32 {
    Local
        .timestamp_opt(unix, 0)
        .earliest()
        .map_or(0, |time| time.offset().local_minus_utc())
}
