//! The implementations for Linux.

mod bus;
mod clipboard;
mod events;
mod keyring;
mod portal;
mod trash;
mod trash_folder;
mod web;

pub(crate) use clipboard::SystemClipboard;
pub(crate) use events::watch_system;
pub(crate) use keyring::Keyring;
pub(crate) use portal::Portal;
pub(crate) use trash::SystemTrash;
pub(crate) use web::open_web_address;
