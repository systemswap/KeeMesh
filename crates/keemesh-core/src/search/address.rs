//! Comparing web addresses by the computer they lead to (AF-02).
//!
//! Whoever compares addresses as texts takes `evil-example.com` or
//! `example.com.evil.net` for `example.com`. Here an address is taken apart
//! first, by strict rules, and only the name of the computer is compared,
//! part by part. An address whose meaning is not certain belongs to no site:
//! a missing match costs a search by hand, a wrong one a password.

use std::net::{Ipv4Addr, Ipv6Addr};

use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

use super::{
    found::{Found, Object, Walk},
    punycode,
};
use crate::{
    error::Result,
    model::{Database, field_name},
};

/// Longest name of a computer (RFC 1035, section 2.3.4, without the length
/// byte of the empty name at the end).
const MAX_NAME: usize = 253;

/// Longest part of such a name.
const MAX_LABEL: usize = 63;

/// Longest text that is looked at for a name. Percent signs are not decoded
/// and every character of a name takes at least a byte, so a longer one is
/// none.
const MAX_WRITTEN: usize = 4 * MAX_NAME;

/// The computer that a web address leads to.
#[derive(Clone, PartialEq, Eq)]
pub struct Host(Kind);

#[derive(Clone, PartialEq, Eq)]
enum Kind {
    /// A name in small letters, in the form in which it is sent: letters
    /// outside of ASCII are encoded.
    Name(String),
    V4(Ipv4Addr),
    V6(Ipv6Addr),
}

impl core::fmt::Debug for Host {
    /// Shows only the kind: which sites somebody uses is nobody's business.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self.0 {
            Kind::Name(_) => "Host(name)",
            Kind::V4(_) | Kind::V6(_) => "Host(number)",
        })
    }
}

impl Host {
    /// The computer in an address with `http://`, `https://` or no scheme at
    /// all, for example `example.com/login`. Case, a port, a user name in
    /// front of it, a dot at the end and everything behind the name make no
    /// difference. Names with other letters than the English ones are read in
    /// both spellings, `bücher.example` and `xn--bcher-kva.example`.
    ///
    /// `None` for other schemes and for everything that programs read in
    /// different ways: backslashes, white space, percent signs in the name,
    /// numbers that are no complete IP address.
    #[must_use]
    pub fn of(address: &str) -> Option<Self> {
        let address = address.trim();
        let (has_scheme, rest) = match address.split_once("://") {
            Some((scheme, rest)) if is_web(scheme) => (true, rest),
            // The text can also stand in the parameters, as in
            // `example.com/?next=https://example.org`.
            Some((before, _)) if !before.contains(['/', '?', '#']) => return None,
            _ => (false, address),
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = rest.get(..end)?;
        let is_odd = |c: char| c == '\\' || c.is_whitespace() || c.is_control();
        if authority.contains(is_odd) {
            return None;
        }
        let place = match authority.rsplit_once('@') {
            // Only what follows the last one is the computer.
            Some((_, place)) if has_scheme => place,
            // An address for mail, or another scheme such as `mailto:`.
            Some(_) => return None,
            None => authority,
        };

        if let Some(rest) = place.strip_prefix('[') {
            let (number, port) = rest.split_once(']')?;
            let is_port = port.is_empty() || port.strip_prefix(':').is_some_and(is_port);
            return is_port.then_some(Self(Kind::V6(number.parse().ok()?)));
        }
        if let Ok(number) = place.parse() {
            return Some(Self(Kind::V6(number)));
        }
        let name = match place.split_once(':') {
            // `https:` in front of a single slash is no name.
            Some((name, port)) if is_port(port) && (has_scheme || !port.is_empty()) => name,
            Some(_) => return None,
            None => place,
        };
        Self::from_name(name)
    }

    fn from_name(name: &str) -> Option<Self> {
        let name = name.strip_suffix('.').unwrap_or(name);
        if name.len() > MAX_WRITTEN {
            return None;
        }
        let mut written = String::new();
        for label in name.split('.') {
            let label = ascii_label(label)?;
            if !written.is_empty() {
                written.push('.');
            }
            written.push_str(&label);
            if written.len() > MAX_NAME {
                return None;
            }
        }
        // Browsers read every name that ends with a number as an IP address,
        // `127.1` for example as 127.0.0.1.
        let last = written.rsplit('.').next().unwrap_or_default();
        if is_number(last) {
            return written.parse().ok().map(|number| Self(Kind::V4(number)));
        }
        Some(Self(Kind::Name(written)))
    }

    /// Whether both belong together: they are the same, or one is a subdomain
    /// of the other. Numbers have to be the same.
    ///
    /// A name with a single part, such as `intranet`, has no subdomains here:
    /// it could be the end of any name. Which longer ends belong to nobody,
    /// such as `co.uk`, is not known here. Therefore `login.example.com` and
    /// `www.example.com` do not belong together, but both belong to
    /// `example.com`.
    #[must_use]
    pub fn belongs_to(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Kind::Name(one), Kind::Name(another)) => {
                one == another || is_inside(one, another) || is_inside(another, one)
            }
            (one, another) => one == another,
        }
    }
}

/// Whether `name` is a subdomain of `domain`.
fn is_inside(name: &str, domain: &str) -> bool {
    let front = name.strip_suffix(domain);
    domain.contains('.') && front.is_some_and(|front| front.ends_with('.'))
}

fn is_web(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
}

/// Whether this is the number of a port. An empty one means the usual port.
fn is_port(text: &str) -> bool {
    let is_digits = text.bytes().all(|byte| byte.is_ascii_digit());
    text.is_empty() || (is_digits && text.parse::<u16>().is_ok())
}

/// Whether a browser takes this for a number, decimal or hexadecimal.
fn is_number(label: &str) -> bool {
    let hexadecimal = label.strip_prefix("0x");
    let is_hexadecimal = |rest: &str| rest.bytes().all(|byte| byte.is_ascii_hexdigit());
    label.bytes().all(|byte| byte.is_ascii_digit()) || hexadecimal.is_some_and(is_hexadecimal)
}

/// A part of a name in small letters, encoded if it has other letters than
/// the English ones.
///
/// This is stricter than the standard for such names (UTS 46). Everything
/// that is neither a letter nor a digit nor a mark is refused, so nothing in
/// the name can turn into a dot or a slash.
fn ascii_label(label: &str) -> Option<String> {
    let ascii = if label.is_ascii() {
        label.to_ascii_lowercase()
    } else {
        let is_allowed = |c: char| c.is_alphanumeric() || canonical_combining_class(c) != 0;
        let is_plain = |c: char| c == '-' || c == '_' || is_allowed(c);
        if !label.chars().all(is_plain) {
            return None;
        }
        let small = label.nfkc().flat_map(char::to_lowercase);
        let small: String = small.nfc().collect();
        if !small.chars().all(is_plain) {
            return None;
        }
        // The encoded form has at least one letter for each of these. The work
        // for it grows with the square of their number, and a file can have
        // such a name in every entry.
        if small.chars().count() > MAX_LABEL {
            return None;
        }
        if small.is_ascii() {
            small
        } else {
            format!("xn--{}", punycode::encode(&small)?)
        }
    };
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    let is_valid = (1..=MAX_LABEL).contains(&ascii.len()) && ascii.bytes().all(is_allowed);
    is_valid.then_some(ascii)
}

/// All entries whose address belongs to the site of `address`, see
/// [`Host::belongs_to`]. Groups for which searching is switched off are left
/// out.
///
/// References and placeholders in an address are not resolved. Nothing is
/// found if `address` is no web address.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn by_address<'a>(database: &'a Database, address: &str) -> Result<Found<'a>> {
    let mut walk = Walk::new(database, None);
    let Some(wanted) = Host::of(address) else {
        return Ok(walk.finish());
    };
    while let Some(visited) = walk.next()? {
        if !visited.is_searched {
            continue;
        }
        for entry in &visited.group.entries {
            let host = Host::of(entry.current.text(field_name::URL));
            if host.is_some_and(|host| host.belongs_to(&wanted)) {
                walk.add(Object::Entry(entry), Some(visited.index))?;
            }
        }
    }
    Ok(walk.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Entry, Group, Inheritable, Uuid};

    fn name(address: &str) -> Option<String> {
        Host::of(address).map(|host| match host.0 {
            Kind::Name(name) => name,
            Kind::V4(number) => number.to_string(),
            Kind::V6(number) => number.to_string(),
        })
    }

    fn belong_together(one: &str, another: &str) -> bool {
        let (one, another) = (Host::of(one).unwrap(), Host::of(another).unwrap());
        let result = one.belongs_to(&another);
        assert_eq!(another.belongs_to(&one), result);
        result
    }

    #[test]
    fn the_computer_in_an_address() {
        for (address, expected) in [
            ("example.com", "example.com"),
            (" https://Example.COM ", "example.com"),
            ("HTTP://example.com:8080/a?b#c", "example.com"),
            ("https://example.com:", "example.com"),
            ("example.com:443/login", "example.com"),
            ("https://anna:pass@example.com", "example.com"),
            ("https://a@b@example.com/x@y", "example.com"),
            ("https://example.com./", "example.com"),
            ("https://example.com?next=https://other.org", "example.com"),
            ("example.com/?next=https://other.org", "example.com"),
            ("https://example.com#@other.org", "example.com"),
            ("https://example.com/\\other.org", "example.com"),
            ("my_server", "my_server"),
            ("https://192.0.2.7:80/", "192.0.2.7"),
            ("https://[2001:DB8::0:1]:443/", "2001:db8::1"),
            ("[::1]", "::1"),
            ("2001:db8::1", "2001:db8::1"),
            ("https://1und1.example", "1und1.example"),
            ("https://xn--bcher-kva.example", "xn--bcher-kva.example"),
            ("https://bücher.example", "xn--bcher-kva.example"),
            ("https://BU\u{308}CHER.example", "xn--bcher-kva.example"),
            ("ｅｘａｍｐｌｅ.com", "example.com"),
        ] {
            assert_eq!(name(address).as_deref(), Some(expected), "{address}");
        }
    }

    #[test]
    fn what_is_not_certain_is_refused() {
        let encoded = |count| {
            Some(format!(
                "xn--{}",
                punycode::encode(&"\u{e4}".repeat(count))?
            ))
        };
        let longest =
            (1..).take_while(|count| encoded(*count).is_some_and(|text| text.len() <= 63));
        let longest = "\u{e4}".repeat(longest.last().unwrap());
        assert!(name(&format!("{longest}.example")).is_some());
        assert_eq!(name(&format!("{longest}\u{e4}.example")), None);
        assert_eq!(name(&format!("{}.example", "\u{e4}".repeat(64))), None);
        let long_label = format!("{}.example", "a".repeat(64));
        let long_name = format!("{}example", "a.".repeat(124));
        let huge = "ä".repeat(100_000);
        for address in [
            "",
            " ",
            "https://",
            "https:///path",
            "https:example.com",
            "https:/example.com",
            "https:",
            "//example.com",
            "ftp://example.com",
            "javascript://example.com/%0aalert(1)",
            "androidapp://org.example.app",
            "mailto:anna@example.com",
            "anna@example.com",
            "https://example.com\\@evil.net",
            "https://evil.net\\.example.com",
            "https://exa mple.com",
            "https://exa\tmple.com",
            "https://exa\nmple.com",
            "https://example.com:port",
            "https://example.com:70000",
            "https://example.com:+80",
            "https://example.com:80:80",
            "https://exam%70le.com",
            "https://example..com",
            "https://.example.com",
            "https://example.com..",
            "https://example.com,evil.net",
            "https://example.com;evil.net",
            // Characters that browsers turn into a dot or a slash.
            "https://example。com",
            "https://evil．net",
            "https://evil.net\u{2100}.example.com",
            "https://example.com／evil.net",
            // Characters that nobody can see.
            "https://exam\u{AD}ple.com",
            "https://exam\u{200D}ple.com",
            // Numbers that browsers complete or convert.
            "https://127.1",
            "https://2130706433",
            "https://0x7f000001",
            "https://0x7f.1",
            "https://192.0.2.07",
            "https://192.0.2.256",
            "https://192.0.2.1.1",
            "https://example.1",
            "https://[::1",
            "https://[::1]x",
            "https://[::1]:x",
            "https://[example.com]",
            "https://[fe80::1%25eth0]",
            &long_label,
            &long_name,
            &huge,
        ] {
            assert_eq!(name(address), None, "{address}");
        }
    }

    #[test]
    fn a_foreign_domain_never_belongs_to_a_site() {
        for other in [
            "evil-example.com",
            "evilexample.com",
            "example.com.evil.net",
            "example.com-evil.net",
            "example.co",
            "example.comm",
            "example.org",
            "xample.com",
            "com",
            "https://example.com@evil.net",
            "https://evil.net/example.com",
            "https://evil.net/?example.com",
            "https://evil.net#example.com",
            // A Cyrillic letter that looks the same.
            "ex\u{430}mple.com",
        ] {
            assert!(!belong_together("https://example.com", other), "{other}");
        }
        assert!(!belong_together("login.example.com", "www.example.com"));
        assert!(!belong_together("com", "example.com"));
        assert!(!belong_together("192.0.2.1", "192.0.2.10"));
        assert!(!belong_together("[2001:db8::1]", "[2001:db8::2]"));
    }

    #[test]
    fn the_same_site_and_its_subdomains() {
        for (one, another) in [
            ("https://example.com", "example.com:8080/login"),
            ("example.com", "https://www.example.com"),
            ("example.com", "https://a.b.c.example.com"),
            ("bücher.example", "https://shop.xn--bcher-kva.example"),
            ("intranet", "http://intranet:8080"),
            ("192.0.2.1", "http://192.0.2.1:80"),
            ("[2001:db8::1]", "2001:db8:0::1"),
        ] {
            assert!(belong_together(one, another), "{one}, {another}");
        }
    }

    #[test]
    fn a_port_or_a_name_is_not_in_the_debug_output() {
        let output = format!("{:?}", Host::of("https://example.com"));
        assert_eq!(output, "Some(Host(name))");
    }

    #[test]
    fn entries_of_a_site() {
        let entry = |title: &str, url: &str| {
            let mut entry = Entry::with_uuid(Uuid::ZERO);
            entry.current.set_field("Title", title.into(), false);
            entry.current.set_field("URL", url.into(), false);
            entry
        };
        let off = Group {
            entries: vec![entry("off", "example.com")],
            searching_enabled: Inheritable::No.into(),
            ..Group::with_uuid(Uuid::ZERO)
        };
        let root = Group {
            entries: vec![
                entry("example.com", ""),
                entry("one", "https://example.com/login"),
                entry("foreign", "https://evil-example.com"),
                entry("two", "accounts.example.com"),
            ],
            groups: vec![off],
            ..Group::with_uuid(Uuid::ZERO)
        };
        let database = Database::new(root);
        let titles = |address: &str| -> Vec<String> {
            let found = by_address(&database, address).unwrap();
            let titles = found.matches().iter().map(|found| match found.object {
                Object::Entry(entry) => entry.current.title().to_owned(),
                Object::Group(_) => panic!("a group"),
            });
            titles.collect()
        };
        assert_eq!(titles("https://example.com/start"), ["one", "two"]);
        assert_eq!(titles("https://accounts.example.com"), ["one", "two"]);
        assert_eq!(titles("https://www.example.com"), ["one"]);
        assert!(titles("").is_empty());
        assert!(titles("about:blank").is_empty());
    }
}
