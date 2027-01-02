//! The implementations for Windows.
//!
//! Every call of the system is in one of these modules, behind a function that is
//! safe to use. All names and paths are UTF-16 on the way there and back.

mod access_list;
mod apartment;
mod credentials;
mod dialog;
pub(crate) mod endpoint;
mod error;
mod events;
mod file_number;
mod from_medium;
mod identity;
mod open;
mod pipe;
mod process;
mod recycle_bin;
mod rename;
mod start;
mod text;
mod user;
mod volume;
mod web;

pub(crate) use access_list::AccessList;
pub(crate) use credentials::CredentialManager;
pub(crate) use dialog::SystemDialog;
pub(crate) use error::system_error;
pub(crate) use events::watch_system;
pub(crate) use file_number::number_of;
pub(crate) use from_medium::FromMedium;
pub(crate) use open::{
    check_writable, open_for_a_look, open_to_overwrite, open_unwritten, sync_folder,
};
pub(crate) use process::{forbid_memory_dumps, since_start};
pub(crate) use recycle_bin::RecycleBin;
pub(crate) use rename::{rename_new, replace};
pub(crate) use start::{attach_terminal, show_failure};
pub(crate) use text::{wide, wide_path, without_prefix};
pub(crate) use user::{Folder, folder_of_user, language_of_user};
pub(crate) use volume::medium_of;
pub(crate) use web::open_web_address;
