//! Signing in (NET-24).

use core::fmt;

use keemesh_core::secret::SecretText;

/// The name and the password with which somebody signs in to a server. `Debug`
/// shows neither.
///
/// The password itself never goes to the server, only a proof that it is known.
/// Whoever gets hold of that proof can try passwords with it, so a long random
/// one is worth it (NET-22).
pub struct Login {
    pub(super) user: String,
    /// The domain of the user. Empty for the users of the server itself.
    pub(super) domain: String,
    pub(super) password: SecretText,
}

impl Login {
    /// `user` can have the domain in front of it, as in `DOMAIN\name`.
    ///
    /// Returns `None` if there is no name, or if it has a control character.
    /// Without a name a server would let in a stranger or nobody.
    #[must_use]
    pub fn new(user: &str, password: SecretText) -> Option<Self> {
        let (domain, user) = user.split_once('\\').unwrap_or(("", user));
        let is_right = |text: &str| !text.contains('\\') && !text.chars().any(char::is_control);
        let is_right = !user.trim().is_empty() && is_right(user) && is_right(domain);
        is_right.then(|| Self {
            user: user.to_owned(),
            domain: domain.to_owned(),
            password,
        })
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(user: &str) -> Option<(String, String)> {
        let login = Login::new(user, "secret".to_owned().into())?;
        Some((login.domain, login.user))
    }

    #[test]
    fn names_with_and_without_a_domain() {
        for (user, domain, name) in [
            ("somebody", "", "somebody"),
            ("HOME\\somebody", "HOME", "somebody"),
            ("somebody@example.org", "", "somebody@example.org"),
            ("Jürgen M.", "", "Jürgen M."),
            ("\\somebody", "", "somebody"),
        ] {
            assert_eq!(read(user), Some((domain.to_owned(), name.to_owned())));
        }
        for user in ["", " ", "HOME\\", "HOME\\ ", "a\\b\\c", "a\nb", "a\\b\0"] {
            assert_eq!(read(user), None, "{user:?}");
        }
    }

    #[test]
    fn debug_output_shows_nothing() {
        let login = Login::new("HOME\\somebody", "secret".to_owned().into()).unwrap();
        assert_eq!(format!("{login:?}"), "Login { .. }");
    }
}
