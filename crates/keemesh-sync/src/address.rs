//! What the addresses of all kinds of servers have in common.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::target::Place;

/// A file or folder at an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resource<'a> {
    /// The folder in which the database lies.
    Folder,
    /// The database.
    Database,
    /// The file with this name in the same folder.
    Beside(&'a str),
}

impl<'a> From<Place<'a>> for Resource<'a> {
    fn from(place: Place<'a>) -> Self {
        match place {
            Place::Database => Self::Database,
            Place::Beside(name) => Self::Beside(name),
        }
    }
}

/// The number of a host, or its name if that has to be looked up first.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Host {
    Name(String),
    Number(IpAddr),
}

impl Host {
    /// The number, or the name.
    pub(crate) fn number(&self) -> Result<IpAddr, &str> {
        match self {
            Self::Number(number) => Ok(*number),
            Self::Name(name) => Err(name),
        }
    }
}

/// Reads the host and the port.
pub(crate) fn authority(text: &str) -> Option<(Host, Option<u16>)> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, port) = rest.split_once(']')?;
        (
            Host::Number(IpAddr::V6(host.parse::<Ipv6Addr>().ok()?)),
            port,
        )
    } else {
        let end = text.find(':').unwrap_or(text.len());
        let (host, port) = text.split_at_checked(end)?;
        let host = match host.parse::<Ipv4Addr>() {
            Ok(number) => Host::Number(IpAddr::V4(number)),
            Err(_) => Host::Name(host_name(host)?),
        };
        (host, port)
    };
    let port = match port.strip_prefix(':') {
        // A sign in front of the number would be read as well.
        Some(port) if port.bytes().all(|byte| byte.is_ascii_digit()) => {
            Some(port.parse().ok().filter(|port| *port > 0)?)
        }
        None if port.is_empty() => None,
        _ => return None,
    };
    Some((host, port))
}

/// Checks the name of a host. Everything else than letters, digits, hyphens and
/// underscores between dots is refused, above all what would mean something else
/// in an address or in the head of a request.
///
/// So is a name that ends in a number, such as `192.168.1`: many programs read
/// it as another address than the one that it looks like.
fn host_name(text: &str) -> Option<String> {
    let name = text.strip_suffix('.').unwrap_or(text);
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    let last = name.rsplit('.').next()?;
    let is_number = last.bytes().all(|byte| byte.is_ascii_digit());
    let is_right = name.len() <= 253 && name.split('.').all(is_label) && !is_number;
    is_right.then(|| name.to_ascii_lowercase())
}

/// Replaces every percent sign with two hexadecimal digits by the byte that it
/// stands for. Other ones stay as they are: people write them, and some servers
/// as well.
pub(crate) fn decode(text: &str) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, behind)) = rest.split_first() {
        let digit = |byte: &u8| char::from(*byte).to_digit(16);
        let byte = match behind {
            [high, low, ..] if first == b'%' => digit(high).zip(digit(low)),
            _ => None,
        };
        let byte = byte.and_then(|(high, low)| u8::try_from(high * 16 + low).ok());
        decoded.push(byte.unwrap_or(first));
        let used = if byte.is_some() { 2 } else { 0 };
        rest = behind.get(used..).unwrap_or_default();
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<(String, Option<u16>)> {
        let (host, port) = authority(text)?;
        let host = match host.number() {
            Ok(number) => number.to_string(),
            Err(name) => format!("name {name}"),
        };
        Some((host, port))
    }

    #[test]
    fn what_is_a_host() {
        for (text, host, port) in [
            ("192.168.1.10", "192.168.1.10", None),
            ("192.168.1.10:1445", "192.168.1.10", Some(1445)),
            ("NAS.Local.", "name nas.local", None),
            ("my_nas-2:445", "name my_nas-2", Some(445)),
            ("[2001:DB8:0::1]", "2001:db8::1", None),
            ("[::1]:65535", "::1", Some(65535)),
        ] {
            assert_eq!(read(text), Some((host.to_owned(), port)), "{text}");
        }
    }

    #[test]
    fn what_is_none() {
        for text in [
            "",
            ".",
            "nas..local",
            "-/",
            "nas/x",
            "nas x",
            "nas@x",
            "nas\\x",
            "müsli",
            "192.168.1",
            "1",
            "nas:",
            "nas:0",
            "nas:+1",
            "nas:65536",
            "nas:x",
            "nas:1:2",
            "::1",
            "[::1",
            "[nas]",
            "[::1]x",
            "[]",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        let long = "a".repeat(64);
        assert_eq!(read(&long), None);
        assert_eq!(read(&["a"; 128].join(".")), None);
    }

    #[test]
    fn percent_signs() {
        for (text, expected) in [
            ("", ""),
            ("a b", "a b"),
            ("a%20b%2Fc%2f", "a b/c/"),
            ("%C3%BC", "ü"),
            ("50%", "50%"),
            ("%zz%2", "%zz%2"),
            ("%%41", "%A"),
            ("%+1", "%+1"),
        ] {
            assert_eq!(decode(text), expected.as_bytes(), "{text}");
        }
        assert_eq!(decode("%FF%00"), [0xFF, 0]);
    }
}
