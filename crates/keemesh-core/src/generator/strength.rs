//! How many passwords the settings allow.

use super::{
    Settings,
    alphabet::{Alphabet, Required},
};
use crate::error::Result;

/// How hard a password with these settings is to guess, in bits.
///
/// This is the logarithm to the base 2 of the number of passwords that the
/// settings allow. Because [`super::generate`] makes each of them with the
/// same probability, it is exactly the uncertainty of somebody who knows the
/// settings but not the password. It says nothing about a password that was
/// chosen in another way.
///
/// The number itself has up to 7,600 bits, so it is computed with
/// floating-point numbers. The result is exact to many digits after the
/// point: only positive numbers are added, so no digits cancel out.
///
/// # Errors
///
/// [`crate::Error::Generator`] if the settings allow no password.
pub fn strength(settings: &Settings) -> Result<f64> {
    let alphabet = Alphabet::new(settings)?;
    let length = usize::from(settings.length);
    Ok(if settings.no_repetition {
        without_repetition(&alphabet, length)
    } else {
        with_repetition(&alphabet, length)
    })
}

/// A number of characters or of places in a password. Both are far below the
/// 2⁵³ from which on a floating-point number has gaps.
fn number(count: usize) -> f64 {
    count as f64
}

/// All sequences of the length, times the share of them in which no group is
/// missing.
fn with_repetition(alphabet: &Alphabet, length: usize) -> f64 {
    let all = number(alphabet.characters.len());
    let share = |required: &Required| number(required.characters.len()) / all;
    let shares: Vec<f64> = alphabet.required.iter().map(share).collect();
    let share_of_none = 1.0 - shares.iter().sum::<f64>();

    // The probability that after some characters exactly the groups of a set
    // have occurred. Bit n of the place in the list stands for group n. Each
    // further character is from a group that has occurred before or from
    // none, or it adds its group to the set.
    let sets = 1usize << shares.len();
    let mut probability = vec![0.0; sets];
    if let Some(nothing_yet) = probability.first_mut() {
        *nothing_yet = 1.0;
    }
    for _ in 0..length {
        // From the largest set down, so that the smaller ones still have the
        // value from before this character.
        for set in (0..sets).rev() {
            let (mut stays, mut comes) = (share_of_none, 0.0);
            for (group, share) in shares.iter().enumerate() {
                let bit = 1usize << group;
                if set & bit != 0 {
                    stays += share;
                    comes += share * probability.get(set ^ bit).copied().unwrap_or_default();
                }
            }
            if let Some(own) = probability.get_mut(set) {
                *own = *own * stays + comes;
            }
        }
    }
    let complete = probability.last().copied().unwrap_or_default();
    number(length) * all.log2() + complete.log2()
}

/// The selections of different characters in which no group is missing, times
/// the orders into which each of them can be brought.
fn without_repetition(alphabet: &Alphabet, length: usize) -> f64 {
    // How many selections of n characters from the groups contain each group.
    // There are at most 189 characters in all groups, so the numbers stay
    // below 2¹⁸⁹.
    let mut selections = vec![1.0];
    for required in &alphabet.required {
        let size = required.characters.len();
        let mut next = vec![0.0; selections.len().saturating_add(size)];
        let mut of_this_group = 1.0;
        for taken in 1..=size {
            of_this_group *= number(size - taken + 1) / number(taken);
            for (sum, before) in next.iter_mut().skip(taken).zip(&selections) {
                *sum += before * of_this_group;
            }
        }
        selections = next;
    }

    // The rest comes from the characters that belong to no such group. Those
    // numbers can be very large, so they are added as logarithms.
    let in_groups: usize = alphabet
        .required
        .iter()
        .map(|required| required.characters.len())
        .sum();
    let others = alphabet.characters.len().saturating_sub(in_groups);
    let logarithms: Vec<f64> = selections
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0.0)
        .filter_map(|(taken, count)| {
            let rest = length.checked_sub(taken)?;
            (rest <= others).then(|| count.log2() + log2_selections(others, rest))
        })
        .collect();
    let largest = logarithms.iter().copied().fold(f64::MIN, f64::max);
    let sum: f64 = logarithms.iter().map(|one| (one - largest).exp2()).sum();
    let orders: f64 = (1..=length).map(|place| number(place).log2()).sum();
    largest + sum.log2() + orders
}

/// The logarithm of the number of selections of `taken` from `all`.
fn log2_selections(all: usize, taken: usize) -> f64 {
    let factor = |place: usize| (number(all - taken + place) / number(place)).log2();
    (1..=taken).map(factor).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::{CharacterGroup, Groups, tests::allowed};

    fn bits(settings: &Settings) -> f64 {
        strength(settings).unwrap()
    }

    fn assert_close(found: f64, expected: f64, what: &str) {
        assert!(
            (found - expected).abs() < 1e-9,
            "{what}: {found}, {expected}"
        );
    }

    /// Counts the passwords of small settings one by one.
    #[test]
    fn small_settings_have_as_many_passwords_as_counted() {
        use CharacterGroup::*;
        for (groups, also_include, longest) in [
            (vec![Digits], "", 4),
            (vec![Digits, Minus], "", 4),
            (vec![Digits, Minus, Underline], "x", 5),
            (vec![Digits, Minus, Underline, Space], "", 5),
            (vec![Minus, Underline, Space], "xyz", 5),
            (vec![], "xyz", 5),
        ] {
            for length in 1..=longest {
                for conditions in 0..4 {
                    let settings = Settings {
                        length,
                        groups: Groups::from_iter(groups.iter().copied()),
                        also_include: also_include.into(),
                        // Two digits are enough.
                        exclude: "23456789".into(),
                        exclude_look_alikes: false,
                        every_group: conditions & 1 != 0,
                        no_repetition: conditions & 2 != 0,
                    };
                    let counted = allowed(&settings).len();
                    match strength(&settings) {
                        Ok(found) => {
                            assert_close(found, number(counted).log2(), &format!("{settings:?}"));
                        }
                        Err(_) => assert_eq!(counted, 0, "{settings:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn without_conditions_it_is_the_number_of_sequences() {
        let mut settings = Settings {
            every_group: false,
            ..Settings::default()
        };
        // 26 + 26 + 10 letters and digits, 22 special characters.
        assert_close(bits(&settings), 20.0 * 84f64.log2(), "default groups");
        settings.length = 1000;
        assert_close(bits(&settings), 1000.0 * 84f64.log2(), "a long one");
        // With 1000 characters no group is ever missing.
        settings.every_group = true;
        assert_close(bits(&settings), 1000.0 * 84f64.log2(), "all groups");
        settings.every_group = false;
        settings.no_repetition = true;
        settings.length = 84;
        let orders: f64 = (1..=84).map(|n| f64::from(n).log2()).sum();
        assert_close(bits(&settings), orders, "all characters once");
        settings.every_group = true;
        assert_close(bits(&settings), orders, "all characters once, all groups");
    }

    /// The formula of inclusion and exclusion, which is a different way to
    /// the same number: all sequences, without those that lack a group, plus
    /// those that lack two of them, and so on.
    #[test]
    fn the_condition_costs_what_inclusion_and_exclusion_say() {
        let sizes = [26.0, 26.0, 10.0, 22.0];
        let mut settings = Settings::default();
        for length in [4u16, 5, 8, 20, 64] {
            settings.length = length;
            let mut count = 0.0;
            for missing in 0u32..16 {
                let left: f64 = (0..4)
                    .filter(|group| missing & (1 << group) == 0)
                    .map(|group| sizes[group])
                    .sum();
                let sign = if missing.count_ones() % 2 == 0 {
                    1.0
                } else {
                    -1.0
                };
                count += sign * left.powi(length.into());
            }
            assert_close(bits(&settings), count.log2(), &format!("length {length}"));
        }
    }

    /// Nine places for nine groups: one character of each, in any order.
    #[test]
    fn the_shortest_password_with_all_groups() {
        let mut settings = Settings {
            length: 9,
            groups: Groups::from_iter(CharacterGroup::ALL),
            ..Settings::default()
        };
        let orders = 362_880.0f64;
        let choices = 26.0 * 26.0 * 10.0 * 22.0 * 8.0 * 94.0;
        for no_repetition in [false, true] {
            settings.no_repetition = no_repetition;
            assert_close(bits(&settings), (orders * choices).log2(), "nine places");
        }
    }

    /// Many typed characters: the numbers are far beyond what fits.
    #[test]
    fn huge_alphabets_do_not_overflow() {
        let typed: String = ('\u{4E00}'..='\u{9FA5}').collect();
        let count = typed.chars().count();
        let settings = Settings {
            length: 1000,
            also_include: typed,
            no_repetition: true,
            ..Settings::default()
        };
        let found = bits(&settings);
        let most = 1000.0 * number(count + 84).log2();
        assert!(
            found.is_finite() && found < most && found > most - 40.0,
            "{found}, {most}"
        );
    }
}
