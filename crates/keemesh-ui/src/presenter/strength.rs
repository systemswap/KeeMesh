//! Strength of a password (UI-50a).

/// The estimate as it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Strength {
    /// Whole bits, 0 without a password.
    pub(crate) bits: u32,
    pub(crate) level: Level,
}

impl Strength {
    pub(crate) const NONE: Self = Self {
        bits: 0,
        level: Level::VeryWeak,
    };

    /// For a password that somebody has typed.
    pub(crate) fn of_typed(password: &str) -> Self {
        if password.is_empty() {
            return Self::NONE;
        }
        // Whoever types a password sees that it counts, even if it is worth
        // next to nothing.
        let shown = Self::of_bits(estimate(password));
        Self {
            bits: shown.bits.max(1),
            ..shown
        }
    }

    /// For a password whose bits are known because it was generated.
    pub(crate) fn of_bits(bits: f64) -> Self {
        Self {
            // The conversion of a float keeps to the range of the integer.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            bits: bits.floor() as u32,
            level: Level::of(bits),
        }
    }
}

/// How good a number of bits is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    VeryWeak,
    Weak,
    Fair,
    Good,
    VeryGood,
}

impl Level {
    pub(crate) fn of(bits: f64) -> Self {
        match bits {
            bits if bits >= 112.0 => Self::VeryGood,
            bits if bits >= 80.0 => Self::Good,
            bits if bits >= 64.0 => Self::Fair,
            bits if bits >= 40.0 => Self::Weak,
            _ => Self::VeryWeak,
        }
    }
}

/// Stands in for the estimate of the core until that is there. It counts what
/// kinds of characters occur and takes repetitions for worth less, but it
/// knows no words.
fn estimate(password: &str) -> f64 {
    let has = |test: fn(char) -> bool| password.chars().any(test);
    let mut alphabet = 0.0;
    for (found, size) in [
        (has(|c| c.is_ascii_lowercase()), 26.0),
        (has(|c| c.is_ascii_uppercase()), 26.0),
        (has(|c| c.is_ascii_digit()), 10.0),
        (has(|c| c.is_ascii() && !c.is_ascii_alphanumeric()), 33.0),
        (has(|c| !c.is_ascii()), 64.0),
    ] {
        if found {
            alphabet += size;
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let characters: f64 = password
        .chars()
        .map(|c| if seen.insert(c) { 1.0 } else { 0.5 })
        .sum();
    characters * f64::log2(f64::max(alphabet, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_belong_to_the_better_level() {
        for (bits, level) in [
            (0.0, Level::VeryWeak),
            (39.9, Level::VeryWeak),
            (40.0, Level::Weak),
            (64.0, Level::Fair),
            (80.0, Level::Good),
            (111.9, Level::Good),
            (112.0, Level::VeryGood),
        ] {
            assert_eq!(Level::of(bits), level, "{bits}");
        }
    }

    #[test]
    fn only_an_empty_password_has_no_bits() {
        assert_eq!(Strength::of_typed(""), Strength::NONE);
        assert!(Strength::of_typed("a").bits >= 1);
    }
}
