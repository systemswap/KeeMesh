//! The fields of an entry that hold a setup.
//!
//! Three families of fields are in use. The original has fields of its own
//! that start with `TimeOtp-`. Many other programs keep an address in the
//! field `otp`. The third one, `TOTP Seed` with `TOTP Settings`, is older.
//! An entry can carry several of them, and they can disagree when a program
//! has changed only the ones it knows.

use super::{
    Algorithm, CodeForm, DEFAULT_DIGITS, DEFAULT_PERIOD, Setup, SetupProblem,
    address::{digits_from, is_list, period_from},
    encoding::{from_base32, from_base64, from_hex, to_base32, to_base64, to_hex},
    unusable,
};
use crate::{
    error::{Error, Result},
    model::{EntryVersion, field_name},
    secret::{SecretBytes, SecretText, SharedText},
};

/// The field with an address.
const ADDRESS: &str = "otp";

const SEED: &str = "TOTP Seed";
const SETTINGS: &str = "TOTP Settings";

const LENGTH: &str = "TimeOtp-Length";
const PERIOD: &str = "TimeOtp-Period";
const ALGORITHM: &str = "TimeOtp-Algorithm";

/// Most digits that the original shows.
const MAX_ORIGINAL_DIGITS: u8 = 8;

/// All fields that a setup can use, in the order in which they are read.
const ALL: [&str; 10] = [
    SecretField::Text.name(),
    SecretField::Hex.name(),
    SecretField::Base32.name(),
    SecretField::Base64.name(),
    LENGTH,
    PERIOD,
    ALGORITHM,
    ADDRESS,
    SEED,
    SETTINGS,
];

/// The spellings of the key that the original knows. Each has its own field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecretField {
    Text,
    Hex,
    Base32,
    Base64,
}

impl SecretField {
    /// In the order in which the original looks for them.
    const ALL: [Self; 4] = [Self::Text, Self::Hex, Self::Base32, Self::Base64];

    const fn name(self) -> &'static str {
        match self {
            Self::Text => "TimeOtp-Secret",
            Self::Hex => "TimeOtp-Secret-Hex",
            Self::Base32 => "TimeOtp-Secret-Base32",
            Self::Base64 => "TimeOtp-Secret-Base64",
        }
    }

    fn read(self, text: &str) -> Result<SecretBytes> {
        match self {
            Self::Text => SecretBytes::copy_of(text.as_bytes()),
            Self::Hex => from_hex(text),
            Self::Base32 => from_base32(text),
            Self::Base64 => from_base64(text),
        }
    }

    /// The text for a key, or `None` if this field cannot hold it: a key is
    /// not always a text, and a file cannot contain every character.
    fn write(self, secret: &SecretBytes) -> Result<Option<SecretText>> {
        match self {
            Self::Text => {
                let text = SecretText::from_utf8(SecretBytes::copy_of(secret.expose())?);
                let odd = |c: char| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}');
                Ok(text.filter(|text| !text.expose().contains(odd)))
            }
            Self::Hex => to_hex(secret.expose()).map(Some),
            Self::Base32 => to_base32(secret.expose()).map(Some),
            Self::Base64 => to_base64(secret.expose()).map(Some),
        }
    }
}

/// In which fields a setup stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    /// The fields of the original, which start with `TimeOtp-`.
    Original,
    /// The field `otp`.
    Address,
    /// The fields `TOTP Seed` and `TOTP Settings`.
    SeedAndSettings,
}

/// A setup that an entry contains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// Where it stands.
    pub storage: Storage,
    /// The setup, or why it cannot be used.
    pub setup: core::result::Result<Setup, SetupProblem>,
}

/// All setups that an entry contains, in the order in which they are to be
/// used: the fields of the original, then the address, then the older pair.
///
/// If the original's fields contain several keys, each gives a setup, because
/// other programs do not look for the same one first.
///
/// # Errors
///
/// [`Error::OutOfMemory`]. A setup that cannot be used is no error but part
/// of the result.
pub fn stored(version: &EntryVersion) -> Result<Vec<Stored>> {
    let mut found = Vec::new();
    let mut add = |storage, setup: Result<Setup>| {
        let setup = match setup {
            Ok(setup) => Ok(setup),
            Err(Error::OneTimeCode(problem)) => Err(problem),
            Err(other) => return Err(other),
        };
        found.push(Stored { storage, setup });
        Ok(())
    };

    if uses_original(version) {
        let used = SecretField::ALL.map(|field| (field, version.text(field.name())));
        let mut used = used.iter().filter(|(_, text)| !text.is_empty()).peekable();
        if used.peek().is_none() {
            add(Storage::Original, unusable(SetupProblem::NoSecret))?;
        }
        for (field, text) in used {
            let setup = field.read(text);
            add(
                Storage::Original,
                setup.and_then(|secret| read_original(version, secret)),
            )?;
        }
    }
    let address = version.text(ADDRESS);
    if !address.is_empty() {
        add(Storage::Address, read_address(address))?;
    }
    if uses_pair(version) {
        add(Storage::SeedAndSettings, read_pair(version))?;
    }
    Ok(found)
}

/// Whether there is no contradiction: there is at most one setup, or all of
/// them can be used and give the same codes. If not, another program may show
/// other codes for this entry, and the user should decide which setup is
/// right.
#[must_use]
pub fn agree(stored: &[Stored]) -> bool {
    let mut setups = stored.iter().map(|stored| &stored.setup);
    match setups.next() {
        None => true,
        Some(Err(_)) => stored.len() == 1,
        Some(Ok(first)) => {
            setups.all(|setup| matches!(setup, Ok(setup) if first.gives_same_codes_as(setup)))
        }
    }
}

/// Whether a field with this name holds the key of one-time codes, for codes
/// that depend on the time as well as for those that depend on a counter. A
/// program should treat such a field as protected even if it is not marked.
#[must_use]
pub fn is_secret_field(name: &str) -> bool {
    let original = name.strip_prefix("TimeOtp-");
    let original = original.or_else(|| name.strip_prefix("HmacOtp-"));
    match original {
        Some(rest) => matches!(
            rest,
            "Secret" | "Secret-Hex" | "Secret-Base32" | "Secret-Base64"
        ),
        None => matches!(name, ADDRESS | SEED),
    }
}

/// Whether a field with this name belongs to a setup for codes that depend on
/// the time, be it the key, the digits or the period. The field `otp` counts,
/// although its address can also be one for codes that depend on a counter.
#[must_use]
pub fn is_setup_field(name: &str) -> bool {
    ALL.contains(&name)
}

/// Writes a setup into an entry, so that every program shows its codes.
///
/// Every form that the entry already uses is written again. An entry without
/// a setup gets the fields of the original and an address. A form that has no
/// way to express the setup is removed, and the address is written instead:
/// the original knows neither the codes of Steam nor more than eight digits,
/// and the older pair knows no other hash function than SHA-1 and no other
/// time than 30 seconds for the codes of Steam.
///
/// Without names in the setup, the address keeps those it had or gets the
/// title and the user name of the entry. All fields with a key are marked as
/// protected. The times and the history of the entry are left to the caller.
///
/// An address for codes that depend on a counter stays where it is: its key
/// may be the only one there is. The setup is then written without an address.
///
/// # Errors
///
/// * [`Error::OneTimeCode`] with [`SetupProblem::CounterBased`] if only an
///   address can express the setup and there is one for a counter in its
///   place. The user has to remove that one first.
/// * [`Error::OutOfMemory`].
///
/// The entry is unchanged then.
pub fn store(version: &mut EntryVersion, setup: &Setup) -> Result<()> {
    let (original, pair) = (uses_original(version), uses_pair(version));
    let is_occupied = is_counter_based(version.text(ADDRESS));
    let address = !version.text(ADDRESS).is_empty() && !is_occupied;
    let is_new = !original && !pair && !address;

    // Everything that can fail comes before the first change.
    let mut texts = Texts::default();
    let original_done = (original || is_new) && texts.add_original(version, setup)?;
    let pair_done = pair && texts.add_pair(version, setup)?;
    if is_occupied {
        if !original_done && !pair_done {
            return unusable(SetupProblem::CounterBased);
        }
    } else if address || is_new || (original && !original_done) || (pair && !pair_done) {
        texts.add_address(version, setup)?;
    }

    let gone = |name: &str| {
        let written = texts.0.iter().any(|(written, _)| *written == name);
        !written && is_replaced(name, original_done, pair_done)
    };
    version.fields.retain(|field| !gone(field.name.expose()));
    for (name, value) in texts.0 {
        let is_secret = is_secret_field(name);
        version.set_field(name, value, is_secret);
        if is_secret {
            let mut fields = version.fields.iter_mut();
            if let Some(field) = fields.find(|field| field.name.expose() == name) {
                field.protected = true;
            }
        }
    }
    Ok(())
}

/// Removes every setup for codes that depend on the time. Nothing of it stays
/// behind in the entry itself; its history is left to the caller. Fields for
/// codes that depend on a counter stay, and so does the field `otp` if its
/// address is one for such codes: its key may be the only one there is.
pub fn remove(version: &mut EntryVersion) {
    version.fields.retain(|field| match field.name.expose() {
        ADDRESS => is_counter_based(field.value.expose()),
        name => !is_setup_field(name),
    });
}

/// Whether an address, or the list of values in its place, is for codes that
/// depend on a counter.
fn is_counter_based(text: &str) -> bool {
    let problem = Error::OneTimeCode(SetupProblem::CounterBased);
    read_address(text).is_err_and(|error| error == problem)
}

/// Whether a field goes away when it is not written again: a field with the
/// key in another spelling, or a form that cannot express the setup.
fn is_replaced(name: &str, original_done: bool, pair_done: bool) -> bool {
    match name {
        ADDRESS => false,
        SEED | SETTINGS => !pair_done,
        LENGTH | PERIOD | ALGORITHM => !original_done,
        _ => ALL.contains(&name),
    }
}

fn uses_original(version: &EntryVersion) -> bool {
    let secrets = SecretField::ALL.map(SecretField::name);
    let mut names = secrets.into_iter().chain([LENGTH, PERIOD, ALGORITHM]);
    names.any(|name| !version.text(name).is_empty())
}

fn uses_pair(version: &EntryVersion) -> bool {
    [SEED, SETTINGS]
        .iter()
        .any(|name| !version.text(name).is_empty())
}

/// The setup in the fields of the original, with its rules: a number that is
/// zero or cannot be read means the usual value, and the name of the hash
/// function has exactly one spelling.
///
/// Unlike the original, which takes every number of seconds, this refuses a
/// time that is longer than a day.
fn read_original(version: &EntryVersion, secret: SecretBytes) -> Result<Setup> {
    let number = |name: &str| -> Option<u32> {
        let number = version.text(name).trim().parse().ok();
        number.filter(|number| *number != 0)
    };
    let digits = number(LENGTH).unwrap_or(DEFAULT_DIGITS.into());
    let digits = u8::try_from(digits).ok();
    let Some(digits) = digits.filter(|digits| *digits <= MAX_ORIGINAL_DIGITS) else {
        return unusable(SetupProblem::Digits);
    };
    let period = number(PERIOD).unwrap_or(DEFAULT_PERIOD);
    let algorithm = match version.text(ALGORITHM) {
        "" | "HMAC-SHA-1" => Algorithm::Sha1,
        "HMAC-SHA-256" => Algorithm::Sha256,
        "HMAC-SHA-512" => Algorithm::Sha512,
        _ => return unusable(SetupProblem::Algorithm),
    };
    Setup::new(secret, algorithm, CodeForm::Digits(digits), period)
}

fn read_address(text: &str) -> Result<Setup> {
    if is_list(text) {
        Setup::from_list(text)
    } else {
        Setup::from_address(text)
    }
}

/// The setup in the older pair of fields. The settings are the time for which
/// a code is valid, a semicolon, and the number of digits or an `S` for
/// Steam. More can follow and means nothing to this program.
fn read_pair(version: &EntryVersion) -> Result<Setup> {
    let mut settings = version.text(SETTINGS).split(';');
    let mut next = || settings.next().unwrap_or_default();
    let (period, digits) = (next(), next());
    let form = if digits.trim().eq_ignore_ascii_case("s") {
        CodeForm::Steam
    } else {
        digits_from(digits)?
    };
    let secret = from_base32(version.text(SEED))?;
    Setup::new(secret, Algorithm::Sha1, form, period_from(period)?)
}

/// The fields to write.
#[derive(Default)]
struct Texts(Vec<(&'static str, SharedText)>);

impl Texts {
    /// Adds the fields of the original, or says that they cannot express the
    /// setup.
    ///
    /// The key keeps the spelling it has. The other values are written if
    /// they differ from the usual ones or if their field is there already.
    fn add_original(&mut self, version: &EntryVersion, setup: &Setup) -> Result<bool> {
        let digits = match setup.form() {
            CodeForm::Digits(digits) if digits <= MAX_ORIGINAL_DIGITS => digits,
            CodeForm::Digits(_) | CodeForm::Steam => return Ok(false),
        };
        let mut used = SecretField::ALL.into_iter();
        let used = used.find(|field| !version.text(field.name()).is_empty());
        let field = used.unwrap_or(SecretField::Base32);
        let (field, text) = match field.write(setup.secret())? {
            Some(text) => (field, text),
            None => (SecretField::Base32, to_base32(setup.secret().expose())?),
        };
        self.0.push((field.name(), text.into()));

        let algorithm = match setup.algorithm() {
            Algorithm::Sha1 => "HMAC-SHA-1",
            Algorithm::Sha256 => "HMAC-SHA-256",
            Algorithm::Sha512 => "HMAC-SHA-512",
        };
        for (name, value, is_usual) in [
            (LENGTH, digits.to_string(), digits == DEFAULT_DIGITS),
            (
                PERIOD,
                setup.period().to_string(),
                setup.period() == DEFAULT_PERIOD,
            ),
            (
                ALGORITHM,
                algorithm.to_owned(),
                setup.algorithm() == Algorithm::Sha1,
            ),
        ] {
            if !is_usual || version.field(name).is_some() {
                self.0.push((name, value.into()));
            }
        }
        Ok(true)
    }

    /// Adds the older pair of fields, or says that it cannot express the
    /// setup. What else stands in the settings is kept.
    fn add_pair(&mut self, version: &EntryVersion, setup: &Setup) -> Result<bool> {
        if setup.algorithm() != Algorithm::Sha1 {
            return Ok(false);
        }
        let start = match setup.form() {
            CodeForm::Digits(digits) => format!("{};{digits}", setup.period()),
            CodeForm::Steam if setup.period() == DEFAULT_PERIOD => format!("{DEFAULT_PERIOD};S"),
            // Programs that read this pair take 30 seconds for Steam,
            // whatever the settings say.
            CodeForm::Steam => return Ok(false),
        };
        let mut settings = SecretBytes::copy_of(start.as_bytes())?;
        if let Some(rest) = version.text(SETTINGS).splitn(3, ';').nth(2) {
            settings.extend(b";")?;
            settings.extend(rest.as_bytes())?;
        }
        let settings = SecretText::from_utf8(settings).unwrap_or_default();
        self.0
            .push((SEED, to_base32(setup.secret().expose())?.into()));
        self.0.push((SETTINGS, settings.into()));
        Ok(true)
    }

    /// Adds the address. A list of values in its place stays a list if it can
    /// express the setup. Names and unknown parameters are kept if the setup
    /// has none of its own.
    fn add_address(&mut self, version: &EntryVersion, setup: &Setup) -> Result<()> {
        let text = version.text(ADDRESS);
        let before = match read_address(text) {
            Ok(before) => Some(before),
            Err(Error::OneTimeCode(_)) => None,
            Err(other) => return Err(other),
        };
        let mut setup = setup.clone();
        let stays_list = is_list(text) && setup.form() != CodeForm::Steam;
        if let Some(before) = &before
            && setup.other.is_empty()
            && stays_list == is_list(text)
        {
            setup.other = before.other.clone();
        }
        if stays_list && let Some(list) = setup.to_list()? {
            self.0.push((ADDRESS, list.into()));
            return Ok(());
        }
        let has_names = |setup: &Setup| !setup.issuer.is_empty() || !setup.account.is_empty();
        if !has_names(&setup) {
            let before = before.filter(has_names);
            let (issuer, account) = match before {
                Some(before) => (before.issuer, before.account),
                None => (
                    SharedText::copy_of(version.title())?,
                    SharedText::copy_of(version.text(field_name::USER_NAME))?,
                ),
            };
            setup = setup.with_name(issuer, account);
        }
        self.0.push((ADDRESS, setup.to_address()?.into()));
        Ok(())
    }
}
