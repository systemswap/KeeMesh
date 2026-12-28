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
//! [`kdbx::LockedFile::read`] looks at a file without a key. With a
//! [`key::CompositeKey`] the file is unlocked and gives its settings and its
//! decrypted content; [`kdbx::save`] turns both into a file again.

#![forbid(unsafe_code)]

pub mod crypto;
pub mod error;
pub mod kdbx;
pub mod key;
pub mod secret;

mod signature;
mod xml_path;

pub use error::{Error, Result};
