//! Signing in (NET-24).

use core::fmt;

use base64::{Engine, prelude::BASE64_STANDARD};
use hyper::{
    HeaderMap,
    body::Bytes,
    header::{HeaderValue, WWW_AUTHENTICATE},
};
use keemesh_core::secret::SecretText;
use zeroize::Zeroizing;

use super::{challenge, digest::Digest};
use crate::target::{Result, TargetError};

/// The name and the password with which somebody signs in to a server. `Debug`
/// shows neither.
pub struct Login {
    pub(super) user: String,
    pub(super) password: SecretText,
}

impl Login {
    /// Returns `None` if a server could not understand this: HTTP allows no
    /// control characters, and no colon in the name (RFC 7617, section 2).
    #[must_use]
    pub fn new(user: String, password: SecretText) -> Option<Self> {
        let has_control = |text: &str| text.chars().any(char::is_control);
        let is_right =
            !user.contains(':') && !has_control(&user) && !has_control(password.expose());
        is_right.then_some(Self { user, password })
    }

    /// The header for the method Basic. It contains the password in a readable
    /// form.
    fn basic(&self) -> Result<HeaderValue> {
        let parts = [self.user.as_str(), ":", self.password.expose()];
        // Buffers that grow would leave parts of the password behind.
        let mut plain = Zeroizing::new(Vec::new());
        let length = parts.iter().map(|part| part.len()).sum();
        plain
            .try_reserve_exact(length)
            .map_err(|_| TargetError::Refused)?;
        for part in parts {
            plain.extend_from_slice(part.as_bytes());
        }
        let start = b"Basic ";
        let length = base64::encoded_len(plain.len(), true).ok_or(TargetError::Refused)?;
        let length = length.saturating_add(start.len());
        let mut text = Zeroizing::new(Vec::new());
        text.try_reserve_exact(length)
            .map_err(|_| TargetError::Refused)?;
        text.extend_from_slice(start);
        text.resize(length, 0);
        let place = text.get_mut(start.len()..).unwrap_or_default();
        BASE64_STANDARD
            .encode_slice(plain.as_slice(), place)
            .map_err(|_| TargetError::Refused)?;
        // The buffer stays in one place and is overwritten when the request is
        // gone.
        let value = HeaderValue::from_maybe_shared(Bytes::from_owner(text));
        let mut value = value.map_err(|_| TargetError::Refused)?;
        value.set_sensitive(true);
        Ok(value)
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

/// How the server wants to be told who is there.
#[derive(Debug)]
pub(super) enum Method {
    /// The name and the password as they are.
    Basic,
    /// A checksum that proves that the password is known.
    Digest(Digest),
}

impl Method {
    /// Chooses one of the methods that the server offers in an answer with the
    /// status 401. `None` if there is none that can be used.
    ///
    /// Through an encrypted connection to the right server the password is as
    /// safe as anything else, and Basic needs one request less. Through one that
    /// is not encrypted, everybody on the way could read it, so Digest is better
    /// there.
    pub(super) fn choose(headers: &HeaderMap, is_encrypted: bool) -> Option<Self> {
        let values = headers.get_all(WWW_AUTHENTICATE).iter();
        let challenges: Vec<_> = values
            .flat_map(|value| challenge::parse(&String::from_utf8_lossy(value.as_bytes())))
            .collect();
        let basic = || {
            let mut challenges = challenges.iter();
            challenges
                .any(|challenge| challenge.is("Basic"))
                .then_some(Self::Basic)
        };
        let digest = || Digest::best_of(&challenges).map(Self::Digest);
        if is_encrypted {
            basic().or_else(digest)
        } else {
            digest().or_else(basic)
        }
    }

    /// The header for one request.
    ///
    /// # Errors
    ///
    /// [`TargetError::Refused`] if there is no memory or no random number.
    pub(super) fn authorization(
        &self,
        login: &Login,
        method: &str,
        path: &str,
    ) -> Result<HeaderValue> {
        match self {
            Self::Basic => login.basic(),
            Self::Digest(digest) => digest.authorization(login, method, path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(user: &str, password: &str) -> Option<Login> {
        Login::new(user.to_owned(), SecretText::from(password.to_owned()))
    }

    /// The examples of RFC 7617, sections 2 and 2.1.
    #[test]
    fn basic() {
        for (user, password, expected) in [
            (
                "Aladdin",
                "open sesame",
                "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==",
            ),
            ("test", "123\u{A3}", "Basic dGVzdDoxMjPCow=="),
            ("", "", "Basic Og=="),
            ("a", "b:c", "Basic YTpiOmM="),
        ] {
            let header = login(user, password).unwrap().basic().unwrap();
            assert_eq!(header.to_str().unwrap(), expected);
            assert!(header.is_sensitive());
        }
    }

    #[test]
    fn what_a_server_could_not_understand() {
        assert!(login("a", "b").is_some());
        assert!(login("Jörg Müsli", "pä\"ss\\ wörd").is_some());
        for (user, password) in [("a:b", "c"), ("a\r\nX: y", "c"), ("a", "b\n"), ("a\0", "b")] {
            assert!(login(user, password).is_none(), "{user:?} {password:?}");
        }
    }

    #[test]
    fn debug_output_shows_nothing() {
        let login = login("somebody", "secret").unwrap();
        assert_eq!(format!("{login:?}"), "Login { .. }");
        let header = login.basic().unwrap();
        assert_eq!(format!("{header:?}"), "Sensitive");
    }

    fn choose(offers: &[&str], is_encrypted: bool) -> &'static str {
        let mut headers = HeaderMap::new();
        for offer in offers {
            headers.append(WWW_AUTHENTICATE, HeaderValue::from_str(offer).unwrap());
        }
        match Method::choose(&headers, is_encrypted) {
            Some(Method::Basic) => "basic",
            Some(Method::Digest(_)) => "digest",
            None => "none",
        }
    }

    #[test]
    fn the_method_depends_on_the_encryption() {
        let digest = "Digest realm=\"a\", nonce=\"b\", qop=\"auth\"";
        let other = "Digest realm=\"a\", nonce=\"b\", algorithm=NEW";
        for (offers, encrypted, plain) in [
            (&["Basic realm=\"a\"", digest] as &[_], "basic", "digest"),
            (&[digest, "Basic realm=\"a\""], "basic", "digest"),
            (&["basic"], "basic", "basic"),
            (&[digest], "digest", "digest"),
            (&["Negotiate, Basic realm=\"a, Digest\""], "basic", "basic"),
            (&["Negotiate", "NTLM", other], "none", "none"),
            (&[other, "Basic realm=\"a\""], "basic", "basic"),
            (&["Basicx realm=\"a\""], "none", "none"),
            (&[], "none", "none"),
        ] {
            assert_eq!(choose(offers, true), encrypted, "{offers:?}");
            assert_eq!(choose(offers, false), plain, "{offers:?}");
        }
    }
}
