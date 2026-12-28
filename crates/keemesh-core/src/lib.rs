//! The core of KeeMesh: the data model of a password database, reading and
//! writing the KDBX format, merging two versions of a database, search,
//! password generator and TOTP.
//!
//! The core works on bytes that the caller hands in. It opens no file and no
//! network connection, knows no user interface and uses no other crate of the
//! workspace.
//!
//! # Opening and saving a file
//!
//! [`kdbx::LockedFile::read`] looks at a file without a key. The key for it is
//! derived from a [`key::CompositeKey`]. With that key [`file::open`] gives the
//! [`model::Database`] and the settings of the file, and [`file::save`] turns
//! both into a file again.
//!
//! Two layers work together for that: [`kdbx`] knows the bytes of a file and
//! nothing of the database, [`xml`] knows the document inside and nothing of
//! the file.
//!
//! # Changing a database
//!
//! The functions of [`edit`] change a database as a user does it. They keep
//! the history of the entries and set the times that a merge relies on.
//!
//! # Merging two versions
//!
//! [`merge::merge`] makes one database of two versions that were changed on
//! different devices. It loses nothing of either side and says what it had to
//! decide.

#![forbid(unsafe_code)]

pub mod crypto;
pub mod edit;
pub mod error;
pub mod file;
pub mod generator;
pub mod icon;
pub mod kdbx;
pub mod key;
pub mod merge;
pub mod model;
pub mod names;
pub mod refs;
pub mod search;
pub mod secret;
pub mod totp;
pub mod unlock_time;
pub mod xml;

mod memory;
mod signature;
mod stack;
mod xml_path;

pub use error::{Error, Result};
