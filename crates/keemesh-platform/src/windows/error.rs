//! Errors of the system.

use std::io;

use windows::{
    Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR},
    core::Error,
};

/// The error of a call as one of the standard library, which knows the kind of
/// the usual numbers.
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn system_error(error: Error) -> io::Error {
    match WIN32_ERROR::from_error(&error) {
        Some(ERROR_SUCCESS) | None => io::Error::from_raw_os_error(error.code().0),
        Some(WIN32_ERROR(number)) => io::Error::from_raw_os_error(number.cast_signed()),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{E_FAIL, ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};

    use super::*;

    #[test]
    fn an_error_keeps_its_number() {
        let denied = system_error(ERROR_ACCESS_DENIED.into());
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        let shared = system_error(ERROR_SHARING_VIOLATION.into());
        assert_eq!(shared.raw_os_error(), Some(32));
        let failed = system_error(E_FAIL.into());
        assert_eq!(failed.raw_os_error(), Some(E_FAIL.0));
    }
}
