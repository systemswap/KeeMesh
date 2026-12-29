//! Opening the address of an entry in the browser (UI-53).

use std::io;

/// An address of a website. Nothing else can be opened.
///
/// A database can have been changed by another device, and an address can name
/// a program or a file that is started. What is not clearly a website is only
/// shown and copied.
#[derive(Clone, PartialEq, Eq)]
pub struct WebAddress(String);

impl WebAddress {
    /// The address, or `None` if it does not start with `http://` or
    /// `https://`, names no host or contains white space or control
    /// characters. White space around it does not count.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://")?;
        let is_web = ["http", "https"]
            .iter()
            .any(|web| scheme.eq_ignore_ascii_case(web));
        let host = rest.split(['/', '?', '#', '\\']).next()?;
        let host = host.rsplit('@').next()?;
        let has_host = !host.is_empty() && !host.starts_with(':');
        let is_clean = !text.chars().any(|c| c.is_whitespace() || c.is_control());
        (is_web && has_host && is_clean).then(|| Self(text.to_owned()))
    }

    /// The address as it is opened.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Leaves out the address: it is content of a database.
impl core::fmt::Debug for WebAddress {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("WebAddress(..)")
    }
}

/// Opens an address in the browser of the user.
///
/// The desktop may ask which browser to take, and the function waits for the
/// answer, so it is called in a thread of its own.
///
/// # Errors
///
/// Nothing can open addresses.
pub fn open_web_address(address: &WebAddress) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    return crate::linux::open_web_address(address);
    #[cfg(windows)]
    return crate::windows::open_web_address(address);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = address;
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_websites_are_opened() {
        for address in [
            "https://example.org",
            "http://example.org/a?b=c#d",
            "HTTPS://EXAMPLE.ORG",
            "https://name:word@example.org:8443/",
            "http://[2001:db8::1]/",
            "https://b\u{FC}cher.example",
        ] {
            assert_eq!(WebAddress::new(address).unwrap().as_str(), address);
        }
        let around = WebAddress::new("  https://example.org\n").unwrap();
        assert_eq!(around.as_str(), "https://example.org");
        for address in [
            "",
            "example.org",
            "cmd://calc",
            "file:///etc/passwd",
            "file://localhost/etc/passwd",
            "javascript://example.org/%0aalert(1)",
            "ftp://example.org",
            "https:example.org",
            "https://",
            "https:///path",
            "https://?query",
            "https://name@/path",
            "https://:80/",
            "https://example.org/a b",
            "https://example.org/a\nb",
            "https://example.org/\u{7}",
            "--help https://example.org",
            "xhttps://example.org",
        ] {
            assert_eq!(WebAddress::new(address), None, "{address}");
        }
    }

    #[test]
    fn debug_output_shows_no_address() {
        let address = WebAddress::new("https://example.org/some-secret").unwrap();
        assert!(!format!("{address:?}").contains("secret"));
    }
}
