//! Time-based one-time codes (KDBX-15).
//!
//! A [`Setup`] is what a service hands out once: a key and how the codes are
//! made from it. [`Setup::codes`] computes the code for a time after RFC 4226
//! and RFC 6238. [`stored`] and the other functions for entries read and
//! write the fields in which the programs keep a setup.

mod address;
mod encoding;
mod fields;

use std::sync::Arc;

pub use fields::{Storage, Stored, agree, is_secret_field, is_setup_field, remove, store, stored};

use crate::{
    crypto::{CodeHash, code_hmac},
    error::{Error, Result},
    model::Time,
    secret::{SecretBytes, SecretText, SharedText},
    stack::leave_no_trace,
};

/// Digits of a code if nothing else is said.
pub const DEFAULT_DIGITS: u8 = 6;

/// Seconds for which a code is valid if nothing else is said.
pub const DEFAULT_PERIOD: u32 = 30;

/// Most digits of a code. The number behind a code has 31 bits, which is ten
/// digits.
pub const MAX_DIGITS: u8 = 10;

/// Longest time in seconds for which a code can be valid: a day.
pub const MAX_PERIOD: u32 = 86_400;

/// The characters of the codes of Steam. Characters that look alike are left
/// out.
const STEAM_ALPHABET: &[u8; 26] = b"23456789BCDFGHJKMNPQRTVWXY";

/// Characters of a code of Steam.
const STEAM_LENGTH: usize = 5;

/// The hash function behind a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Algorithm {
    /// HMAC-SHA-1, which nearly all services use.
    #[default]
    Sha1,
    /// HMAC-SHA-256.
    Sha256,
    /// HMAC-SHA-512.
    Sha512,
}

/// What a code looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeForm {
    /// A number with this many digits, from 1 to [`MAX_DIGITS`].
    Digits(u8),
    /// Five letters and digits, as Steam shows them.
    Steam,
}

impl Default for CodeForm {
    fn default() -> Self {
        Self::Digits(DEFAULT_DIGITS)
    }
}

/// How the one-time codes of an account are made.
///
/// Every setup gives codes: values out of range are refused when it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    secret: Arc<SecretBytes>,
    algorithm: Algorithm,
    form: CodeForm,
    period: u32,
    issuer: SharedText,
    account: SharedText,
    /// Parameters of the address that this program does not know, as they
    /// were written there. They are kept (KDBX-05).
    other: SharedText,
}

/// The codes around a point in time.
#[derive(Debug, PartialEq, Eq)]
pub struct Codes {
    /// The code that is valid now.
    pub current: SecretText,
    /// The code that follows.
    pub next: SecretText,
    /// Seconds until the next code, at least one.
    pub seconds_left: u32,
}

/// Why the setup of a one-time code cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SetupProblem {
    /// The text is not an address for one-time codes.
    NotAnAddress,
    /// The codes depend on a counter and not on the time.
    CounterBased,
    /// The address is for a kind of codes this program does not know.
    UnknownType,
    /// There is no key.
    NoSecret,
    /// The key is not written correctly.
    Secret,
    /// This program does not know the hash function.
    Algorithm,
    /// The number of digits cannot be read or is out of range.
    Digits,
    /// The time for which a code is valid cannot be read or is out of range.
    Period,
    /// This program does not know the form of the codes.
    Form,
}

impl SetupProblem {
    /// See [`Error::code`].
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::NotAnAddress => "one-time-code-not-an-address",
            Self::CounterBased => "one-time-code-counter-based",
            Self::UnknownType => "one-time-code-unknown-type",
            Self::NoSecret => "one-time-code-no-secret",
            Self::Secret => "one-time-code-secret",
            Self::Algorithm => "one-time-code-algorithm",
            Self::Digits => "one-time-code-digits",
            Self::Period => "one-time-code-period",
            Self::Form => "one-time-code-form",
        }
    }
}

/// The error for a problem.
fn unusable<T>(problem: SetupProblem) -> Result<T> {
    Err(Error::OneTimeCode(problem))
}

impl Setup {
    /// A setup with these values.
    ///
    /// # Errors
    ///
    /// [`Error::OneTimeCode`] if there is no key, if the digits or the period
    /// are out of range, or if codes of Steam are to be made with another
    /// hash function than SHA-1, which Steam does not do.
    pub fn new(
        secret: SecretBytes,
        algorithm: Algorithm,
        form: CodeForm,
        period: u32,
    ) -> Result<Self> {
        if secret.is_empty() {
            return unusable(SetupProblem::NoSecret);
        }
        let setup = Self {
            secret: Arc::new(secret),
            algorithm,
            form,
            period,
            issuer: SharedText::new(),
            account: SharedText::new(),
            other: SharedText::new(),
        };
        setup.with_codes(algorithm, form, period)
    }

    /// The same key and names, but other codes.
    ///
    /// # Errors
    ///
    /// [`Error::OneTimeCode`] as for [`Setup::new`].
    pub fn with_codes(self, algorithm: Algorithm, form: CodeForm, period: u32) -> Result<Self> {
        match form {
            CodeForm::Digits(digits) if !(1..=MAX_DIGITS).contains(&digits) => {
                return unusable(SetupProblem::Digits);
            }
            CodeForm::Steam if algorithm != Algorithm::Sha1 => {
                return unusable(SetupProblem::Algorithm);
            }
            CodeForm::Digits(_) | CodeForm::Steam => {}
        }
        if !(1..=MAX_PERIOD).contains(&period) {
            return unusable(SetupProblem::Period);
        }
        Ok(Self {
            algorithm,
            form,
            period,
            ..self
        })
    }

    /// The setup for a key that a service shows as text, with the usual
    /// values for everything else. The key is Base32; spaces, small letters
    /// and a missing padding do not matter.
    ///
    /// # Errors
    ///
    /// [`Error::OneTimeCode`] if there is no key or it is not Base32.
    pub fn from_key(key: &str) -> Result<Self> {
        let secret = encoding::from_base32(key)?;
        Self::new(secret, Algorithm::Sha1, CodeForm::default(), DEFAULT_PERIOD)
    }

    /// The same setup for an account with this name at this service.
    #[must_use]
    pub fn with_name(self, issuer: SharedText, account: SharedText) -> Self {
        Self {
            issuer,
            account,
            ..self
        }
    }

    /// The key.
    #[must_use]
    pub fn secret(&self) -> &SecretBytes {
        &self.secret
    }

    /// The key in the form in which services show it.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub fn secret_as_text(&self) -> Result<SecretText> {
        encoding::to_base32(self.secret.expose())
    }

    /// The hash function.
    #[must_use]
    pub fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    /// What the codes look like.
    #[must_use]
    pub fn form(&self) -> CodeForm {
        self.form
    }

    /// Seconds for which a code is valid.
    #[must_use]
    pub fn period(&self) -> u32 {
        self.period
    }

    /// The service. Empty if the setup does not say it.
    #[must_use]
    pub fn issuer(&self) -> &SharedText {
        &self.issuer
    }

    /// The account at the service. Empty if the setup does not say it.
    #[must_use]
    pub fn account(&self) -> &SharedText {
        &self.account
    }

    /// Whether both setups give the same codes. Names do not matter for that.
    #[must_use]
    pub fn gives_same_codes_as(&self, other: &Self) -> bool {
        self.secret == other.secret
            && self.algorithm == other.algorithm
            && self.form == other.form
            && self.period == other.period
    }

    /// The code for a time and the one after it.
    ///
    /// A device whose clock is wrong gets a wrong code, but never an error:
    /// also times before 1970 have one, although no service uses it.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub fn codes(&self, time: Time) -> Result<Codes> {
        let period = i64::from(self.period);
        // Only for times so far back that no calendar reaches them.
        let seconds = time.to_unix().unwrap_or(i64::MIN);
        let counter = seconds.div_euclid(period);
        let left = period - seconds.rem_euclid(period);
        leave_no_trace(|| {
            Ok(Codes {
                current: self.code(counter.cast_unsigned())?,
                next: self.code(counter.wrapping_add(1).cast_unsigned())?,
                seconds_left: u32::try_from(left).unwrap_or(self.period),
            })
        })
    }

    /// The code for a counter (RFC 4226, section 5.3).
    fn code(&self, counter: u64) -> Result<SecretText> {
        let hash = match self.algorithm {
            Algorithm::Sha1 => CodeHash::Sha1,
            Algorithm::Sha256 => CodeHash::Sha256,
            Algorithm::Sha512 => CodeHash::Sha512,
        };
        let tag = code_hmac(hash, self.secret.expose(), &counter.to_be_bytes())?;
        // The last four bits say where in the first 19 bytes the number
        // stands. All three hash functions give at least 20 bytes.
        let start = usize::from(tag.expose().last().copied().unwrap_or(0) & 0x0F);
        let bytes = tag.expose().get(start..).and_then(<[u8]>::first_chunk);
        let mut value = u32::from_be_bytes(bytes.copied().unwrap_or_default()) & 0x7FFF_FFFF;

        let mut code = SecretBytes::new();
        match self.form {
            CodeForm::Digits(digits) => {
                code.extend_with_zeros(digits.into())?;
                for place in code.expose_mut().iter_mut().rev() {
                    *place = b'0' + u8::try_from(value % 10).unwrap_or(0);
                    value /= 10;
                }
            }
            CodeForm::Steam => {
                code.extend_with_zeros(STEAM_LENGTH)?;
                for place in code.expose_mut() {
                    let index = usize::try_from(value % 26).unwrap_or(0);
                    *place = STEAM_ALPHABET.get(index).copied().unwrap_or_default();
                    value /= 26;
                }
            }
        }
        Ok(SecretText::from_utf8(code).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;
