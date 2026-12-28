//! Texts without the differences that a search ignores.
//!
//! Two texts are the same for the search if their folded forms are. Folding
//! does the following with every character:
//!
//! 1. It is taken apart into its simplest parts by the tables of Unicode
//!    (compatibility decomposition, NFKD): a letter and its accents become
//!    separate, a ligature or a wide letter becomes the ordinary letters.
//! 2. Accents are dropped. Signs that make another sound of a letter stay:
//!    the voicing marks of Japanese, the signs of Indian scripts and the tone
//!    marks of Thai and Lao. Characters that nobody can see are dropped too.
//! 3. Capital letters become small.
//! 4. Letters that Unicode does not take apart but that people type with
//!    ordinary ones are replaced: ß by ss, æ by ae, ø by o, ł by l, the
//!    Turkish ı by i, and so on. The two forms of the small sigma are one.
//!
//! The rules do not depend on the language of the device, so the same search
//! finds the same entries everywhere. For that a Turkish i, dotless or not,
//! is just an i.

use unicode_normalization::char::{canonical_combining_class, decompose_compatible};

use crate::{error::Result, secret::SecretBytes};

/// The folded form of a text, for lists in which `Ä` comes beside `a` and not
/// after `z`.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn fold(text: &str) -> Result<SecretBytes> {
    let mut folded = SecretBytes::new();
    fold_into(&mut folded, text)?;
    Ok(folded)
}

/// Appends the folded form of a text.
pub(super) fn fold_into(folded: &mut SecretBytes, text: &str) -> Result<()> {
    let mut rest = text;
    while !rest.is_empty() {
        // Most characters are English letters, for which there is a short
        // way.
        let end = rest.bytes().position(|byte| !byte.is_ascii());
        let (ascii, other) = rest
            .split_at_checked(end.unwrap_or(rest.len()))
            .unwrap_or((rest, ""));
        let start = folded.len();
        folded.extend(ascii.as_bytes())?;
        if let Some(new) = folded.expose_mut().get_mut(start..) {
            new.make_ascii_lowercase();
        }
        let mut characters = other.chars();
        if let Some(character) = characters.next() {
            fold_character(folded, character)?;
        }
        rest = characters.as_str();
    }
    Ok(())
}

/// Appends the folded form of a character.
fn fold_character(folded: &mut SecretBytes, character: char) -> Result<()> {
    let mut result = Ok(());
    decompose_compatible(character, |part| {
        if result.is_ok() && !is_ignored(part) {
            result = append(folded, part);
        }
    });
    result
}

/// Appends a part of a character in small letters.
fn append(folded: &mut SecretBytes, part: char) -> Result<()> {
    let mut bytes = [0; 4];
    for small in part.to_lowercase() {
        let text = match small {
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            'þ' => "th",
            'ø' => "o",
            'ð' | 'đ' => "d",
            'ł' => "l",
            'ħ' => "h",
            'ŧ' => "t",
            'ı' => "i",
            'ς' => "σ",
            other => other.encode_utf8(&mut bytes),
        };
        folded.extend(text.as_bytes())?;
    }
    Ok(())
}

/// Whether a character makes no difference: accents and what is invisible.
fn is_ignored(part: char) -> bool {
    match part {
        '\0'..='\u{7F}' => false,
        // Soft hyphen, joiners, marks for the direction of the text, and the
        // selectors for the look of a character.
        '\u{AD}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}' => true,
        // The class says where a mark stands. Strokes through a letter have
        // the class 1, the vowel points of Hebrew, Arabic and Syriac 10 to
        // 36, everything above and below a letter 200 and more. The classes
        // between them belong to signs that change the letter.
        _ => matches!(canonical_combining_class(part), 1 | 10..=36 | 200..=240),
    }
}

#[cfg(test)]
mod tests {
    fn fold(text: &str) -> String {
        String::from_utf8(super::fold(text).unwrap().expose().to_vec()).unwrap()
    }

    #[test]
    fn languages() {
        for (text, folded) in [
            ("Plain Text 1!", "plain text 1!"),
            // German
            ("Grüne & Söhne, Straße", "grune & sohne, strasse"),
            ("STRAẞE", "strasse"),
            // French
            ("Œuvre d'été à Noël, garçon", "oeuvre d'ete a noel, garcon"),
            // Turkish
            ("İSTANBUL Işık ığdır", "istanbul isik igdir"),
            ("Şifre Çağrı", "sifre cagri"),
            // Greek, with both forms of the small sigma
            ("ΟΔΥΣΣΕΎΣ Οδυσσεύς", "οδυσσευσ οδυσσευσ"),
            ("ϐϑϰ ἀρχή", "βθκ αρχη"),
            // Vietnamese
            ("Đường Nguyễn Huệ, Mật khẩu", "duong nguyen hue, mat khau"),
            // Others
            ("Æsir Þór Łódź Ærøskøbing", "aesir thor lodz aeroskobing"),
            ("Привет, ЁЛКА, Йод", "привет, елка, иод"),
            // Vowel points
            ("שָׁלוֹם", "שלום"),
            // Ligatures, wide letters, numbers in circles
            ("ﬁnance ｗｉｄｅ ①", "finance wide 1"),
        ] {
            assert_eq!(fold(text), folded, "{text}");
        }
    }

    #[test]
    fn signs_that_make_another_letter_stay() {
        // Japanese ka and ga, Thai with a tone mark, Hindi with a nukta.
        for (one, other) in [("か", "が"), ("ข่าว", "ขาว"), ("ज", "ज़")] {
            assert_ne!(fold(one), fold(other), "{one}, {other}");
        }
        assert_eq!(fold("が"), fold("か\u{3099}"));
    }

    #[test]
    fn the_spelling_in_code_points_does_not_matter() {
        assert_eq!(fold("é"), fold("e\u{301}"));
        assert_eq!(fold("Ü"), fold("U\u{308}"));
        assert_eq!(fold("key\u{AD}word\u{200B}\u{FEFF}"), "keyword");
        assert_eq!(fold("❤\u{FE0F}"), "❤");
        assert_eq!(fold("한"), fold("\u{1112}\u{1161}\u{11AB}"));
    }

    /// For every character: folding twice changes nothing more, and capital
    /// and small letters give the same.
    #[test]
    fn every_character_is_folded_completely() {
        let mut different = Vec::new();
        for character in '\0'..=char::MAX {
            let folded = fold(&character.to_string());
            assert_eq!(fold(&folded), folded, "{character:?}");
            let upper: String = character.to_uppercase().collect();
            let lower: String = character.to_lowercase().collect();
            assert_eq!(fold(&lower), folded, "{character:?}");
            if fold(&upper) != folded {
                different.push(character);
            }
        }
        // Greek letters with an iota below, whose capital form has the iota
        // beside it, two old ligatures, and letter forms of old Church
        // Slavonic, which share their capitals with today's letters.
        let expected = |c: &char| matches!(c, '\u{345}' | '\u{1F80}'..='\u{1FFC}' | 'ŉ' | 'և' | '\u{1C80}'..='\u{1C88}');
        different.retain(|c| !expected(c));
        assert_eq!(different, []);
    }
}
