//! The encoding of names of computers with other letters than the English
//! ones (RFC 3492). Only the direction that is needed: from the letters to
//! the encoded form.

const BASE: u32 = 36;
const T_MIN: u32 = 1;
const T_MAX: u32 = 26;
const SKEW: u32 = 38;
const DAMP: u32 = 700;
const INITIAL_BIAS: u32 = 72;
const INITIAL_N: u32 = 0x80;

/// Encodes a text (RFC 3492, section 6.3), or gives `None` if a number gets
/// too large, which no valid name reaches.
///
/// The work grows with the square of the length. The caller limits it.
pub(super) fn encode(text: &str) -> Option<String> {
    let mut encoded: String = text.chars().filter(char::is_ascii).collect();
    let basic = u32::try_from(encoded.len()).ok()?;
    if basic > 0 {
        encoded.push('-');
    }
    let total = u32::try_from(text.chars().count()).ok()?;
    let (mut n, mut delta, mut bias) = (INITIAL_N, 0_u32, INITIAL_BIAS);
    let mut handled = basic;
    while handled < total {
        let next = text
            .chars()
            .map(u32::from)
            .filter(|point| *point >= n)
            .min()?;
        let steps = next.checked_sub(n)?.checked_mul(handled.checked_add(1)?)?;
        delta = delta.checked_add(steps)?;
        n = next;
        for point in text.chars().map(u32::from) {
            if point < n {
                delta = delta.checked_add(1)?;
            }
            if point == n {
                write_number(&mut encoded, delta, bias)?;
                bias = adapt(delta, handled.checked_add(1)?, handled == basic)?;
                delta = 0;
                handled = handled.checked_add(1)?;
            }
        }
        delta = delta.checked_add(1)?;
        n = n.checked_add(1)?;
    }
    Some(encoded)
}

/// Appends a number with digits of varying weight (section 3.3).
fn write_number(encoded: &mut String, mut number: u32, bias: u32) -> Option<()> {
    let mut place = BASE;
    loop {
        let threshold = place.saturating_sub(bias).clamp(T_MIN, T_MAX);
        if number < threshold {
            encoded.push(digit(number)?);
            return Some(());
        }
        let rest = number.checked_sub(threshold)?;
        let base = BASE.checked_sub(threshold)?;
        encoded.push(digit(threshold.checked_add(rest % base)?)?);
        number = rest / base;
        place = place.checked_add(BASE)?;
    }
}

/// The letters stand for 0 to 25, the digits for 26 to 35.
fn digit(value: u32) -> Option<char> {
    char::from_digit(value.checked_add(10)? % BASE, BASE)
        .filter(|_| value < 26)
        .or_else(|| char::from_digit(value.checked_sub(26)?, 10))
}

/// Section 6.1.
fn adapt(delta: u32, points: u32, is_first: bool) -> Option<u32> {
    let mut delta = if is_first { delta / DAMP } else { delta / 2 };
    delta = delta.checked_add(delta / points)?;
    let mut k = 0_u32;
    while delta > (BASE - T_MIN) * T_MAX / 2 {
        delta /= BASE - T_MIN;
        k = k.checked_add(BASE)?;
    }
    let numerator = (BASE - T_MIN + 1).checked_mul(delta)?;
    k.checked_add(numerator / delta.checked_add(SKEW)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 3492, section 7.1, and two everyday names. The capital letters of
    /// the examples are small here, as in names of computers.
    #[test]
    fn examples_of_the_standard() {
        for (text, encoded) in [
            ("bücher", "bcher-kva"),
            ("straße", "strae-oqa"),
            ("ليهمابتكلموشعربي؟", "egbpdaj6bu4bxfgehfvwxn"),
            ("他们为什么不说中文", "ihqwcrb4cv8a8dqg056pqjye"),
            ("他們爲什麽不說中文", "ihqwctvzc91f659drss3x8bo0yb"),
            ("pročprostěnemluvíčesky", "proprostnemluvesky-uyb24dma41a"),
            ("למההםפשוטלאמדבריםעברית", "4dbcagdahymbxekheh6e0a7fei0b"),
            (
                "यहलोगहिन्दीक्योंनहींबोलसकतेहैं",
                "i1baa7eci9glrd9b2ae1bj0hfcgg6iyaf8o0a1dig0cd",
            ),
            (
                "なぜみんな日本語を話してくれないのか",
                "n8jok5ay5dzabd5bym9f0cm5685rrjetr6pdxa",
            ),
            ("3年b組金八先生", "3b-ww4c5e180e575a65lsy2b"),
            ("-> $1.00 <-", "-> $1.00 <--"),
        ] {
            assert_eq!(encode(text).as_deref(), Some(encoded), "{text}");
        }
        assert_eq!(encode("").as_deref(), Some(""));
    }

    #[test]
    fn long_and_wild_texts_do_no_harm() {
        let wild: String = ('\u{80}'..='\u{10FFFF}').step_by(5000).collect();
        assert!(encode(&wild).is_some());
        assert!(encode(&"\u{10FFFF}a".repeat(5000)).is_none());
    }
}
