//! Names that the original takes for one although they are different.
//!
//! The original keeps the fields, the attachments and the custom data of an
//! entry in lists that are sorted by name, and it compares the names as the
//! language of the system sorts them. In that order "Straße.pdf" and
//! "Strasse.pdf" are the same name. If a file has both, the original reads
//! only the last one, and the other is gone as soon as it saves the file. This
//! program therefore never creates such a pair (KDBX-05, KDBX-12).
//!
//! # What is the same
//!
//! * A letter with its accents in one character and in several, in any order.
//! * ß and ss, æ and ae, œ and oe, þ and th, and ligatures such as ﬁ and
//!   their letters.
//! * A name with one of these and what remains of it if it is cut off after
//!   them, if that is written with ordinary letters: "Fußball" and "Fuss", but
//!   not "Fuß". The original does this only if the longer name comes first in
//!   the file. Here the order makes no difference, because it can change.
//! * Characters that the tables of the system do not list, for example
//!   pictures and the letters of some scripts: some of them count as nothing,
//!   all others as the same.
//! * A few letters and signs that share a place in the tables.
//!
//! Capital and small letters are different, and so are letters with different
//! accents. Of accents only the sum of their weights counts, so several of
//! them can be the same as others.
//!
//! # How reliable this is
//!
//! The rules and the tables here were found by experiments with the original
//! under mono on Linux. The tests with the original (`names.rs`) repeat them
//! with every character. Windows has tables of its own and can decide
//! differently in rare cases. In case of doubt two names count as the same
//! here: that costs the user another name, the opposite an attachment.
//!
//! Some things that nobody writes are not found:
//!
//! * An ß after an s, which the original takes for an ß alone, and three s in
//!   a row, which can be an ß and everything after it.
//! * A name that begins with a ligature or has several, and has characters that
//!   count as nothing or marks that repeat a letter: the original can miss some
//!   of the letters after it.
//! * An accent on the last letter of a ligature. The original takes it for the
//!   letters with and without the accent. Here it is the latter only.
//! * Marks that repeat a letter, unless they follow an English letter or are in
//!   a Japanese, Chinese or Korean word, there at most one after the other and
//!   without an accent.
//! * Accents on signs that are no letters, on Korean syllables and on letters
//!   that have one already in the same character, and Japanese ones on other
//!   scripts.

use unicode_normalization::char::{decompose_canonical, decompose_compatible};

use crate::{
    error::Result,
    memory::push,
    model::{Database, Uuid},
    secret::{SecretBytes, SharedText},
};

/// Whether the original takes two names for the same: because they are equal,
/// or because it does not see their difference.
///
/// With this a user interface can warn while a name is typed. The functions of
/// [`crate::edit`] refuse such names in any case.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn is_same_for_original(left: &str, right: &str) -> Result<bool> {
    if left == right || left.is_ascii() && right.is_ascii() {
        return Ok(left == right);
    }
    let (left, right) = (Seen::new(left)?, Seen::new(right)?);
    Ok(covers(&left, &right.0) || covers(&right, &left.0))
}

/// The entries with different names in their current version that the original
/// takes for the same: of fields or of attachments. These are the ones that
/// the user can change.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn entries_with_similar_names(database: &Database) -> Result<Vec<Uuid>> {
    let mut entries = Vec::new();
    for entry in database.entries() {
        let version = &entry.current;
        let files = version.attachments.iter().map(|file| &file.name);
        if has_similar(version.fields.iter().map(|field| &field.name))? || has_similar(files)? {
            push(&mut entries, entry.uuid())?;
        }
    }
    Ok(entries)
}

fn has_similar<'a>(names: impl Iterator<Item = &'a SharedText>) -> Result<bool> {
    let mut all = Vec::new();
    for name in names {
        push(&mut all, name.expose())?;
    }
    all.sort_unstable();
    all.dedup();
    let mut is_found = false;
    find_similar(&all, |_, _| is_found = true)?;
    Ok(is_found)
}

/// Whether another name is the same as this one or as a beginning of it.
fn covers((seen, ligatures): &(Seen, Vec<usize>), other: &Seen) -> bool {
    let is_ligature = ligatures.binary_search(&other.key.len()).is_ok();
    seen.key.expose().starts_with(other.key.expose()) && seen.covers_beginning(other, is_ligature)
}

/// Finds different names that the original takes for the same.
///
/// A file can have hundreds of megabytes of names, each of which begins with
/// the one before. So only the keys are kept, and names whose letters are known
/// to begin alike are not compared again.
///
/// `names` has no name twice. `found` gets pairs of names. If one name is new
/// and is the same as another, it is in one of the pairs. All pairs with the
/// same first name follow each other, and at least one name of those that are
/// the same is never the first.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(crate) fn find_similar<'t>(
    names: &[&'t str],
    mut found: impl FnMut(&'t str, &'t str),
) -> Result<()> {
    // The usual case.
    if names.iter().all(|name| name.is_ascii()) {
        return Ok(());
    }
    let mut all = Vec::new();
    for name in names {
        push(&mut all, (Seen::new(name)?.0, *name))?;
    }
    // A name comes after all with which it begins. Of names with the same key
    // those come first that can be the same as a longer one.
    all.sort_unstable_by(|(left, _), (right, _)| {
        let keys = left.key.expose().cmp(right.key.expose());
        keys.then(left.is_strict.cmp(&right.is_strict))
    });
    // The names with which the current one begins, each a beginning of the
    // next. There are no more of them than the name has letters.
    let mut beginnings: Vec<&(Seen, &str)> = Vec::new();
    for current in &all {
        let (seen, name) = current;
        let key = seen.key.expose();
        while beginnings
            .pop_if(|(before, _)| !key.starts_with(before.key.expose()))
            .is_some()
        {}
        // Without a ligature only one with the same letters can be the same.
        let (ligatures, first) = if seen.has_ligatures && !beginnings.is_empty() {
            (Seen::new(name)?.1, 0)
        } else {
            (Vec::new(), beginnings.len().saturating_sub(1))
        };
        // Both lists are in ascending order.
        let mut ligatures = ligatures.iter().peekable();
        for (before, other) in beginnings.iter().skip(first) {
            let end = before.key.len();
            while ligatures.next_if(|ligature| **ligature < end).is_some() {}
            if seen.covers_beginning(before, ligatures.peek() == Some(&&end)) {
                found(name, other);
            }
        }
        let is_longer = |(last, _): &&(Seen, &str)| last.key.len() < key.len();
        if beginnings.last().is_none_or(is_longer) {
            push(&mut beginnings, current)?;
        }
    }
    Ok(())
}

/// What the original sees of a name.
#[derive(Default)]
struct Seen {
    /// The letters, each followed by the byte 255 and the weight of its
    /// accents if it has any. That byte is in no text. The names of ASCII
    /// characters are their own keys.
    key: SecretBytes,
    /// Whether the name has characters that are not in the key.
    has_unlisted: bool,
    /// Whether the name ends in a ligature by which the original recognises
    /// it: "Fuß" is another name than "Fußball", unlike "Fuss".
    is_strict: bool,
    /// Whether the name has a ligature. Where they end is not kept: it takes
    /// many times the memory of the name.
    has_ligatures: bool,
}

impl Seen {
    /// Also returns where in the key the letters of a ligature end.
    fn new(name: &str) -> Result<(Self, Vec<usize>)> {
        let mut reader = Reader::default();
        for character in name.chars() {
            reader.add(character)?;
        }
        let ends_in_ligature = reader.in_ligature;
        reader.finish_letter()?;
        let mut seen = reader.seen;
        // It does not recognise the ligature if that is all there is, or if
        // there are characters that it skips.
        let is_ligature = name.chars().nth(1).is_none();
        seen.is_strict = ends_in_ligature && !is_ligature && !seen.has_unlisted;
        seen.has_ligatures = !reader.ligatures.is_empty();
        Ok((seen, reader.ligatures))
    }

    /// Whether a name with whose letters this one begins is the same.
    /// `is_ligature` says whether a ligature ends there in this one.
    fn covers_beginning(&self, beginning: &Seen, is_ligature: bool) -> bool {
        self.key.len() == beginning.key.len()
            || is_ligature && (!beginning.is_strict || self.has_unlisted)
    }
}

/// Reads a name as the original does.
#[derive(Default)]
struct Reader {
    /// Everything before the last letter.
    seen: Seen,
    /// Where in its key the letters of a ligature end.
    ligatures: Vec<usize>,
    /// The last letter. The accents after it belong to it.
    letter: Option<char>,
    /// The syllable in one character to which that letter belongs.
    syllable: Option<char>,
    /// Sum of the weights of its accents. It is a byte in the original too.
    accents: u8,
    /// Whether the last letter is from a ligature. Accents do not count then.
    in_ligature: bool,
}

impl Reader {
    /// Adds a character of the name.
    fn add(&mut self, character: char) -> Result<()> {
        if character.is_ascii() {
            return self.add_letter(character);
        }
        if let Some(weight) = weight(character) {
            // An accent without a letter counts in rare cases only.
            if self.letter.is_some() && !self.in_ligature {
                self.add_accent(weight);
            }
            return Ok(());
        }
        if let Some(letters) = letters_of(character) {
            self.add_all(letters)?;
            self.in_ligature = true;
            return Ok(());
        }
        if let Some(same) = same_as(character) {
            return self.add_all(same);
        }
        match character {
            // Marks that repeat the letter before, for example a long vowel.
            'ー' | 'ｰ' | 'ヽ' | 'ヾ' | 'ゝ' | 'ゞ' | '〱' | '〲' | '\u{FE7C}' | '\u{FE7D}' => {
                self.repeat_letter(0)
            }
            '々' => {
                let is_letter = self.letter.is_some_and(char::is_alphanumeric);
                self.repeat_letter(if is_letter { 3 } else { 0 })
            }
            // Control characters, the soft hyphen, the space without a width
            // and the choice between forms of a character count for the
            // original, but nobody sees them. What repeats or changes a letter
            // does it with them.
            '\u{80}'..='\u{9F}' | '\u{AD}' | '\u{200B}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}' => {
                self.seen.has_unlisted = true;
                self.finish_letter()
            }
            // In one character the second voicing mark weighs twice as much as
            // the first, in two characters both weigh the same.
            'ぱ' | 'ぴ' | 'ぷ' | 'ぺ' | 'ぽ' | 'パ' | 'ピ' | 'プ' | 'ペ' | 'ポ' => self
                .add_parts(character, |character, add| {
                    decompose_canonical(character, &mut *add);
                    add('\u{309A}');
                }),
            _ if is_unlisted(character) => {
                self.seen.has_unlisted = true;
                Ok(())
            }
            // Forms of Arabic letters. Some stand on a space.
            '\u{FE70}'..='\u{FEFC}' => self.add_parts(character, |character, add| {
                decompose_compatible(character, |part| {
                    if part != ' ' {
                        add(part);
                    }
                });
            }),
            // Syllables of Indian scripts and of Korean. A mark that repeats
            // the last letter repeats all of them.
            '\u{900}'..='\u{DFF}' | '가'..='힣' => {
                self.add_parts(character, |character, add| {
                    decompose_canonical(character, add);
                })?;
                self.syllable = Some(character);
                Ok(())
            }
            // Greek letters with the accent of today, which is no acute accent
            // to the original.
            '\u{386}'
            | '\u{388}'..='\u{38A}'
            | '\u{38C}'
            | '\u{38E}'
            | '\u{38F}'
            | '\u{3AC}'..='\u{3AF}'
            | '\u{3CC}'..='\u{3CE}' => self.add_parts(character, |character, add| {
                decompose_canonical(character, |part| {
                    add(if part == '\u{301}' { '\u{30D}' } else { part });
                });
            }),
            // Letters in a circle.
            '\u{24B6}'..='\u{24E9}' => self.add_parts(character, |character, add| {
                decompose_compatible(character, &mut *add);
                add('\u{20DD}');
            }),
            _ => self.add_parts(character, |character, add| {
                decompose_canonical(character, add);
            }),
        }
    }

    /// Adds the parts of a character, or the character if it has none.
    fn add_parts(
        &mut self,
        character: char,
        take_apart: impl FnOnce(char, &mut dyn FnMut(char)),
    ) -> Result<()> {
        let mut result = Ok(());
        take_apart(character, &mut |part| {
            if result.is_ok() {
                result = if part == character {
                    self.add_letter(part)
                } else {
                    self.add(part)
                };
            }
        });
        result
    }

    fn add_all(&mut self, characters: &str) -> Result<()> {
        characters.chars().try_for_each(|part| self.add(part))
    }

    /// Adds the last letter or syllable again with an accent. Without one such
    /// a mark counts as nothing.
    fn repeat_letter(&mut self, accent: u8) -> Result<()> {
        match (self.syllable, self.letter) {
            (Some(syllable), _) => self.add(syllable)?,
            (None, Some(letter)) => self.add_letter(letter)?,
            (None, None) => {
                self.seen.has_unlisted = true;
                return Ok(());
            }
        }
        self.add_accent(accent);
        Ok(())
    }

    fn add_accent(&mut self, weight: u8) {
        // The original has no byte for a letter without accents, and that is
        // what this sum looks like to it.
        self.accents = match self.accents.wrapping_add(weight) {
            254 => 0,
            sum => sum,
        };
    }

    fn add_letter(&mut self, letter: char) -> Result<()> {
        self.finish_letter()?;
        self.letter = Some(letter);
        Ok(())
    }

    /// Writes the last letter and its accents into the key.
    fn finish_letter(&mut self) -> Result<()> {
        let letter = self.letter.take();
        self.syllable = None;
        let key = &mut self.seen.key;
        if let Some(letter) = letter {
            key.extend(letter.encode_utf8(&mut [0; 4]).as_bytes())?;
        }
        let accents = one_of_sums(letter, core::mem::take(&mut self.accents));
        if accents != 0 {
            key.extend(&[0xFF, accents])?;
        }
        if core::mem::take(&mut self.in_ligature) {
            push(&mut self.ligatures, key.len())?;
        }
        Ok(())
    }
}

/// Puts sums of accents together that are the same for some letter.
///
/// A letter with two accents in one character has another sum in the original
/// than its parts. Other systems see no difference between these forms, and
/// some of them write names in parts. So both sums have to be the same here,
/// and with them everything that the original takes for one of the two.
fn one_of_sums(letter: Option<char>, sum: u8) -> u8 {
    match sum {
        // The accent of today and the acute accent.
        3 if matches!(letter, Some('Α'..='ω')) => 12,
        204 => 0,
        27 => 26,
        185 => 65,
        98 | 201 => 83,
        95 => 93,
        80 => 78,
        94 => 90,
        101 => 103,
        100 | 104 => 102,
        107 | 108 => 105,
        147 => 7,
        168 => 164,
        other => other,
    }
}

/// The letters that the original sees in a ligature.
fn letters_of(ligature: char) -> Option<&'static str> {
    Some(match ligature {
        'ß' => "ss",
        'æ' | 'ǣ' | 'ǽ' => "ae",
        'Æ' | 'Ǣ' | 'Ǽ' => "AE",
        'œ' => "oe",
        'Œ' => "OE",
        'þ' => "th",
        'Þ' => "TH",
        'ĳ' => "ij",
        'Ĳ' => "IJ",
        'ǆ' => "dz\u{30C}",
        'ǅ' => "Dz\u{30C}",
        'Ǆ' => "DZ\u{30C}",
        'ǳ' => "dz",
        'ǲ' => "Dz",
        'Ǳ' => "DZ",
        'ǉ' => "lj",
        'ǈ' => "Lj",
        'Ǉ' => "LJ",
        'ǌ' => "nj",
        'ǋ' => "Nj",
        'Ǌ' => "NJ",
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' | 'ﬆ' => "st",
        // Yiddish.
        '\u{5F0}' => "\u{5D5}\u{5D5}",
        '\u{5F1}' => "\u{5D5}\u{5D9}",
        '\u{5F2}' => "\u{5D9}\u{5D9}",
        _ => return None,
    })
}

/// What the original takes a character for, if Unicode has no rule for it.
fn same_as(character: char) -> Option<&'static str> {
    Some(match character {
        '⅟' => "1",
        // These have an accent of their own, as light as the voicing mark of
        // Japanese.
        'ϒ' => "Υ\u{3099}",
        'ℂ' => "C\u{3099}",
        'ℍ' => "H\u{3099}",
        'ℎ' => "h\u{3099}",
        'ℕ' => "N\u{3099}",
        'ℙ' => "P\u{3099}",
        'ℚ' => "Q\u{3099}",
        'ℝ' => "R\u{3099}",
        'ℤ' => "Z\u{3099}",
        'ℐ' => "I\u{3099}\u{3099}",
        'ℒ' => "L\u{3099}\u{3099}",
        'ℓ' => "l\u{3099}\u{3099}",
        'ℛ' => "R\u{3099}\u{3099}",
        'ℑ' => "I\u{3099}\u{3099}\u{3099}",
        'ℜ' => "R\u{3099}\u{3099}\u{3099}",
        'ℬ' => "B",
        'ℭ' => "C",
        'ƍ' => "d",
        'ℇ' | 'ℰ' | 'Ǝ' => "E",
        'ℯ' | 'ǝ' => "e",
        'ℱ' => "F",
        'ℊ' => "g",
        'ℋ' | 'ℌ' => "H",
        'ƚ' => "l",
        'ℳ' => "M",
        'Ɵ' => "O",
        'ℴ' => "o",
        'ſ' => "s",
        '℥' | 'ℨ' => "Z",
        'Ƌ' => "Đ",
        'ƌ' => "đ",
        'Ɖ' => "Ɔ",
        'Ɩ' => "Ɣ",
        'ʅ' => "ƨ",
        'ɸ' => "ƪ",
        'Ỷ' => "Ƴ",
        'ỷ' => "ƴ",
        'ɒ' => "ɑ",
        'ɜ' | 'ʚ' => "ə",
        'ɝ' => "ɚ",
        'ɧ' => "ɦ",
        // The Cyrillic palochka and the Ukrainian I.
        '\u{4C0}' => "\u{406}",
        'ة' => "ت",
        // Letters of Gurmukhi and Gujarati.
        '\u{A33}' => "\u{A32}",
        '\u{A36}' => "\u{A38}",
        '\u{A81}' => "\u{AB3}",
        '⊝' => "⊜",
        '︳' => "␀",
        '︴' => "␁",
        'ゖ' | 'ゟ' | '゠' | 'ヿ' => "ゕ",
        'ㅱ' => "ㅮ",
        '㈜' => "㈖",
        '㉵' => "㉧",
        '㉶' => "㉨",
        '㉷' => "㉩",
        '㉸' => "㉪",
        '㉹' => "㉫",
        '㉺' => "㉬",
        '㉻' => "㉭",
        // Old Korean letters, each like the last syllable before it.
        '\u{1113}'..='\u{1116}' => "닣",
        '\u{1117}' => "딯",
        '\u{1118}'..='\u{111B}' => "맇",
        '\u{111C}' | '\u{111D}' => "밓",
        '\u{111E}'..='\u{1120}' => "빟",
        '\u{1121}'..='\u{112C}' => "삫",
        '\u{112D}'..='\u{1133}' => "싷",
        '\u{1134}'..='\u{1140}' => "앃",
        '\u{1141}'..='\u{114C}' => "잏",
        '\u{114D}' => "짛",
        '\u{114E}'..='\u{1151}' => "찧",
        '\u{1152}'..='\u{1155}' => "칳",
        '\u{1156}' | '\u{1157}' => "핗",
        '\u{1158}' | '\u{1159}' | '\u{115F}' => "힣",
        '\u{11D8}' => "\u{11B6}",
        _ => return None,
    })
}

/// How much an accent or another sign on a letter counts, or `None` for
/// everything that is no such sign.
fn weight(part: char) -> Option<u8> {
    let part = u16::try_from(u32::from(part)).ok()?;
    let (marks, _) = MARKS.as_chunks::<3>();
    let after = marks.partition_point(|[first, ..]| *first <= part);
    let [first, last, weight] = marks.get(after.checked_sub(1)?)?;
    let weight = weight.checked_add(part.checked_sub(*first)?)?;
    (part <= *last).then(|| u8::try_from(weight).ok()).flatten()
}

/// Whether the tables of the original have no place for a character. Here all
/// of these characters count as nothing. For the original a part of them
/// counts, and each as the same: one beyond the first 65,536 like two others.
fn is_unlisted(character: char) -> bool {
    let Ok(character) = u16::try_from(u32::from(character)) else {
        return true;
    };
    let before = UNLISTED.partition_point(|limit| *limit <= character);
    before % 2 == 1
}

/// Signs on letters: the first and the last of a row and the weight of the
/// first. Every further one weighs one more.
const MARKS: &[u16] = &[
    0x2B9, 0x2BA, 183, 0x2C2, 0x2C5, 122, 0x2CE, 0x2CF, 126, 0x2D2, 0x2D3, 130, 0x2D4, 0x2D7, 80,
    0x2DE, 0x2DE, 132, 0x2E5, 0x2E9, 134, 0x300, 0x300, 13, 0x301, 0x301, 12, 0x302, 0x302, 16,
    0x303, 0x303, 23, 0x304, 0x304, 21, 0x305, 0x305, 62, 0x306, 0x306, 19, 0x307, 0x307, 14,
    0x308, 0x308, 17, 0x309, 0x309, 185, 0x30A, 0x30A, 24, 0x30B, 0x30B, 27, 0x30C, 0x30C, 18,
    0x30D, 0x30D, 3, 0x30E, 0x326, 65, 0x327, 0x327, 26, 0x328, 0x328, 25, 0x329, 0x334, 90, 0x335,
    0x335, 28, 0x336, 0x336, 28, 0x337, 0x338, 186, 0x339, 0x341, 103, 0x342, 0x343, 188, 0x344,
    0x344, 20, 0x345, 0x345, 190, 0x346, 0x348, 116, 0x483, 0x486, 148, 0x559, 0x55A, 152, 0x591,
    0x5A1, 3, 0x5A3, 0x5B9, 21, 0x5BB, 0x5BD, 45, 0x5BF, 0x5C2, 48, 0x711, 0x711, 154, 0x730,
    0x731, 159, 0x732, 0x732, 148, 0x733, 0x734, 161, 0x735, 0x735, 149, 0x736, 0x737, 163, 0x738,
    0x739, 150, 0x73A, 0x73B, 165, 0x73C, 0x73C, 152, 0x73D, 0x73E, 167, 0x73F, 0x73F, 153, 0x740,
    0x742, 141, 0x743, 0x746, 155, 0x747, 0x748, 144, 0x749, 0x74A, 169, 0x7A6, 0x7B0, 172, 0x93C,
    0x93C, 6, 0x951, 0x951, 10, 0x952, 0x952, 12, 0x953, 0x953, 14, 0x954, 0x954, 16, 0x962, 0x963,
    191, 0x981, 0x981, 3, 0x9BC, 0x9BC, 4, 0x9C1, 0x9C4, 5, 0x9CD, 0x9CD, 9, 0x9E2, 0x9E3, 10,
    0xA02, 0xA02, 4, 0xA3C, 0xA3C, 4, 0xA4D, 0xA4D, 3, 0xA70, 0xA70, 14, 0xA71, 0xA71, 6, 0xABC,
    0xABC, 11, 0xABD, 0xABD, 3, 0xB01, 0xB01, 3, 0xB3C, 0xB3C, 4, 0xB3F, 0xB3F, 5, 0xB41, 0xB43, 6,
    0xB4D, 0xB4D, 9, 0xC55, 0xC56, 11, 0xCD5, 0xCD6, 4, 0xD41, 0xD43, 3, 0xD4D, 0xD4D, 6, 0xE48,
    0xE4B, 3, 0xE4D, 0xE4D, 7, 0xEB1, 0xEB1, 3, 0xEB4, 0xEB9, 4, 0xEBB, 0xEBC, 10, 0xEC8, 0xECD,
    12, 0x20D0, 0x20DC, 221, 0x20DD, 0x20E1, 236, 0x302A, 0x302D, 7, 0x302E, 0x302F, 193, 0x3099,
    0x3099, 1, 0x309A, 0x309A, 1, 0x309B, 0x309B, 1, 0x309C, 0x309C, 1, 0xFB1E, 0xFB1E, 195,
    0xFF9E, 0xFF9F, 1,
];

/// Characters without a place in the tables: the first of a range, the first
/// after it, the first of the next range and so on.
const UNLISTED: &[u16] = &[
    0x1F6, 0x1FA, 0x218, 0x250, 0x2A9, 0x2B0, 0x2C8, 0x2C9, 0x2CC, 0x2CE, 0x2DF, 0x2E0, 0x2EA,
    0x300, 0x349, 0x374, 0x376, 0x37A, 0x37B, 0x37E, 0x37F, 0x384, 0x387, 0x388, 0x38B, 0x38C,
    0x38D, 0x38E, 0x3A2, 0x3A3, 0x3CF, 0x3D0, 0x3D7, 0x3DA, 0x3F3, 0x401, 0x40D, 0x40E, 0x450,
    0x451, 0x45D, 0x45E, 0x487, 0x490, 0x4C1, 0x4C2, 0x4C3, 0x4C4, 0x4C5, 0x4C8, 0x4C9, 0x531,
    0x557, 0x559, 0x560, 0x561, 0x587, 0x589, 0x58A, 0x591, 0x5A2, 0x5A3, 0x5BA, 0x5BB, 0x5C4,
    0x5D0, 0x5EB, 0x5F0, 0x5F5, 0x60C, 0x60D, 0x61B, 0x61C, 0x61F, 0x620, 0x621, 0x63B, 0x641,
    0x653, 0x660, 0x66D, 0x670, 0x673, 0x674, 0x6D6, 0x6F0, 0x6FA, 0x700, 0x70E, 0x710, 0x72D,
    0x730, 0x74B, 0x780, 0x7B1, 0x901, 0x904, 0x905, 0x93A, 0x93C, 0x94E, 0x950, 0x955, 0x958,
    0x971, 0x981, 0x984, 0x985, 0x98D, 0x98F, 0x991, 0x993, 0x9A9, 0x9AA, 0x9B1, 0x9B2, 0x9B3,
    0x9B6, 0x9BA, 0x9BC, 0x9BD, 0x9BE, 0x9C5, 0x9C7, 0x9C9, 0x9CB, 0x9CE, 0x9D7, 0x9D8, 0x9DC,
    0x9DE, 0x9DF, 0x9E4, 0x9E6, 0x9FB, 0xA02, 0xA03, 0xA05, 0xA0B, 0xA0F, 0xA11, 0xA13, 0xA29,
    0xA2A, 0xA31, 0xA32, 0xA34, 0xA35, 0xA37, 0xA38, 0xA3A, 0xA3C, 0xA3D, 0xA3E, 0xA43, 0xA47,
    0xA49, 0xA4B, 0xA4E, 0xA59, 0xA5D, 0xA5E, 0xA5F, 0xA66, 0xA75, 0xA81, 0xA84, 0xA85, 0xA8C,
    0xA8D, 0xA8E, 0xA8F, 0xA92, 0xA93, 0xAA9, 0xAAA, 0xAB1, 0xAB2, 0xAB4, 0xAB5, 0xABA, 0xABC,
    0xAC6, 0xAC7, 0xACA, 0xACB, 0xACE, 0xAD0, 0xAD1, 0xAE0, 0xAE1, 0xAE6, 0xAF0, 0xB01, 0xB04,
    0xB05, 0xB0D, 0xB0F, 0xB11, 0xB13, 0xB29, 0xB2A, 0xB31, 0xB32, 0xB34, 0xB36, 0xB3A, 0xB3C,
    0xB44, 0xB47, 0xB49, 0xB4B, 0xB4E, 0xB57, 0xB58, 0xB5C, 0xB5E, 0xB5F, 0xB62, 0xB66, 0xB71,
    0xB82, 0xB84, 0xB85, 0xB8B, 0xB8E, 0xB91, 0xB92, 0xB96, 0xB99, 0xB9B, 0xB9C, 0xB9D, 0xB9E,
    0xBA0, 0xBA3, 0xBA5, 0xBA8, 0xBAB, 0xBAE, 0xBB6, 0xBB7, 0xBBA, 0xBBE, 0xBC3, 0xBC6, 0xBC9,
    0xBCA, 0xBCD, 0xBD7, 0xBD8, 0xBE7, 0xBF3, 0xC01, 0xC04, 0xC05, 0xC0D, 0xC0E, 0xC11, 0xC12,
    0xC29, 0xC2A, 0xC34, 0xC35, 0xC3A, 0xC3E, 0xC45, 0xC46, 0xC49, 0xC4A, 0xC4E, 0xC55, 0xC57,
    0xC60, 0xC62, 0xC66, 0xC70, 0xC82, 0xC84, 0xC85, 0xC8D, 0xC8E, 0xC91, 0xC92, 0xCA9, 0xCAA,
    0xCB4, 0xCB5, 0xCBA, 0xCBE, 0xCC5, 0xCC6, 0xCC9, 0xCCA, 0xCCE, 0xCD5, 0xCD7, 0xCDE, 0xCDF,
    0xCE0, 0xCE2, 0xCE6, 0xCF0, 0xD02, 0xD04, 0xD05, 0xD0D, 0xD0E, 0xD11, 0xD12, 0xD29, 0xD2A,
    0xD3A, 0xD3E, 0xD44, 0xD46, 0xD49, 0xD4A, 0xD4E, 0xD57, 0xD58, 0xD60, 0xD61, 0xD66, 0xD70,
    0xE01, 0xE3B, 0xE3F, 0xE47, 0xE48, 0xE4C, 0xE4D, 0xE5C, 0xE81, 0xE83, 0xE84, 0xE85, 0xE87,
    0xE89, 0xE8A, 0xE8B, 0xE8D, 0xE8E, 0xE94, 0xE98, 0xE99, 0xEA0, 0xEA1, 0xEA4, 0xEA5, 0xEA6,
    0xEA7, 0xEA8, 0xEAA, 0xEAC, 0xEAD, 0xEBA, 0xEBB, 0xEBE, 0xEC0, 0xEC5, 0xEC6, 0xEC7, 0xEC8,
    0xECE, 0xED0, 0xEDA, 0xEDC, 0xEDE, 0x10A0, 0x10C6, 0x10D0, 0x10F7, 0x10FB, 0x10FC, 0x1100,
    0x115A, 0x115F, 0x11A3, 0x11A8, 0x11FA, 0x1E00, 0x1E9B, 0x1EA0, 0x1EFA, 0x2000, 0x200C, 0x2010,
    0x202A, 0x2030, 0x2047, 0x2070, 0x2071, 0x2074, 0x208F, 0x20A0, 0x20AD, 0x20D0, 0x20E2, 0x2100,
    0x2103, 0x2104, 0x2109, 0x210A, 0x2116, 0x2117, 0x2118, 0x2119, 0x2127, 0x2128, 0x2129, 0x212A,
    0x212E, 0x212F, 0x2132, 0x2133, 0x2139, 0x2153, 0x2183, 0x2190, 0x21EB, 0x2200, 0x22F2, 0x2300,
    0x237B, 0x2400, 0x2425, 0x2440, 0x244B, 0x2460, 0x24EB, 0x2500, 0x2596, 0x25A0, 0x25F0, 0x2600,
    0x2614, 0x261D, 0x261E, 0x2620, 0x2670, 0x2701, 0x2705, 0x2706, 0x270A, 0x270C, 0x2728, 0x2729,
    0x274C, 0x274D, 0x274E, 0x274F, 0x2753, 0x2756, 0x2757, 0x2758, 0x275F, 0x2761, 0x2768, 0x2776,
    0x2795, 0x2798, 0x27B0, 0x27B1, 0x27BF, 0x3000, 0x3007, 0x3008, 0x3033, 0x3036, 0x3037, 0x303F,
    0x3040, 0x3041, 0x3097, 0x3099, 0x3100, 0x3105, 0x312D, 0x3131, 0x318F, 0x3192, 0x31A0, 0x3200,
    0x321D, 0x3220, 0x3244, 0x3260, 0x327C, 0x327F, 0x32B1, 0x32D0, 0x32FF, 0x3300, 0x3358, 0x337B,
    0x33DE, 0x4E00, 0x9FA6, 0xAC00, 0xD7A4, 0xF900, 0xFA2E, 0xFB00, 0xFB07, 0xFB1E, 0xFB1F, 0xFE30,
    0xFE45, 0xFE49, 0xFE53, 0xFE54, 0xFE67, 0xFE68, 0xFE6C, 0xFE70, 0xFE73, 0xFE74, 0xFE75, 0xFE76,
    0xFE7E, 0xFE80, 0xFEF5, 0xFF01, 0xFF5F, 0xFF61, 0xFFBF, 0xFFC2, 0xFFC8, 0xFFCA, 0xFFD0, 0xFFD2,
    0xFFD8, 0xFFDA, 0xFFDD, 0xFFE0, 0xFFE7, 0xFFE8, 0xFFEF,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(pairs: &[[&str; 2]], is_same: bool) {
        for [left, right] in pairs {
            for [left, right] in [[left, right], [right, left]] {
                assert_eq!(
                    is_same_for_original(left, right),
                    Ok(is_same),
                    "{left:?} {right:?}"
                );
            }
        }
    }

    #[test]
    fn same_names() {
        check(
            &[
                ["Name", "Name"],
                ["Straße.pdf", "Strasse.pdf"],
                ["Fußball", "Fuss"],
                ["Ærø", "AErø"],
                ["Bücher", "Bu\u{308}cher"],
                ["Ǆ", "D\u{17D}"],
                ["ΐ", "ι\u{308}\u{301}"],
                ["ά", "α\u{301}"],
                ["\u{212B}", "Å"],
                ["mật", "ma\u{323}\u{302}t"],
                ["a\u{302}\u{323}", "a\u{323}\u{302}"],
                ["ガ", "カ\u{3099}"],
                ["한", "\u{1112}\u{1161}\u{11AB}"],
                ["a\u{AD}b\u{200B}", "ab"],
                ["ℌ", "H"],
                ["Bank 🔑", "Bank 🏦"],
                ["Bank 🔑", "Bank "],
                ["አበ", "በአ"],
                ["ー", ""],
                ["aー", "aa"],
                ["가ー", "가가"],
                ["\u{FE8F}", "ب"],
                ["\u{24D0}", "a\u{20DD}"],
            ],
            true,
        );
    }

    #[test]
    fn different_names() {
        check(
            &[
                ["", "a"],
                ["PIN", "Pin"],
                ["STRASSE", "Straße"],
                ["STRASSE", "STRAßE"],
                ["Fußball", "Fuß"],
                ["Fußball", "Fußpilz"],
                ["Fußball", "Fus"],
                ["Bär", "Bar"],
                ["Bär", "Baer"],
                ["è", "é"],
                ["ø", "o"],
                ["mật", "mất"],
                ["й", "и"],
                ["パス", "バス"],
                ["中文", "中国"],
                ["한글", "한국"],
                ["…", "..."],
                ["a b", "a\u{A0}b"],
            ],
            false,
        );
    }

    /// Every character has a key, and none needs more than a few steps.
    #[test]
    fn every_character_is_read() {
        for character in '\0'..=char::MAX {
            let (seen, _) = Seen::new(character.encode_utf8(&mut [0; 4])).unwrap();
            assert!(seen.key.len() <= 16, "{character:?}");
        }
    }

    #[test]
    fn the_tables_are_sorted() {
        assert!(UNLISTED.is_sorted_by(|left, right| left < right));
        let (marks, rest) = MARKS.as_chunks::<3>();
        assert!(rest.is_empty());
        assert!(marks.is_sorted_by(|[_, last, _], [first, ..]| last < first));
        assert!(marks.iter().all(|[first, last, _]| first <= last));
    }

    fn similar(names: &[&str]) -> Vec<String> {
        let mut found = Vec::new();
        find_similar(names, |name, other| found.push(format!("{name}={other}"))).unwrap();
        found
    }

    #[test]
    fn similar_names_are_found_in_lists() {
        assert_eq!(similar(&[]), [""; 0]);
        assert_eq!(similar(&["ss", "SS", "s", "sss"]), [""; 0]);
        assert_eq!(similar(&["Maß", "Mass", "Masse", "Mas"]), ["Maß=Mass"]);
        // Each of the longer names is the same as the short one, but they are
        // not the same as each other.
        let names = ["Fußpilz", "Fuß", "Fuss", "Fußball", "Fussball"];
        assert_eq!(
            similar(&names),
            [
                "Fuß=Fuss",
                "Fußball=Fuss",
                "Fussball=Fußball",
                "Fußpilz=Fuss"
            ]
        );
        assert_eq!(similar(&["Fußpilz", "Fuß", "Fußball"]), [""; 0]);
    }

    /// The search in a list and the comparison of two names agree, for all
    /// names from a few letters.
    #[test]
    fn a_list_is_judged_like_its_pairs() {
        let mut names = vec![String::new()];
        let mut start = 0;
        for _ in 0..3 {
            let end = names.len();
            for number in start..end {
                for letter in ['s', 'ß', 'ﬀ', 'f', '\u{308}', '🔑'] {
                    names.push(format!("{}{letter}", names[number]));
                }
            }
            start = end;
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut in_pairs = std::collections::BTreeSet::new();
        find_similar(&names, |name, other| {
            assert_eq!(is_same_for_original(name, other), Ok(true));
            in_pairs.extend([name, other]);
        })
        .unwrap();
        for name in &names {
            let mut has_same = false;
            for other in names.iter().filter(|other| *other != name) {
                let is_same = is_same_for_original(name, other).unwrap();
                assert_eq!(similar(&[name, other]).len(), usize::from(is_same));
                has_same |= is_same;
            }
            assert_eq!(in_pairs.contains(name), has_same, "{name:?}");
        }
    }

    /// A file can have very many names that are the same, or each of which
    /// begins with the one before.
    #[test]
    fn many_similar_names_are_no_problem() {
        let pictures: Vec<String> = ('\u{1F300}'..'\u{1F700}').map(String::from).collect();
        let pictures: Vec<String> = pictures
            .iter()
            .flat_map(|left| {
                pictures
                    .iter()
                    .take(100)
                    .map(move |right| format!("{left}{right}"))
            })
            .collect();
        let names: Vec<&str> = pictures.iter().map(String::as_str).collect();
        let mut count = 0;
        find_similar(&names, |_, _| count += 1).unwrap();
        assert_eq!(count, names.len() - 1);

        let longest = "ß".repeat(2000);
        let names = longest
            .char_indices()
            .map(|(end, _)| longest.get(..end).unwrap());
        let names: Vec<&str> = names.skip(1).collect();
        find_similar(&names, |_, _| count += 1).unwrap();
        assert!(count > names.len());
    }
}
