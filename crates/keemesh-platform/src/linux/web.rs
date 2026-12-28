//! Opening addresses.

use std::{
    io,
    process::{Command, Stdio},
};

use super::Portal;
use crate::WebAddress;

/// Lets the desktop open an address. If it has no service for that, the
/// script `xdg-open` does it, which knows older desktops as well.
pub(crate) fn open_web_address(address: &WebAddress) -> io::Result<()> {
    Portal::default()
        .open_address(address.as_str())
        .or_else(|_| by_script(address))
}

fn by_script(address: &WebAddress) -> io::Result<()> {
    // An address starts with its scheme, so it is never taken for an option.
    let status = Command::new("xdg-open")
        .arg(address.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::ErrorKind::Other.into())
    }
}
