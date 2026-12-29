//! Opening addresses.

use std::io;

use windows::{
    Win32::UI::{
        Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
    core::{PCWSTR, w},
};

use super::{apartment::in_apartment, system_error, wide};
use crate::WebAddress;

/// Lets Windows open an address with the program that the user has chosen for it.
pub(crate) fn open_web_address(address: &WebAddress) -> io::Result<()> {
    let address = wide(as_argument(address.as_str()))?;
    in_apartment(|| {
        let mut what = SHELLEXECUTEINFOW {
            cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or_default(),
            // The thread ends right after the call, and the caller shows what went wrong.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpFile: PCWSTR(address.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: The structure names its size, and its texts end with a zero and live
        // until the end of the call.
        #[allow(unsafe_code)]
        unsafe { ShellExecuteExW(&raw mut what) }.map_err(system_error)
    })
}

/// The address in a form that stays one argument.
///
/// Windows puts it between quotation marks into the command line of the browser. A mark
/// in the address, or a backslash at its end, would end the argument, and the rest of the
/// address could be an option. Both are possible in no valid address. For browsers, the
/// backslash is a slash before the question mark.
fn as_argument(address: &str) -> String {
    let start = address.find(['?', '#']).unwrap_or(address.len());
    let (place, rest) = address.split_at_checked(start).unwrap_or((address, ""));
    let address = place.replace('\\', "/") + &rest.replace('\\', "%5C");
    address.replace('"', "%22")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser is not started: it would open a window.
    #[test]
    fn an_address_is_one_argument() {
        for (address, expected) in [
            ("https://example.org/a?b=c#d", "https://example.org/a?b=c#d"),
            (
                r#"https://example.org/" --x="y"#,
                "https://example.org/%22 --x=%22y",
            ),
            (r"https://example.org\", "https://example.org/"),
            (
                r"https://example.org/a\b?c\",
                "https://example.org/a/b?c%5C",
            ),
            (r#"https://example.org/#\""#, "https://example.org/#%5C%22"),
        ] {
            assert_eq!(as_argument(address), expected);
        }
    }
}
