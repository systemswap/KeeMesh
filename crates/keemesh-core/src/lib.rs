//! The core of KeeMesh: the data model of a password database, reading and
//! writing the KDBX format, merging two versions of a database, search,
//! password generator and TOTP.
//!
//! The core works on bytes that the caller hands in. It opens no file and no
//! network connection, knows no user interface and uses no other crate of the
//! workspace.

#![forbid(unsafe_code)]
