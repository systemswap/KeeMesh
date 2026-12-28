//! Which characters a password can consist of.

use std::collections::BTreeSet;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use super::{GeneratorProblem, Settings};
use crate::error::{Error, Result};

/// Characters that are easily taken for another one: capital O and zero;
/// capital I, small L, one and the vertical bar.
const LOOK_ALIKES: [char; 6] = ['O', '0', 'I', 'l', '1', '|'];

/// The last character of the groups.
const LAST: char = '\u{FF}';

/// A group of characters with a switch of its own (UI-51).
///
/// No character belongs to two groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CharacterGroup {
    /// `A` to `Z`.
    UpperCase,
    /// `a` to `z`.
    LowerCase,
    /// `0` to `9`.
    Digits,
    /// The minus.
    Minus,
    /// The underline.
    Underline,
    /// The space.
    Space,
    /// The printable characters of ASCII that are in none of the other
    /// groups.
    Special,
    /// `(`, `)`, `[`, `]`, `{`, `}`, `<` and `>`.
    Brackets,
    /// The letters and signs from U+00A1 to U+00FF, such as ä, é and §. The
    /// soft hyphen is left out because it is invisible; the space that does
    /// not break is not in the range.
    Latin1,
}

impl CharacterGroup {
    /// All groups in the order in which they are offered.
    pub const ALL: [Self; 9] = [
        Self::UpperCase,
        Self::LowerCase,
        Self::Digits,
        Self::Minus,
        Self::Underline,
        Self::Space,
        Self::Special,
        Self::Brackets,
        Self::Latin1,
    ];

    /// The group of a character, or `None` if it is in none.
    #[must_use]
    pub fn of(character: char) -> Option<Self> {
        match character {
            'A'..='Z' => Some(Self::UpperCase),
            'a'..='z' => Some(Self::LowerCase),
            '0'..='9' => Some(Self::Digits),
            '-' => Some(Self::Minus),
            '_' => Some(Self::Underline),
            ' ' => Some(Self::Space),
            '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' => Some(Self::Brackets),
            '!'..='~' => Some(Self::Special),
            '\u{A1}'..='\u{AC}' | '\u{AE}'..=LAST => Some(Self::Latin1),
            _ => None,
        }
    }

    /// The characters of the group in their order.
    pub fn characters(self) -> impl Iterator<Item = char> {
        (' '..=LAST).filter(move |character| Self::of(*character) == Some(self))
    }
}

/// A group of which every password contains a character.
pub(super) struct Required {
    pub(super) group: CharacterGroup,
    /// Those of its characters that can occur.
    pub(super) characters: Vec<char>,
}

/// The characters a password is drawn from.
///
/// It exists only for settings that allow a password: no list is empty, and
/// there are enough characters for the length.
pub(super) struct Alphabet {
    /// All characters, each one once.
    pub(super) characters: Vec<char>,
    /// The groups that must not be missing in a password.
    pub(super) required: Vec<Required>,
}

impl Alphabet {
    /// The characters for these settings.
    pub(super) fn new(settings: &Settings) -> Result<Self> {
        let impossible = |problem| Err(Error::Generator(problem));
        if !(1..=super::MAX_LENGTH).contains(&settings.length) {
            return impossible(GeneratorProblem::Length);
        }
        let selected = CharacterGroup::ALL.into_iter();
        let selected: Vec<_> = selected
            .filter(|group| settings.groups.contains(*group))
            .collect();

        let mut characters: BTreeSet<char> = selected
            .iter()
            .flat_map(|group| group.characters())
            .collect();
        // Some keyboards send a letter and its accent as two characters. They
        // are joined first; an accent that is left over has no place of its
        // own in a password.
        for character in settings.also_include.nfc() {
            if character.is_control() || is_combining_mark(character) {
                return impossible(GeneratorProblem::UnusableCharacter);
            }
            characters.insert(character);
        }
        for character in settings.exclude.nfc() {
            characters.remove(&character);
        }
        if settings.exclude_look_alikes {
            for character in LOOK_ALIKES {
                characters.remove(&character);
            }
        }
        if characters.is_empty() {
            return impossible(GeneratorProblem::NoCharacters);
        }

        let mut required = Vec::new();
        if settings.every_group {
            for group in selected {
                let characters: Vec<char> = group
                    .characters()
                    .filter(|character| characters.contains(character))
                    .collect();
                if characters.is_empty() {
                    return impossible(GeneratorProblem::EmptyGroup(group));
                }
                required.push(Required { group, characters });
            }
        }
        let length = usize::from(settings.length);
        if length < required.len() {
            return impossible(GeneratorProblem::TooShort);
        }
        if settings.no_repetition && characters.len() < length {
            return impossible(GeneratorProblem::TooFewCharacters);
        }
        Ok(Self {
            characters: characters.into_iter().collect(),
            required,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::Groups;

    fn text(group: CharacterGroup) -> String {
        group.characters().collect()
    }

    fn alphabet(settings: &Settings) -> String {
        Alphabet::new(settings).unwrap().characters.iter().collect()
    }

    fn problem(settings: &Settings) -> GeneratorProblem {
        match Alphabet::new(settings) {
            Err(Error::Generator(problem)) => problem,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("no problem"),
        }
    }

    /// Settings with these groups and nothing else.
    fn only(groups: &[CharacterGroup]) -> Settings {
        Settings {
            groups: Groups::from_iter(groups.iter().copied()),
            ..Settings::default()
        }
    }

    #[test]
    fn the_groups_have_the_characters_of_the_requirement() {
        use CharacterGroup::*;
        assert_eq!(text(UpperCase), "ABCDEFGHIJKLMNOPQRSTUVWXYZ");
        assert_eq!(text(LowerCase), "abcdefghijklmnopqrstuvwxyz");
        assert_eq!(text(Digits), "0123456789");
        assert_eq!(text(Minus), "-");
        assert_eq!(text(Underline), "_");
        assert_eq!(text(Space), " ");
        assert_eq!(text(Special), "!\"#$%&'*+,./:;=?@\\^`|~");
        assert_eq!(text(Brackets), "()<>[]{}");
        let latin = text(Latin1);
        assert_eq!(latin.chars().count(), 94);
        assert!(latin.starts_with('¡') && latin.ends_with('ÿ'));
        for sign in "äéß§×÷".chars() {
            assert!(latin.contains(sign), "{sign}");
        }
        assert!(!latin.contains('\u{AD}') && !latin.contains('\u{A0}'));
        // Together they are ASCII and Latin-1, and no character is lost.
        let all: Vec<char> = CharacterGroup::ALL
            .into_iter()
            .flat_map(CharacterGroup::characters)
            .collect();
        let distinct: BTreeSet<char> = all.iter().copied().collect();
        assert_eq!(all.len(), 95 + 94);
        assert_eq!(distinct.len(), all.len(), "a character is in two groups");
        assert_eq!(CharacterGroup::of('\u{7F}'), None);
        assert_eq!(CharacterGroup::of('€'), None);
    }

    #[test]
    fn typed_characters_count_once() {
        let settings = Settings {
            also_include: "€aa€-€".into(),
            exclude: "bbc".into(),
            ..only(&[CharacterGroup::LowerCase])
        };
        assert_eq!(alphabet(&settings), "-adefghijklmnopqrstuvwxyz€");
    }

    #[test]
    fn look_alikes_are_left_out_even_if_they_are_typed() {
        let mut settings = only(&[CharacterGroup::Digits]);
        settings.also_include = "O|I".into();
        assert_eq!(alphabet(&settings), "0123456789IO|");
        settings.exclude_look_alikes = true;
        assert_eq!(alphabet(&settings), "23456789");
    }

    /// The same letter comes as one character or as two, depending on the
    /// keyboard.
    #[test]
    fn a_letter_and_its_accent_become_one_character() {
        let settings = Settings {
            also_include: "a\u{308}e\u{301}".into(),
            exclude: "o\u{308}".into(),
            every_group: false,
            ..only(&[])
        };
        assert_eq!(alphabet(&settings), "äé");
        let settings = Settings {
            exclude: "o\u{308}".into(),
            ..only(&[CharacterGroup::Latin1])
        };
        assert!(!alphabet(&settings).contains('ö'));
    }

    #[test]
    fn every_impossible_setting_is_told_apart() {
        use CharacterGroup::*;
        for length in [0, 1001, u16::MAX] {
            let settings = Settings {
                length,
                ..Settings::default()
            };
            assert_eq!(problem(&settings), GeneratorProblem::Length);
        }
        assert_eq!(problem(&only(&[])), GeneratorProblem::NoCharacters);
        for typed in ["a\n", "\t", "\u{7F}", "\u{85}", "\u{301}", "x\u{20D2}"] {
            let settings = Settings {
                also_include: typed.into(),
                ..Settings::default()
            };
            assert_eq!(
                problem(&settings),
                GeneratorProblem::UnusableCharacter,
                "{typed:?}"
            );
        }

        let mut settings = only(&[Digits, Minus]);
        settings.exclude = "-".into();
        assert_eq!(problem(&settings), GeneratorProblem::EmptyGroup(Minus));
        settings.every_group = false;
        assert_eq!(alphabet(&settings), "0123456789");
        settings.exclude = "-0123456789".into();
        assert_eq!(problem(&settings), GeneratorProblem::NoCharacters);

        let mut settings = only(&CharacterGroup::ALL);
        settings.length = 8;
        assert_eq!(problem(&settings), GeneratorProblem::TooShort);
        settings.length = 9;
        assert!(Alphabet::new(&settings).is_ok());

        let mut settings = only(&[Digits]);
        settings.no_repetition = true;
        settings.length = 11;
        assert_eq!(problem(&settings), GeneratorProblem::TooFewCharacters);
        settings.length = 10;
        assert!(Alphabet::new(&settings).is_ok());
    }
}
