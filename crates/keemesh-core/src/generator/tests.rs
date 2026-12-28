use std::collections::{BTreeMap, BTreeSet};

use super::*;

/// All passwords that the settings allow, by going through all sequences of
/// the characters. Only for small settings.
pub(super) fn allowed(settings: &Settings) -> BTreeSet<String> {
    let mut characters: BTreeSet<char> = settings.also_include.chars().collect();
    for group in CharacterGroup::ALL {
        if settings.groups.contains(group) {
            characters.extend(group.characters());
        }
    }
    characters.retain(|character| !settings.exclude.contains(*character));
    let mut open = vec![String::new()];
    for _ in 0..settings.length {
        open = open
            .iter()
            .flat_map(|start| {
                characters
                    .iter()
                    .map(move |character| format!("{start}{character}"))
            })
            .collect();
    }
    let fits = |password: &String| {
        let groups: BTreeSet<_> = password.chars().map(CharacterGroup::of).collect();
        let distinct: BTreeSet<char> = password.chars().collect();
        let all_groups = CharacterGroup::ALL
            .into_iter()
            .filter(|group| settings.groups.contains(*group))
            .all(|group| groups.contains(&Some(group)));
        (!settings.every_group || all_groups)
            && (!settings.no_repetition || distinct.len() == password.chars().count())
    };
    open.into_iter().filter(fits).collect()
}

fn password(settings: &Settings) -> String {
    generate(settings).unwrap().expose().to_owned()
}

#[test]
fn the_defaults_are_those_of_the_requirement() {
    let settings = Settings::default();
    assert_eq!(settings.length, 20);
    use CharacterGroup::*;
    for group in CharacterGroup::ALL {
        let on = matches!(group, UpperCase | LowerCase | Digits | Special);
        assert_eq!(settings.groups.contains(group), on, "{group:?}");
    }
    assert!(settings.every_group);
    assert!(!settings.no_repetition && !settings.exclude_look_alikes);
    assert!(settings.also_include.is_empty() && settings.exclude.is_empty());
}

#[test]
fn a_switch_belongs_to_its_group() {
    for group in CharacterGroup::ALL {
        let mut groups = Groups::NONE;
        groups.set(group, true);
        let selected = CharacterGroup::ALL
            .into_iter()
            .filter(|one| groups.contains(*one));
        assert_eq!(selected.collect::<Vec<_>>(), [group]);
        groups.set(group, false);
        assert_eq!(groups, Groups::NONE);
    }
}

/// All 2⁹ selections of groups with all combinations of the other switches
/// and several lengths, among them the shortest possible one.
#[test]
fn all_combinations_of_switches_keep_their_promises() {
    let mut most_rounds = 0;
    let mut numbers = Numbers::new();
    for selection in 0u32..512 {
        let groups: Vec<CharacterGroup> = (0..)
            .zip(CharacterGroup::ALL)
            .filter(|(bit, _)| selection & (1 << bit) != 0)
            .map(|(_, group)| group)
            .collect();
        let count = u16::try_from(groups.len()).unwrap();
        for switches in 0..8 {
            for length in [count.max(1), count + 1, 20] {
                let settings = Settings {
                    length,
                    groups: Groups::from_iter(groups.iter().copied()),
                    also_include: "€O".into(),
                    exclude: "x7§".into(),
                    exclude_look_alikes: switches & 1 != 0,
                    every_group: switches & 2 != 0,
                    no_repetition: switches & 4 != 0,
                };
                let (password, rounds) = match draw(&settings, &mut numbers) {
                    Ok(drawn) => drawn,
                    Err(error) => {
                        // Only a few characters, and each one once.
                        let few = Error::Generator(GeneratorProblem::TooFewCharacters);
                        assert_eq!(error, few, "{settings:?}");
                        assert!(settings.no_repetition);
                        continue;
                    }
                };
                most_rounds = most_rounds.max(rounds);
                let found: Vec<char> = password.expose().chars().collect();
                assert_eq!(found.len(), usize::from(length));
                for character in &found {
                    let group = CharacterGroup::of(*character);
                    let selected = group.is_some_and(|group| groups.contains(&group));
                    assert!(selected || "€O".contains(*character), "{settings:?}");
                    assert!(!"x7§".contains(*character), "{settings:?}");
                    if settings.exclude_look_alikes {
                        assert!(!"O0Il1|".contains(*character), "{settings:?}");
                    }
                }
                if settings.every_group {
                    let present: BTreeSet<_> = found
                        .iter()
                        .filter_map(|one| CharacterGroup::of(*one))
                        .collect();
                    assert!(
                        groups.iter().all(|group| present.contains(group)),
                        "{settings:?}"
                    );
                }
                if settings.no_repetition {
                    let distinct: BTreeSet<&char> = found.iter().collect();
                    assert_eq!(distinct.len(), found.len(), "{settings:?}");
                }
            }
        }
    }
    // With one kept round in a hundred, 3000 rounds in one of 12,000 cases
    // have a probability of 10⁻⁹.
    assert!(most_rounds < 3000, "{most_rounds}");
}

/// Every allowed password is equally likely, and no other one occurs.
///
/// Each password is expected 2,000 times or more. The bound is ten standard
/// deviations, so a right method fails here with a probability below 10⁻²⁰.
/// The settings cover groups that get a character for certain, groups that
/// are left to chance, both together, and repetitions forbidden.
#[test]
fn every_allowed_password_is_equally_likely() {
    use CharacterGroup::*;
    let mut kinds = BTreeSet::new();
    for (groups, also_include, exclude, length, no_repetition) in [
        // One of ten characters is the minus: certain.
        (vec![Digits, Minus], "", "9", 2, false),
        (vec![Digits, Minus], "", "9", 3, true),
        // Small groups of the same size.
        (vec![Digits, Minus, Underline], "", "23456789", 3, false),
        (vec![Digits, Minus, Underline], "", "23456789", 4, false),
        (vec![Digits, Minus, Underline], "", "23456789", 5, false),
        (vec![Digits, Minus, Underline], "x", "23456789", 4, true),
        (vec![Digits, Minus, Underline], "xyz", "456789", 3, true),
        // A large group and a small one.
        (vec![Digits, Minus], "", "456789", 4, false),
        (vec![Digits, Minus], "", "56789", 4, true),
        (vec![Digits, Minus, Space], "", "3456789", 4, false),
        // No condition at all.
        (vec![], "xyzä", "", 4, false),
        (vec![], "xyzä", "", 3, true),
    ] {
        let settings = Settings {
            length,
            groups: Groups::from_iter(groups),
            also_include: also_include.into(),
            exclude: exclude.into(),
            exclude_look_alikes: false,
            every_group: true,
            no_repetition,
        };
        let allowed = allowed(&settings);
        let expected = 2_000u32;
        let draws = expected * u32::try_from(allowed.len()).unwrap();
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        let mut numbers = Numbers::new();
        for _ in 0..draws {
            let (password, rounds) = draw(&settings, &mut numbers).unwrap();
            kinds.insert(rounds > 1);
            *seen.entry(password.expose().to_owned()).or_default() += 1;
        }
        let found: BTreeSet<String> = seen.keys().cloned().collect();
        assert_eq!(found, allowed, "{settings:?}");
        let bound = 10 * expected.isqrt();
        for (password, count) in seen {
            assert!(
                count.abs_diff(expected) < bound,
                "{settings:?}: {password} came {count} times"
            );
        }
    }
    assert_eq!(kinds.len(), 2, "both kinds of settings must be covered");
}

/// Each character of the default settings is equally likely without the
/// condition about the groups. 840,000 characters, 10,000 for each on
/// average, ten standard deviations as bound.
#[test]
fn every_character_is_equally_likely() {
    let settings = Settings {
        length: 1000,
        every_group: false,
        ..Settings::default()
    };
    let mut seen: BTreeMap<char, u32> = BTreeMap::new();
    for _ in 0..840 {
        for character in password(&settings).chars() {
            *seen.entry(character).or_default() += 1;
        }
    }
    assert_eq!(seen.len(), 84);
    for (character, count) in seen {
        assert!(count.abs_diff(10_000) < 1_000, "{character:?}: {count}");
    }
}

/// Short passwords with many groups are the case in which plain repeating
/// would take millions of rounds.
#[test]
fn the_number_of_rounds_stays_small() {
    let mut numbers = Numbers::new();
    // One character in each group: nine characters for nine groups.
    let single: String = CharacterGroup::ALL
        .into_iter()
        .flat_map(|group| group.characters().skip(1))
        .collect();
    for exclude in [String::new(), single] {
        for no_repetition in [false, true] {
            for length in [9u16, 10, 12, 15, 17, 18, 20, 30, 60, 120, 189, 300, 1000] {
                let settings = Settings {
                    length,
                    groups: Groups::from_iter(CharacterGroup::ALL),
                    exclude: exclude.clone(),
                    no_repetition,
                    ..Settings::default()
                };
                if Alphabet::new(&settings).is_err() {
                    assert!(no_repetition);
                    continue;
                }
                let rounds: u32 = (0..200)
                    .map(|_| draw(&settings, &mut numbers).unwrap().1)
                    .sum();
                // The average over 200 passwords.
                assert!(rounds < 200 * 150, "{length} {no_repetition}: {rounds}");
            }
        }
    }
}

#[test]
fn two_passwords_differ() {
    let settings = Settings::default();
    assert_ne!(password(&settings), password(&settings));
}

/// A source of random numbers that always says the same must not make the
/// program hang.
#[test]
fn a_broken_source_ends_with_an_error() {
    let mut numbers = Numbers::from_source(|| Ok(crate::secret::SecretKey::zeroed()));
    let settings = Settings {
        length: 200,
        ..Settings::default()
    };
    let result = draw(&settings, &mut numbers).map(|(_, rounds)| rounds);
    assert_eq!(result, Err(Error::NoRandomNumbers));
}

#[test]
fn a_password_can_have_a_thousand_characters() {
    let settings = Settings {
        length: MAX_LENGTH,
        groups: Groups::from_iter(CharacterGroup::ALL),
        also_include: "€😀".into(),
        ..Settings::default()
    };
    assert_eq!(password(&settings).chars().count(), 1000);
    let shown = format!("{:?}", generate(&settings).unwrap());
    assert_eq!(shown, "SecretText(..)");
}

/// The codes choose the text that the user sees.
#[test]
fn problems_have_their_codes() {
    let group = CharacterGroup::Minus;
    for (problem, code) in [
        (GeneratorProblem::Length, "generator-length"),
        (
            GeneratorProblem::UnusableCharacter,
            "generator-unusable-character",
        ),
        (GeneratorProblem::NoCharacters, "generator-no-characters"),
        (GeneratorProblem::EmptyGroup(group), "generator-empty-group"),
        (GeneratorProblem::TooShort, "generator-too-short"),
        (
            GeneratorProblem::TooFewCharacters,
            "generator-too-few-characters",
        ),
    ] {
        assert_eq!(Error::Generator(problem).code(), code);
    }
}
