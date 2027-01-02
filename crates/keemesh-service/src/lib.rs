//! Application logic of KeeMesh without a user interface.
//!
//! Nothing here blocks for long on its own: what takes time is a job. The
//! user interface runs a job in another thread and hands the result back to
//! the session (ARC-05).

#![forbid(unsafe_code)]

mod auto_lock;
pub mod config;
mod control;
mod credentials;
mod derivation;
mod error;
pub mod file_name;
mod finding;
mod foreign;
mod jobs;
mod keys;
mod load;
mod local_path;
mod relocation;
mod removal;
mod rescue;
mod reveal;
mod saving;
mod secret_clipboard;
mod session;
mod storage;
pub mod sync;
#[cfg(test)]
mod testing;

pub use auto_lock::AutoLock;
pub use credentials::{Credentials, KeyFileContent, read_key_file};
pub use derivation::JobControl;
pub use error::{Error, Result};
pub use finding::{Finding, FindingKind};
pub use jobs::{
    CopyJob, CostJob, CreateJob, ExportJob, LookJob, SaveJob, SaveReport, Saved, TakeInJob,
    UnlockJob,
};
pub use load::{Central, LoadJob, LookAtCentralJob, suggested_copy};
pub use relocation::{Former, FormerJob, FormerState, RelocateJob, Relocated, free_name};
pub use removal::{
    DeleteJob, LinkedFile, RemovableFile, Removal, RemovalJob, Removed, TrashJob, WithoutTrash,
};
pub use rescue::{ConfirmRescueJob, FindRescuedJob, FoundRescue, RescueJob, Rescued};
pub use reveal::{RevealJob, Revealed};
pub use saving::{AfterFailure, NextStep, Occasion, RETRY_AFTER, after_failed_save, next_step};
pub use secret_clipboard::SecretClipboard;
pub use session::{Conversion, ReadOnly, Session, SessionState, Unlocked};
pub use storage::{FileState, Leftover};

/// The interfaces to the operating system that the application logic uses.
pub use keemesh_platform::{AppPaths, Clipboard, Moment, SystemEvent, Trash};
