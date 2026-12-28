//! Application logic of KeeMesh without a user interface.
//!
//! Nothing here blocks for long on its own: what takes time is a job. The
//! user interface runs a job in another thread and hands the result back to
//! the session (ARC-05).

#![forbid(unsafe_code)]

mod auto_lock;
pub mod config;
mod error;
mod secret_clipboard;
mod session;

pub use auto_lock::AutoLock;
pub use error::{Error, Result};
pub use secret_clipboard::SecretClipboard;
pub use session::{
    CreateJob, Credentials, KeyFileContent, SaveJob, SaveReport, Saved, Session, UnlockJob,
    Unlocked,
};

/// The interfaces to the operating system that the application logic uses.
pub use keemesh_platform::{AppPaths, Clipboard, Moment};
