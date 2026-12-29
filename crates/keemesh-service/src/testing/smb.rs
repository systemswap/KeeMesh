//! The SMB server of the tests of `keemesh-sync`, for the setup and the syncs of
//! this crate.

#![allow(dead_code)]

pub(crate) use super::support;

#[path = "../../../keemesh-sync/tests/smb/connection.rs"]
pub(crate) mod connection;
#[path = "../../../keemesh-sync/tests/smb/disk.rs"]
pub(crate) mod disk;
#[path = "../../../keemesh-sync/tests/smb/ntlm.rs"]
pub(crate) mod ntlm;
#[path = "../../../keemesh-sync/tests/smb/requests.rs"]
pub(crate) mod requests;
#[path = "../../../keemesh-sync/tests/smb/server.rs"]
pub(crate) mod server;
#[path = "../../../keemesh-sync/tests/smb/shares.rs"]
pub(crate) mod shares;
