//! The text forms of a setup: the address that services show as a QR code,
//! and the list of values that some programs keep in its place.
//!
//! The address is described by the "Key Uri Format" of the first
//! authenticator that used it:
//! `otpauth://totp/Issuer:Account?secret=…&issuer=…`. It is no strict
//! standard, so reading forgives what does not change the codes and refuses
//! everything whose meaning is not certain: a wrong code is worse than none,
//! because it looks like a mistake of the service.

use super::{
    Algorithm, CodeForm, DEFAULT_DIGITS, DEFAULT_PERIOD, STEAM_LENGTH, Setup, SetupProblem,
    encoding::{append_percent, from_base32, from_percent, to_base32},
    unusable,
};
use crate::{
    error::Result,
    secret::{SecretBytes, SecretText, SharedText},
};

const SCHEME: &str = "otpauth://";

/// The names in an address that mean something to this program.
const ADDRESS_NAMES: [&str; 6] = [
    "secret",
    "issuer",
    "algorithm",
    "digits",
    "period",
    "encoder",
];

/// The names in a list of values that mean something to this program.
const LIST_NAMES: [&str; 6] = ["key", "otpHashMode", "size", "step", "type", "encoding"];

impl Setup {
    /// Reads an address that starts with `otpauth://totp/`, as services show
    /// it as text or as a QR code.
    ///
    /// Upper and lower case do not matter except in names. Of a parameter
    /// that occurs several times the first one counts, an empty one counts as
    /// absent. Unknown parameters are kept and written again.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OneTimeCode`] if the text is no such address, if the
    /// codes depend on a counter, or if one of the values cannot be read, is
    /// out of range or unknown.
    pub fn from_address(text: &str) -> Result<Self> {
        let Some(rest) = without_scheme(text) else {
            return unusable(SetupProblem::NotAnAddress);
        };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (kind, label) = path.split_once('/').unwrap_or((path, ""));
        if kind.eq_ignore_ascii_case("hotp") {
            return unusable(SetupProblem::CounterBased);
        }
        if !kind.eq_ignore_ascii_case("totp") {
            return unusable(SetupProblem::UnknownType);
        }

        let (values, other) = parameters(query, ADDRESS_NAMES)?;
        let [secret, issuer, algorithm, digits, period, encoder] = values;
        let form = if encoder.is_empty() {
            digits_from(digits.expose())?
        } else if encoder.expose().eq_ignore_ascii_case("steam") {
            CodeForm::Steam
        } else {
            return unusable(SetupProblem::Form);
        };
        let setup = Self::new(
            from_base32(secret.expose())?,
            algorithm_from(&algorithm)?,
            form,
            period_from(period.expose())?,
        )?;

        let label = from_percent(label, false)?;
        let (issuer, account) = names(issuer.expose(), label.expose());
        Ok(Self {
            issuer: SharedText::copy_of(issuer)?,
            account: SharedText::copy_of(account)?,
            other: other.into(),
            ..setup
        })
    }

    /// The address for this setup.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn to_address(&self) -> Result<SecretText> {
        let mut address = SecretBytes::new();
        address.extend(SCHEME.as_bytes())?;
        address.extend(b"totp/")?;
        if !self.issuer.is_empty() {
            append_percent(&mut address, self.issuer.expose())?;
            address.extend(b":")?;
        }
        append_percent(&mut address, self.account.expose())?;
        address.extend(b"?secret=")?;
        address.extend(to_base32(self.secret.expose())?.expose().as_bytes())?;
        let digits = match self.form {
            CodeForm::Digits(digits) => usize::from(digits),
            CodeForm::Steam => STEAM_LENGTH,
        };
        let numbers = format!("&period={}&digits={digits}", self.period);
        address.extend(numbers.as_bytes())?;
        if !self.issuer.is_empty() {
            address.extend(b"&issuer=")?;
            append_percent(&mut address, self.issuer.expose())?;
        }
        let last: &[u8] = match (self.form, self.algorithm) {
            (CodeForm::Steam, _) => b"&encoder=steam",
            (_, Algorithm::Sha1) => b"",
            (_, Algorithm::Sha256) => b"&algorithm=SHA256",
            (_, Algorithm::Sha512) => b"&algorithm=SHA512",
        };
        address.extend(last)?;
        self.append_other(&mut address, ADDRESS_NAMES)?;
        Ok(SecretText::from_utf8(address).unwrap_or_default())
    }

    /// Reads the list of values that some programs keep where others keep the
    /// address, for example `key=…&size=8`.
    pub(super) fn from_list(text: &str) -> Result<Self> {
        let (values, other) = parameters(text.trim(), LIST_NAMES)?;
        let [key, algorithm, digits, period, kind, encoding] = values;
        let kind = kind.expose();
        let form = if kind.is_empty() || kind.eq_ignore_ascii_case("totp") {
            digits_from(digits.expose())?
        } else if kind.eq_ignore_ascii_case("steam") {
            CodeForm::Steam
        } else if kind.eq_ignore_ascii_case("hotp") {
            return unusable(SetupProblem::CounterBased);
        } else {
            return unusable(SetupProblem::UnknownType);
        };
        let encoding = encoding.expose();
        if !encoding.is_empty() && !encoding.eq_ignore_ascii_case("base32") {
            return unusable(SetupProblem::Secret);
        }
        let setup = Self::new(
            from_base32(key.expose())?,
            algorithm_from(&algorithm)?,
            form,
            period_from(period.expose())?,
        )?;
        Ok(Self {
            other: other.into(),
            ..setup
        })
    }

    /// The list of values for this setup, or `None` for the codes of Steam,
    /// for which there is no agreed spelling.
    pub(super) fn to_list(&self) -> Result<Option<SecretText>> {
        let CodeForm::Digits(digits) = self.form else {
            return Ok(None);
        };
        let mut list = SecretBytes::new();
        list.extend(b"key=")?;
        list.extend(to_base32(self.secret.expose())?.expose().as_bytes())?;
        let algorithm = match self.algorithm {
            Algorithm::Sha1 => "Sha1",
            Algorithm::Sha256 => "Sha256",
            Algorithm::Sha512 => "Sha512",
        };
        let numbers = format!(
            "&step={}&size={digits}&otpHashMode={algorithm}",
            self.period
        );
        list.extend(numbers.as_bytes())?;
        self.append_other(&mut list, LIST_NAMES)?;
        Ok(SecretText::from_utf8(list))
    }

    /// Adds the unknown parameters, except those that would mean something in
    /// the form that is written.
    ///
    /// A setup that was read from a list can carry `algorithm=SHA512`, which
    /// says nothing there. In an address it would make every reader compute
    /// other codes, because the usual hash function is not written.
    fn append_other<const N: usize>(&self, text: &mut SecretBytes, known: [&str; N]) -> Result<()> {
        let (_, other) = parameters(self.other.expose(), known)?;
        if !other.is_empty() {
            text.extend(b"&")?;
            text.extend(other.expose().as_bytes())?;
        }
        Ok(())
    }
}

/// What follows the scheme of an address, or `None` if the text is none.
fn without_scheme(text: &str) -> Option<&str> {
    let (scheme, rest) = text.trim().split_at_checked(SCHEME.len())?;
    scheme.eq_ignore_ascii_case(SCHEME).then_some(rest)
}

/// Whether a text is a list of values and not an address. An address can have
/// an unknown parameter with the name `key`, which is not its key.
pub(super) fn is_list(text: &str) -> bool {
    let mut names = text.trim().split('&');
    let has_key = names.any(
        |item| matches!(item.split_once('='), Some((name, _)) if name.eq_ignore_ascii_case("key")),
    );
    has_key && without_scheme(text).is_none()
}

/// Takes parameters apart: the first value for each known name that is not
/// empty, and everything unknown as it stands.
fn parameters<const N: usize>(
    query: &str,
    known: [&str; N],
) -> Result<([SecretText; N], SecretText)> {
    let mut values = [const { None::<SecretText> }; N];
    let mut other = SecretBytes::new();
    for item in query.split('&').filter(|item| !item.is_empty()) {
        let (name, value) = item.split_once('=').unwrap_or((item, ""));
        let name = from_percent(name, true)?;
        let mut known = known.iter().zip(&mut values);
        let place = known.find(|(known, _)| name.expose().eq_ignore_ascii_case(known));
        if let Some((_, place)) = place {
            if place.is_none() {
                let value = from_percent(value, true)?;
                *place = Some(value).filter(|value| !value.expose().trim().is_empty());
            }
        } else {
            if !other.is_empty() {
                other.extend(b"&")?;
            }
            other.extend(item.as_bytes())?;
        }
    }
    let other = SecretText::from_utf8(other).unwrap_or_default();
    Ok((values.map(Option::unwrap_or_default), other))
}

/// The service and the account from the parameter for the service and the
/// name in front of the parameters.
///
/// The name can begin with the service and a colon. If the parameter says
/// something else, the name stays complete, so nothing in it gets lost.
fn names<'a>(issuer: &'a str, label: &'a str) -> (&'a str, &'a str) {
    let (issuer, label) = (issuer.trim(), label.trim());
    let (issuer, account) = if issuer.is_empty() {
        label.split_once(':').unwrap_or(("", label))
    } else {
        let account = label.strip_prefix(issuer);
        let account = account.and_then(|rest| rest.trim_start().strip_prefix(':'));
        (issuer, account.unwrap_or(label))
    };
    (issuer.trim_end(), account.trim_start())
}

/// The hash function with this name, in any of the usual spellings, for
/// example `SHA256`, `sha-256` and `HmacSHA256`.
fn algorithm_from(name: &SecretText) -> Result<Algorithm> {
    // One character more than the longest spelling, whatever a file has here.
    let characters = name.expose().trim().chars();
    let characters = characters.filter(|c| !matches!(c, '-' | '_'));
    let mut plain: String = characters.take("HMACSHA256".len() + 1).collect();
    plain.make_ascii_uppercase();
    match plain.strip_prefix("HMAC").unwrap_or(&plain) {
        "" | "SHA1" => Ok(Algorithm::Sha1),
        "SHA256" => Ok(Algorithm::Sha256),
        "SHA512" => Ok(Algorithm::Sha512),
        _ => unusable(SetupProblem::Algorithm),
    }
}

/// The number of digits, whose range [`Setup::new`] checks.
pub(super) fn digits_from(text: &str) -> Result<CodeForm> {
    let digits = number(text, DEFAULT_DIGITS.into());
    match digits.and_then(|digits| u8::try_from(digits).ok()) {
        Some(digits) => Ok(CodeForm::Digits(digits)),
        None => unusable(SetupProblem::Digits),
    }
}

/// The time for which a code is valid. [`Setup::new`] checks the range.
pub(super) fn period_from(text: &str) -> Result<u32> {
    number(text, DEFAULT_PERIOD).map_or_else(|| unusable(SetupProblem::Period), Ok)
}

/// A number, or the default if there is none.
fn number(text: &str, default: u32) -> Option<u32> {
    match text.trim() {
        "" => Some(default),
        text => text.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    const KEY: &str = "JBSWY3DPEHPK3PXP";

    fn problem(text: &str) -> SetupProblem {
        match Setup::from_address(text) {
            Err(Error::OneTimeCode(problem)) => problem,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn read(parameters: &str) -> Setup {
        Setup::from_address(&format!("otpauth://totp/x?secret={KEY}{parameters}")).unwrap()
    }

    #[test]
    fn a_plain_address() {
        let text = "otpauth://totp/Example%20Shop:anna%40example.org\
                    ?secret=JBSWY3DPEHPK3PXP&issuer=Example%20Shop";
        let setup = Setup::from_address(text).unwrap();
        assert_eq!(setup.secret().expose(), b"Hello!\xDE\xAD\xBE\xEF");
        assert_eq!(setup.algorithm(), Algorithm::Sha1);
        assert_eq!(setup.form(), CodeForm::Digits(6));
        assert_eq!(setup.period(), 30);
        assert_eq!(setup.issuer().expose(), "Example Shop");
        assert_eq!(setup.account().expose(), "anna@example.org");
        assert_eq!(
            setup.to_address().unwrap().expose(),
            "otpauth://totp/Example%20Shop:anna%40example.org\
             ?secret=JBSWY3DPEHPK3PXP&period=30&digits=6&issuer=Example%20Shop"
        );
    }

    #[test]
    fn all_values_survive_writing_and_reading() {
        for form in (1..=10).map(CodeForm::Digits).chain([CodeForm::Steam]) {
            for algorithm in [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512] {
                for period in [1, 30, 86_400] {
                    let secret = SecretBytes::copy_of(b"\0\x01\xFFsecret").unwrap();
                    let Ok(setup) = Setup::new(secret, algorithm, form, period) else {
                        assert_eq!(form, CodeForm::Steam);
                        continue;
                    };
                    let setup = setup.with_name("Ä & B: C".into(), "a+b c=1?".into());
                    let address = setup.to_address().unwrap();
                    assert_eq!(Setup::from_address(address.expose()).unwrap(), setup);
                    if let Some(list) = setup.to_list().unwrap() {
                        assert!(is_list(list.expose()));
                        let read = Setup::from_list(list.expose()).unwrap();
                        assert!(read.gives_same_codes_as(&setup));
                    }
                }
            }
        }
    }

    #[test]
    fn upper_and_lower_case_do_not_matter() {
        let text =
            " OTPAUTH://ToTp/X:y?SECRET=jbswy3dpehpk3pxp&Digits=8&PERIOD=60&Algorithm=sha256\n";
        let setup = Setup::from_address(text).unwrap();
        assert_eq!(setup.form(), CodeForm::Digits(8));
        assert_eq!(setup.period(), 60);
        assert_eq!(setup.algorithm(), Algorithm::Sha256);
        assert_eq!(setup.issuer().expose(), "X");
        assert_eq!(setup.account().expose(), "y");
        assert_eq!(read("&encoder=Steam&digits=5").form(), CodeForm::Steam);
        for (name, algorithm) in [
            ("SHA1", Algorithm::Sha1),
            ("sha-1", Algorithm::Sha1),
            ("HmacSHA512", Algorithm::Sha512),
            ("HMAC-SHA-256", Algorithm::Sha256),
            ("", Algorithm::Sha1),
        ] {
            assert_eq!(read(&format!("&algorithm={name}")).algorithm(), algorithm);
        }
    }

    #[test]
    fn keys_with_spaces_and_padding() {
        for key in [
            "JBSW+Y3DP+EHPK+3PXP",
            "JBSW%20Y3DP%20EHPK%203PXP",
            "jbsw-y3dp-ehpk-3pxp",
            "JBSWY3DPEHPK3PXP%3D%3D",
            "JBSWY3DPEHPK3PXP==",
            "JBSW Y3DP EHPK 3PXP",
        ] {
            let setup = Setup::from_address(&format!("otpauth://totp/x?secret={key}"));
            assert_eq!(setup.unwrap().secret().expose(), b"Hello!\xDE\xAD\xBE\xEF");
        }
    }

    #[test]
    fn names_of_all_kinds() {
        for (label, issuer, names) in [
            ("anna", "", ("", "anna")),
            ("", "", ("", "")),
            ("Shop:anna", "", ("Shop", "anna")),
            ("Shop%3A%20anna", "", ("Shop", "anna")),
            ("Shop:anna", "Shop", ("Shop", "anna")),
            ("anna", "Shop", ("Shop", "anna")),
            ("a+b@example.org", "My+Shop", ("My Shop", "a+b@example.org")),
            // The name is kept if it says something else than the parameter.
            ("Shop:anna", "Other", ("Other", "Shop:anna")),
            ("A%3AB:anna", "A%3AB", ("A:B", "anna")),
            ("100%", "50%25", ("50%", "100%")),
            ("J%FCrgen", "", ("", "J\u{FFFD}rgen")),
            ("a#b/c", "", ("", "a#b/c")),
        ] {
            let text = format!("otpauth://totp/{label}?issuer={issuer}&secret={KEY}");
            let setup = Setup::from_address(&text).unwrap();
            let read = (setup.issuer().expose(), setup.account().expose());
            assert_eq!(read, names, "{label}, {issuer}");
            let again = setup.to_address().unwrap();
            assert_eq!(
                Setup::from_address(again.expose()).unwrap(),
                setup,
                "{label}"
            );
        }
    }

    #[test]
    fn repeated_and_unknown_parameters() {
        let setup = read("&digits=&digits=8&digits=7&&image=a%2Bb&secret=AAAA&lock&%FF=1&x=");
        assert_eq!(setup.form(), CodeForm::Digits(8));
        assert_eq!(setup.secret().expose(), b"Hello!\xDE\xAD\xBE\xEF");
        let address = setup.to_address().unwrap();
        let end = "&period=30&digits=8&image=a%2Bb&lock&%FF=1&x=";
        assert!(address.expose().ends_with(end), "{}", address.expose());
        assert_eq!(Setup::from_address(address.expose()).unwrap(), setup);
    }

    /// What means nothing in one form can mean something in the other. The
    /// codes stay the same on the way from one to the other.
    #[test]
    fn unknown_parameters_get_no_meaning_in_another_form() {
        let list = "key=JBSWY3DPEHPK3PXP&note=1&algorithm=SHA512&encoder=steam&digits=8\
                    &%61lgorithm=MD5&issuer=x";
        let setup = Setup::from_list(list).unwrap();
        assert_eq!(setup.algorithm(), Algorithm::Sha1);
        let address = setup.to_address().unwrap();
        assert!(address.expose().ends_with("&period=30&digits=6&note=1"));
        let again = Setup::from_address(address.expose()).unwrap();
        assert!(again.gives_same_codes_as(&setup));
        let own = setup.to_list().unwrap().unwrap();
        assert!(
            own.expose()
                .contains("&note=1&algorithm=SHA512&encoder=steam")
        );

        let setup = read("&type=hotp&encoding=hex&key=GEZDGNBV&note=1");
        let list = setup.to_list().unwrap().unwrap();
        assert!(list.expose().ends_with("&otpHashMode=Sha1&note=1"));
        let again = Setup::from_list(list.expose()).unwrap();
        assert!(again.gives_same_codes_as(&setup));
    }

    #[test]
    fn what_cannot_be_used_says_why() {
        for (text, expected) in [
            ("", SetupProblem::NotAnAddress),
            (KEY, SetupProblem::NotAnAddress),
            (
                "https://example.org/?secret=AAAA",
                SetupProblem::NotAnAddress,
            ),
            ("otpauth:/totp/x?secret=AAAA", SetupProblem::NotAnAddress),
            (
                "otpauth://hotp/x?secret=AAAA&counter=1",
                SetupProblem::CounterBased,
            ),
            ("otpauth://yaotp/x?secret=AAAA", SetupProblem::UnknownType),
            ("otpauth://", SetupProblem::UnknownType),
            ("otpauth://totp", SetupProblem::NoSecret),
            ("otpauth://totp/x?digits=6", SetupProblem::NoSecret),
            ("otpauth://totp/x?secret=", SetupProblem::NoSecret),
            ("otpauth://totp/x?secret=A", SetupProblem::NoSecret),
            ("otpauth://totp/x?secret=A1AA", SetupProblem::Secret),
            ("otpauth://totp/x?secret=AAAA%FF", SetupProblem::Secret),
            (
                "otpauth://totp/x?secret=AAAA&digits=0",
                SetupProblem::Digits,
            ),
            (
                "otpauth://totp/x?secret=AAAA&digits=11",
                SetupProblem::Digits,
            ),
            (
                "otpauth://totp/x?secret=AAAA&digits=262",
                SetupProblem::Digits,
            ),
            (
                "otpauth://totp/x?secret=AAAA&digits=six",
                SetupProblem::Digits,
            ),
            (
                "otpauth://totp/x?secret=AAAA&digits=-6",
                SetupProblem::Digits,
            ),
            (
                "otpauth://totp/x?secret=AAAA&period=0",
                SetupProblem::Period,
            ),
            (
                "otpauth://totp/x?secret=AAAA&period=86401",
                SetupProblem::Period,
            ),
            (
                "otpauth://totp/x?secret=AAAA&period=30.5",
                SetupProblem::Period,
            ),
            (
                "otpauth://totp/x?secret=AAAA&algorithm=MD5",
                SetupProblem::Algorithm,
            ),
            (
                "otpauth://totp/x?secret=AAAA&algorithm=SHA224",
                SetupProblem::Algorithm,
            ),
            (
                "otpauth://totp/x?secret=AAAA&encoder=other",
                SetupProblem::Form,
            ),
            (
                "otpauth://totp/x?secret=AAAA&encoder=steam&algorithm=SHA256",
                SetupProblem::Algorithm,
            ),
        ] {
            assert_eq!(problem(text), expected, "{text}");
        }
        // Not at a boundary between characters.
        assert_eq!(problem("otpauth:/é/"), SetupProblem::NotAnAddress);
    }

    #[test]
    fn lists_of_values() {
        let read = |text: &str| Setup::from_list(text);
        let setup = read("key=jbswy3dpehpk3pxp&size=8&step=60&otpHashMode=Sha512&note=1").unwrap();
        assert_eq!(setup.form(), CodeForm::Digits(8));
        assert_eq!(setup.period(), 60);
        assert_eq!(setup.algorithm(), Algorithm::Sha512);
        assert_eq!(
            setup.to_list().unwrap().unwrap().expose(),
            "key=JBSWY3DPEHPK3PXP&step=60&size=8&otpHashMode=Sha512&note=1"
        );
        let plain = read("key=JBSWY3DP").unwrap();
        assert_eq!(plain.form(), CodeForm::Digits(6));
        assert_eq!(plain.period(), 30);
        let steam = read("type=Steam&key=JBSWY3DP").unwrap();
        assert_eq!(steam.form(), CodeForm::Steam);
        assert_eq!(steam.to_list().unwrap(), None);
        for (text, expected) in [
            ("size=6", SetupProblem::NoSecret),
            ("key=JBSWY3DP&type=hotp", SetupProblem::CounterBased),
            ("key=JBSWY3DP&type=other", SetupProblem::UnknownType),
            ("key=JBSWY3DP&encoding=hex", SetupProblem::Secret),
            ("key=JBSWY3DP&size=12", SetupProblem::Digits),
        ] {
            assert_eq!(read(text), unusable(expected), "{text}");
        }
        assert!(is_list("size=6&KEY=x"));
        for text in [
            "otpauth://totp/x?key=1",
            "otpauth://totp/x?secret=JBSWY3DP&key=GEZDGNBV",
            " OTPAUTH://totp/x?secret=JBSWY3DP&key=GEZDGNBV",
            "monkey=1",
            "key",
            "",
        ] {
            assert!(!is_list(text), "{text}");
        }
    }
}
