//! The password generator (UI-51).
//!
//! [`generate`] makes a password for the [`Settings`], [`strength`] says how
//! hard it is to guess.
//!
//! # Every password is equally likely
//!
//! All passwords that the settings allow have the same probability. Without
//! further conditions that is the case when every character is drawn on its
//! own. The condition that every selected group occurs must not disturb it:
//! drawing one character of each group first and filling up the rest would
//! prefer passwords in which a small group occurs only once.
//!
//! The generator therefore draws a complete password and throws it away as a
//! whole if it does not fit. What is left is evenly distributed. For most
//! settings that is all. For a short password with a small group, however,
//! nearly every draw would be thrown away: one character among 189 is not in
//! a password of nine characters very often. Such groups get a character for
//! certain, and the preference that this creates is taken back:
//!
//! 1. Draw one character of each such group, draw the other characters from
//!    all of them, and put everything into a random order.
//! 2. A password in which such a group has *c* characters can come about in
//!    *c* ways, because each of them can be the one that was drawn for the
//!    group. All ways are equally likely, so the password is too likely by
//!    the factor *c* for each of the groups.
//! 3. Keep the password with the probability 1/*c* for each of the groups,
//!    otherwise start anew. That removes the factor exactly.
//!
//! A group is treated this way if fewer than one further character of it is
//! to be expected. The chance that a round is kept is then at least about
//! 63 % for each group, whether it is treated this way or not, and about one
//! in a hundred if all nine groups meet the worst case at once. The rounds do
//! not depend on each other, so the generator comes to an end.

mod alphabet;
mod numbers;
mod strength;

pub use alphabet::CharacterGroup;
pub use strength::strength;
use zeroize::Zeroizing;

use self::{
    alphabet::{Alphabet, Required},
    numbers::Numbers,
};
use crate::{
    error::{Error, Result},
    secret::SecretText,
};

/// Longest password that can be generated.
pub const MAX_LENGTH: u16 = 1000;

/// After this many rounds the source of the random numbers is broken. With
/// one kept round in a hundred, the probability to get here is 10⁻⁴³⁶.
const MAX_ROUNDS: u32 = 100_000;

/// What a password should look like.
///
/// The device configuration stores the fields one by one. Nothing in them is
/// secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Number of characters, from 1 to [`MAX_LENGTH`].
    pub length: u16,
    /// The groups of characters to draw from.
    pub groups: Groups,
    /// Further characters to draw from. They are treated like the characters
    /// of the groups; one that occurs twice or is in a selected group counts
    /// once.
    ///
    /// Any character of Unicode is possible except control characters and
    /// accents without a letter. An accent cannot stand alone in a password:
    /// it would join the character in front of it, and other programs could
    /// change both.
    pub also_include: String,
    /// Characters that must not occur. They win over everything else.
    pub exclude: String,
    /// Leave out the characters that look alike: `O` and `0`, `I`, `l`, `1`
    /// and `|`.
    pub exclude_look_alikes: bool,
    /// Every selected group occurs at least once. The further characters are
    /// not a group.
    pub every_group: bool,
    /// Every character occurs at most once.
    pub no_repetition: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            length: 20,
            groups: Groups::default(),
            also_include: String::new(),
            exclude: String::new(),
            exclude_look_alikes: false,
            every_group: true,
            no_repetition: false,
        }
    }
}

/// The switches of the groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Groups {
    /// [`CharacterGroup::UpperCase`]
    pub upper_case: bool,
    /// [`CharacterGroup::LowerCase`]
    pub lower_case: bool,
    /// [`CharacterGroup::Digits`]
    pub digits: bool,
    /// [`CharacterGroup::Minus`]
    pub minus: bool,
    /// [`CharacterGroup::Underline`]
    pub underline: bool,
    /// [`CharacterGroup::Space`]
    pub space: bool,
    /// [`CharacterGroup::Special`]
    pub special: bool,
    /// [`CharacterGroup::Brackets`]
    pub brackets: bool,
    /// [`CharacterGroup::Latin1`]
    pub latin1: bool,
}

impl Groups {
    /// No group.
    pub const NONE: Self = Self {
        upper_case: false,
        lower_case: false,
        digits: false,
        minus: false,
        underline: false,
        space: false,
        special: false,
        brackets: false,
        latin1: false,
    };

    /// Whether a group is selected.
    #[must_use]
    pub fn contains(&self, group: CharacterGroup) -> bool {
        match group {
            CharacterGroup::UpperCase => self.upper_case,
            CharacterGroup::LowerCase => self.lower_case,
            CharacterGroup::Digits => self.digits,
            CharacterGroup::Minus => self.minus,
            CharacterGroup::Underline => self.underline,
            CharacterGroup::Space => self.space,
            CharacterGroup::Special => self.special,
            CharacterGroup::Brackets => self.brackets,
            CharacterGroup::Latin1 => self.latin1,
        }
    }

    /// Selects a group or takes it out.
    pub fn set(&mut self, group: CharacterGroup, selected: bool) {
        *match group {
            CharacterGroup::UpperCase => &mut self.upper_case,
            CharacterGroup::LowerCase => &mut self.lower_case,
            CharacterGroup::Digits => &mut self.digits,
            CharacterGroup::Minus => &mut self.minus,
            CharacterGroup::Underline => &mut self.underline,
            CharacterGroup::Space => &mut self.space,
            CharacterGroup::Special => &mut self.special,
            CharacterGroup::Brackets => &mut self.brackets,
            CharacterGroup::Latin1 => &mut self.latin1,
        } = selected;
    }
}

impl Default for Groups {
    /// Upper-case and lower-case letters, digits and special characters.
    fn default() -> Self {
        Self {
            upper_case: true,
            lower_case: true,
            digits: true,
            special: true,
            ..Self::NONE
        }
    }
}

impl FromIterator<CharacterGroup> for Groups {
    fn from_iter<T: IntoIterator<Item = CharacterGroup>>(groups: T) -> Self {
        let mut all = Self::NONE;
        for group in groups {
            all.set(group, true);
        }
        all
    }
}

/// Why no password can be made with some settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GeneratorProblem {
    /// The length is zero or larger than [`MAX_LENGTH`].
    Length,
    /// One of the characters to include is a control character or an accent
    /// without a letter.
    UnusableCharacter,
    /// No group is selected and no character typed, or all of them are
    /// excluded.
    NoCharacters,
    /// Every selected group must occur, but all characters of this one are
    /// excluded.
    EmptyGroup(CharacterGroup),
    /// Every selected group must occur, but there are more groups than
    /// characters in the password.
    TooShort,
    /// Every character may occur only once, but there are fewer characters
    /// than the password is long.
    TooFewCharacters,
}

impl GeneratorProblem {
    /// See [`Error::code`].
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Length => "generator-length",
            Self::UnusableCharacter => "generator-unusable-character",
            Self::NoCharacters => "generator-no-characters",
            Self::EmptyGroup(_) => "generator-empty-group",
            Self::TooShort => "generator-too-short",
            Self::TooFewCharacters => "generator-too-few-characters",
        }
    }
}

/// Makes a password.
///
/// The random numbers come from the operating system. Everything from which
/// the password could be read off is overwritten.
///
/// # Errors
///
/// * [`Error::Generator`] if the settings allow no password,
/// * [`Error::NoRandomNumbers`],
/// * [`Error::OutOfMemory`].
pub fn generate(settings: &Settings) -> Result<SecretText> {
    draw(settings, &mut Numbers::new()).map(|(password, _)| password)
}

/// Makes a password and says how many rounds it took.
fn draw(settings: &Settings, numbers: &mut Numbers) -> Result<(SecretText, u32)> {
    let alphabet = Alphabet::new(settings)?;
    let length = usize::from(settings.length);
    let certain = |required: &&Required| {
        // Fewer than one further character of the group is to be expected.
        let further = length.saturating_sub(alphabet.required.len());
        required.characters.len().saturating_mul(further) < alphabet.characters.len()
    };
    let (certain, by_chance): (Vec<_>, Vec<_>) = alphabet.required.iter().partition(certain);

    let mut password = Zeroizing::new(Vec::new());
    let mut unused = Zeroizing::new(Vec::new());
    reserve(&mut password, length)?;
    if settings.no_repetition {
        reserve(&mut unused, alphabet.characters.len())?;
    }
    for round in 1..=MAX_ROUNDS {
        password.clear();
        for required in &certain {
            password.push(numbers.pick(&required.characters)?);
        }
        if settings.no_repetition {
            unused.clear();
            unused.extend_from_slice(&alphabet.characters);
            unused.retain(|character| !password.contains(character));
            while password.len() < length {
                let index = numbers.below(unused.len())?;
                password.push(unused.swap_remove(index));
            }
        } else {
            while password.len() < length {
                password.push(numbers.pick(&alphabet.characters)?);
            }
        }
        if is_kept(&password, &certain, &by_chance, numbers)? {
            if !certain.is_empty() {
                numbers.shuffle(&mut password)?;
            }
            return Ok((text(&password)?, round));
        }
    }
    Err(Error::NoRandomNumbers)
}

/// Steps 2 and 3 of the method. The order of the characters plays no part.
fn is_kept(
    password: &[char],
    certain: &[&Required],
    by_chance: &[&Required],
    numbers: &mut Numbers,
) -> Result<bool> {
    let count = |required: &Required| {
        let groups = password
            .iter()
            .map(|character| CharacterGroup::of(*character));
        groups
            .filter(|group| *group == Some(required.group))
            .count()
    };
    if by_chance.iter().any(|required| count(required) == 0) {
        return Ok(false);
    }
    for required in certain {
        if numbers.below(count(required))? != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Makes room, so that the list never moves and leaves a copy behind.
fn reserve(list: &mut Vec<char>, len: usize) -> Result<()> {
    list.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)
}

fn text(password: &[char]) -> Result<SecretText> {
    let mut text = Zeroizing::new(String::new());
    let len = password.iter().map(|character| character.len_utf8()).sum();
    text.try_reserve_exact(len)
        .map_err(|_| Error::OutOfMemory)?;
    text.extend(password);
    Ok(SecretText::from(core::mem::take(&mut *text)))
}

#[cfg(test)]
mod tests;
