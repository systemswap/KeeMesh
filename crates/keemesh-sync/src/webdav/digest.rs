//! Signing in without sending the password: the method Digest (RFC 7616).
//!
//! The server gives a text that it has just made up (the nonce), and the answer
//! is a checksum of it, of the password and of the request.

use hyper::header::HeaderValue;
use keemesh_core::model::Uuid;
use md5::Md5;
use sha2::Sha256;
use zeroize::Zeroizing;

use super::{
    challenge::{Challenge, quoted},
    login::Login,
};
use crate::target::{Result, TargetError};

/// What a server needs for a login with Digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Digest {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    /// The name of the method as the server writes it, if it does.
    algorithm: Option<String>,
    checksum: Checksum,
    /// Whether the checksum of the password is mixed with both random texts.
    is_session: bool,
    /// Whether the server knows the protection against repeating. Only very old
    /// ones do not (RFC 2069).
    has_quality: bool,
}

/// The better one is the greater one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Checksum {
    Md5,
    Sha256,
}

impl Digest {
    /// The best one that can be used of everything that the server offers.
    pub(super) fn best_of(challenges: &[Challenge]) -> Option<Self> {
        let digests = challenges.iter().filter_map(Self::read);
        // Of the same kind the first one counts, as the server prefers it.
        digests.reduce(|best, next| {
            if next.checksum > best.checksum {
                next
            } else {
                best
            }
        })
    }

    fn read(challenge: &Challenge) -> Option<Self> {
        if !challenge.is("Digest") {
            return None;
        }
        let algorithm = challenge.get("algorithm");
        let name = algorithm.unwrap_or("MD5").to_ascii_uppercase();
        let (name, is_session) = match name.strip_suffix("-SESS") {
            Some(name) => (name, true),
            None => (name.as_str(), false),
        };
        let checksum = match name {
            "MD5" => Checksum::Md5,
            "SHA-256" => Checksum::Sha256,
            _ => return None,
        };
        let has_quality = match challenge.get("qop") {
            Some(offered) => {
                let mut offered = offered.split(',').map(str::trim);
                if !offered.any(|it| it.eq_ignore_ascii_case("auth")) {
                    return None;
                }
                true
            }
            None => false,
        };
        // Every text goes back exactly as it came. If it had no valid characters,
        // that is not possible.
        let text = |name| {
            let value = challenge.get(name)?;
            (!value.contains(char::REPLACEMENT_CHARACTER)).then(|| value.to_owned())
        };
        Some(Self {
            realm: text("realm")?,
            nonce: text("nonce")?,
            opaque: match challenge.get("opaque") {
                Some(_) => Some(text("opaque")?),
                None => None,
            },
            algorithm: algorithm.map(str::to_owned),
            checksum,
            is_session,
            has_quality,
        })
    }

    /// The header for one request.
    ///
    /// # Errors
    ///
    /// [`TargetError::Refused`] if there are no random numbers.
    pub(super) fn authorization(
        &self,
        login: &Login,
        method: &str,
        path: &str,
    ) -> Result<HeaderValue> {
        let random = Uuid::new_random().map_err(|_| TargetError::Refused)?;
        let random: String = random
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.header(login, method, path, &random)
    }

    fn header(&self, login: &Login, method: &str, path: &str, random: &str) -> Result<HeaderValue> {
        // The nonce is used for one request only.
        const COUNT: &str = "00000001";
        let of = |parts: &[&str]| self.checksum.of(parts);

        let mut password = of(&[&login.user, &self.realm, login.password.expose()]);
        if self.is_session {
            password = of(&[&password, &self.nonce, random]);
        }
        let request = of(&[method, path]);
        let response = if self.has_quality {
            of(&[&password, &self.nonce, COUNT, random, "auth", &request])
        } else {
            of(&[&password, &self.nonce, &request])
        };

        let mut header = format!(
            "Digest username={}, realm={}, nonce={}, uri={}, response=\"{}\"",
            quoted(&login.user),
            quoted(&self.realm),
            quoted(&self.nonce),
            quoted(path),
            *response,
        );
        if let Some(algorithm) = &self.algorithm {
            header += &format!(", algorithm={algorithm}");
        }
        if self.has_quality {
            header += &format!(", qop=auth, nc={COUNT}");
        }
        if self.has_quality || self.is_session {
            header += &format!(", cnonce={}", quoted(random));
        }
        if let Some(opaque) = &self.opaque {
            header += &format!(", opaque={}", quoted(opaque));
        }
        let value = HeaderValue::from_bytes(header.as_bytes());
        let mut value = value.map_err(|_| TargetError::Refused)?;
        // With enough patience the password can be guessed from it.
        value.set_sensitive(true);
        Ok(value)
    }
}

impl Checksum {
    /// The checksum of all parts with colons between them, in hexadecimal digits.
    fn of(self, parts: &[&str]) -> Zeroizing<String> {
        match self {
            Self::Md5 => checksum::<Md5>(parts),
            Self::Sha256 => checksum::<Sha256>(parts),
        }
    }
}

/// The parts go into the computation one after another, so that the password is
/// not copied. Both methods overwrite their state in the end.
fn checksum<D: sha2::Digest>(parts: &[&str]) -> Zeroizing<String> {
    let mut hasher = D::new();
    for (number, part) in parts.iter().enumerate() {
        if number > 0 {
            hasher.update(b":");
        }
        hasher.update(part.as_bytes());
    }
    let digits = |byte: u8| [byte >> 4, byte & 0x0F];
    let result = hasher.finalize();
    // Longer than any of the results, so that the text never moves.
    let mut text = Zeroizing::new(String::with_capacity(128));
    let digits = result.iter().flat_map(|byte| digits(*byte));
    text.extend(digits.filter_map(|digit| char::from_digit(u32::from(digit), 16)));
    text
}

#[cfg(test)]
mod tests {
    use keemesh_core::secret::SecretText;

    use super::{super::challenge, *};

    fn login(user: &str, password: &str) -> Login {
        Login::new(user.to_owned(), SecretText::from(password.to_owned())).unwrap()
    }

    fn response(digest: &Digest, password: &str, random: &str) -> String {
        let login = login("Mufasa", password);
        let header = digest.header(&login, "GET", "/dir/index.html", random);
        let header = header.unwrap().to_str().unwrap().to_owned();
        let answer = challenge::parse(&header);
        assert!(answer[0].is("Digest"));
        assert_eq!(answer[0].get("username"), Some("Mufasa"));
        assert_eq!(answer[0].get("uri"), Some("/dir/index.html"));
        assert_eq!(answer[0].get("nonce"), Some(digest.nonce.as_str()));
        assert_eq!(answer[0].get("realm"), Some(digest.realm.as_str()));
        assert_eq!(answer[0].get("opaque"), digest.opaque.as_deref());
        assert_eq!(answer[0].get("algorithm"), digest.algorithm.as_deref());
        answer[0].get("response").unwrap().to_owned()
    }

    fn best_of(headers: &[&str]) -> Option<Digest> {
        let challenges: Vec<_> = headers.iter().flat_map(|it| challenge::parse(it)).collect();
        Digest::best_of(&challenges)
    }

    /// RFC 7616, section 3.9.1. The server offers both, and the better one is
    /// used.
    #[test]
    fn the_example_of_the_standard() {
        let offer = |algorithm| {
            format!(
                "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", \
                 algorithm={algorithm}, \
                 nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
                 opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
            )
        };
        let (sha, md5) = (offer("SHA-256"), offer("MD5"));
        let random = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        let better = "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1";
        for (offers, expected) in [
            (vec![&sha, &md5], better),
            (vec![&md5, &sha], better),
            (vec![&md5], "8ca523f5e9506fed4657c9700eebdbec"),
        ] {
            let offers: Vec<&str> = offers.into_iter().map(String::as_str).collect();
            let digest = best_of(&offers).unwrap();
            assert_eq!(response(&digest, "Circle of Life", random), expected);
        }
    }

    /// RFC 2617, section 3.5, and the example of RFC 2069 as corrected later, for
    /// servers without the parameters `algorithm` and `qop`.
    #[test]
    fn older_servers() {
        let offer = "Digest realm=\"testrealm@host.com\", \
                     nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", \
                     opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
        let digest = best_of(&[offer]).unwrap();
        assert_eq!(
            response(&digest, "CircleOfLife", "0a4f113b"),
            "1949323746fe6a43ef61f9606e7febea"
        );
        let digest = best_of(&[&format!("{offer}, qop=\"auth,auth-int\"")]).unwrap();
        assert_eq!(
            response(&digest, "Circle Of Life", "0a4f113b"),
            "6629fae49393a05397450978507c4ef1"
        );
    }

    /// Computed by hand: the checksum of the password goes into a second one.
    #[test]
    fn a_session() {
        let offer = "Digest realm=\"r\", nonce=\"n\", qop=\"auth\", algorithm=MD5-sess";
        let digest = best_of(&[offer]).unwrap();
        let of = |text: &str| checksum::<Md5>(&[text]).to_string();
        let inner = of(&format!("{}:n:x", of("Mufasa:r:p")));
        let expected = of(&format!(
            "{inner}:n:00000001:x:auth:{}",
            of("GET:/dir/index.html")
        ));
        assert_eq!(response(&digest, "p", "x"), expected);
    }

    #[test]
    fn what_cannot_be_used() {
        assert!(best_of(&["Digest realm=\"r\", nonce=\"n\""]).is_some());
        for offer in [
            "Basic realm=\"r\", nonce=\"n\"",
            "Digest realm=\"r\"",
            "Digest nonce=\"n\"",
            "Digest realm=\"r\", nonce=\"n\", algorithm=SHA-512-256",
            "Digest realm=\"r\", nonce=\"n\", qop=\"auth-int\"",
            "Digest realm=\"r\u{FFFD}\", nonce=\"n\"",
            "Digest realm=\"r\", nonce=\"n\", opaque=\"\u{FFFD}\"",
        ] {
            assert_eq!(best_of(&[offer]), None, "{offer}");
        }
    }

    /// Names are not limited to the letters of the old standard, and quotation
    /// marks in them must not end the text.
    #[test]
    fn names_with_special_characters() {
        let digest = best_of(&["Digest realm=\"a \\\"b\\\"\", nonce=\"n\""]).unwrap();
        let header = digest.header(&login("Jörg \"J\\\"", "p"), "GET", "/", "x");
        let header = header.unwrap();
        let header = String::from_utf8(header.as_bytes().to_vec()).unwrap();
        let answer = challenge::parse(&header);
        assert_eq!(answer[0].get("username"), Some("Jörg \"J\\\""));
        assert_eq!(answer[0].get("realm"), Some("a \"b\""));
    }

    #[test]
    fn every_request_has_another_random_text() {
        let digest = best_of(&["Digest realm=\"r\", nonce=\"n\", qop=\"auth\""]).unwrap();
        let random = || {
            let header = digest.authorization(&login("a", "b"), "GET", "/").unwrap();
            assert!(header.is_sensitive());
            let answer = challenge::parse(header.to_str().unwrap());
            answer[0].get("cnonce").unwrap().to_owned()
        };
        let one = random();
        assert_eq!(one.len(), 32);
        assert_ne!(one, random());
    }
}
