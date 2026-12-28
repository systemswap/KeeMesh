//! The implementations for Linux.

mod clipboard;
mod portal;
mod web;

pub(crate) use clipboard::SystemClipboard;
pub(crate) use portal::Portal;
pub(crate) use web::open_web_address;
