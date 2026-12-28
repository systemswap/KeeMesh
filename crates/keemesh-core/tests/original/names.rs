//! Names that the original takes for one (KDBX-05, KDBX-12). Whatever it puts
//! together, `keemesh_core::names` has to know.
//!
//! All of this holds for the original under mono, which has tables of its own
//! for the order of characters. Windows has others and can decide differently
//! in rare cases. There these tests can fail without a mistake in this
//! program.

use std::collections::BTreeSet;

use keemesh_core::{
    kdbx::{Attachment, Limits, VariantDictionary, VariantValue},
    model::{AttachedFile, CustomDataItem, Database, Entry, EntryVersion, Field, Unknown, Uuid},
    names::is_same_for_original,
    xml::{self, Remarks},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{
    example::{self, attachment, file},
    maker::Maker,
    support::{default_key, unlock},
    tool::{Original, each},
};

/// Where a name is.
#[derive(Debug, Clone, Copy)]
enum Place {
    Field,
    Attachment,
    CustomData,
}

const PLACES: [Place; 3] = [Place::Field, Place::Attachment, Place::CustomData];

/// What the original has done with lists of names.
struct Saved {
    /// How many of the names are gone.
    lost: usize,
    /// How many would be gone after the rules of this program.
    expected: usize,
    /// Names that it has put together, not all that there are: the one that is
    /// left and the last one that it took for the same.
    pairs: Vec<(String, String)>,
}

impl Place {
    /// An entry with these names. The content of each is its number.
    fn entry(self, names: &[String], contents: &[Attachment]) -> EntryVersion {
        let mut version = EntryVersion::with_uuid(Uuid::new_random().unwrap());
        for (number, name) in names.iter().enumerate() {
            let (name, value) = (name.as_str().into(), number.to_string().into());
            match self {
                Place::Field => version.fields.push(Field {
                    name,
                    value,
                    ..Field::default()
                }),
                Place::Attachment => version.attachments.push(AttachedFile {
                    name,
                    content: contents[number].clone(),
                    unknown: Unknown::default(),
                }),
                Place::CustomData => {
                    let data = version.custom_data.get_or_insert_default();
                    data.items.push(CustomDataItem {
                        key: Some(name),
                        value: Some(value),
                        ..CustomDataItem::default()
                    });
                }
            }
        }
        version
    }

    /// The names of an entry with the numbers of their contents.
    fn names(self, version: &EntryVersion) -> Vec<(&str, usize)> {
        let number = |text: &str| text.parse().unwrap();
        let fields = version.fields.iter();
        let files = version.attachments.iter();
        let items = version.custom_data.iter().flat_map(|data| &data.items);
        match self {
            // The original adds the standard fields. They are empty.
            Place::Field => fields
                .filter(|field| !field.value.is_empty())
                .map(|field| (field.name.expose(), number(field.value.expose())))
                .collect(),
            Place::Attachment => files
                .map(|file| {
                    let content = str::from_utf8(file.content.data().expose()).unwrap();
                    (file.name.expose(), number(content))
                })
                .collect(),
            Place::CustomData => items
                .map(|item| {
                    let value = item.value.as_ref().unwrap();
                    let name = item.key.as_ref().unwrap();
                    (name.expose(), number(value.expose()))
                })
                .collect(),
        }
    }

    /// Lets the original save a database with an entry for every list of
    /// names, and returns what it has done with them.
    fn saved(self, original: &Original, lists: &[Vec<String>]) -> Saved {
        let most = lists.iter().map(Vec::len).max().unwrap_or(0);
        let contents: Vec<_> = match self {
            Place::Attachment => (0..most).map(|n| attachment(&n.to_string())).collect(),
            _ => Vec::new(),
        };
        let mut database = example::database();
        let entries = lists.iter().map(|names| Entry {
            current: self.entry(names, &contents),
            history: None,
        });
        database.root.entries = entries.collect();

        let key = default_key();
        let ours = file(&database);
        let password = format!("-newpw:{}", key.password.as_deref().unwrap());
        let back = original.change(&ours, &key, "ChangeMasterKey", &[&password]);
        let back = back.unwrap_or_else(|error| panic!("{self:?}: {error}"));
        let (_, before) = opened(&ours);
        let (back, after) = opened(&back.data);
        assert_eq!(before.repeated_names, 0);
        assert_eq!(after.repeated_names, 0);
        assert_eq!(back.root.entries.len(), lists.len());

        let mut left = 0;
        let mut pairs = Vec::new();
        for (names, entry) in lists.iter().zip(&back.root.entries) {
            for (name, number) in self.names(&entry.current) {
                left += 1;
                // The name of the first and the content of the last one stay.
                if name != names[number] {
                    pairs.push((name.into(), names[number].clone()));
                }
            }
        }
        Saved {
            lost: lists.iter().map(Vec::len).sum::<usize>() - left,
            expected: usize::try_from(before.similar_names).unwrap(),
            pairs,
        }
    }
}

fn opened(data: &[u8]) -> (Database, Remarks) {
    let (unlocked, _) = unlock(data, &default_key()).unwrap();
    xml::read(&unlocked.payload, &Limits::DESKTOP).unwrap()
}

impl Saved {
    /// Fails if names were put together that are different here. Otherwise
    /// returns how many names count as the same here for no reason.
    fn check(&self) -> usize {
        let missed = self
            .pairs
            .iter()
            .filter(|(left, right)| !is_same_for_original(left, right).unwrap());
        let missed: Vec<_> = missed
            .map(|(left, right)| format!("{} = {}", shown(left), shown(right)))
            .collect();
        let some = missed.iter().take(100).map(String::as_str);
        let some = some.collect::<Vec<_>>().join("\n");
        assert!(missed.is_empty(), "{} missed:\n{some}", missed.len());
        self.expected.saturating_sub(self.lost)
    }
}

/// The name with a number for every character that is not plain.
fn shown(name: &str) -> String {
    let codes = name.chars().filter(|c| !c.is_ascii());
    let codes: Vec<_> = codes.map(|c| format!(" {:X}", u32::from(c))).collect();
    format!("\"{name}\"{}", codes.concat())
}

/// Names that the original puts together.
const SAME: &[[&str; 2]] = &[
    // What people type, and what other systems make of it.
    ["Straße.pdf", "Strasse.pdf"],
    ["Cæsar", "Caesar"],
    ["ÆON", "AEON"],
    ["Cœur", "Coeur"],
    ["Þór", "THór"],
    ["þing", "thing"],
    ["o\u{FB03}ce", "office"],
    ["Schlu\u{FB02}", "Schlufl"],
    ["\u{133}s", "ijs"],
    ["Bücher", "Bu\u{308}cher"],
    ["Ångström", "A\u{30A}ngstro\u{308}m"],
    ["100 \u{212A}", "100 K"],
    ["50 \u{2126}", "50 Ω"],
    ["ガス", "カ\u{3099}ス"],
    ["a\u{323}\u{302}", "a\u{302}\u{323}"],
    ["ab", "a\u{200D}b"],
    ["\u{FEFF}a", "a"],
    ["ſ", "s"],
    // The rest of the longer name is not seen if it comes first.
    ["Fußball", "Fuss"],
    ["Straße", "Strass"],
    ["Cæsar", "Cae"],
    ["o\u{FB03}ce", "offi"],
    ["Þór", "Þ"],
    // Pictures and scripts that its tables do not have.
    ["Bank 🔑", "Bank 🏦"],
    ["🔑🔒", "🔒🔑"],
    ["𠀀", "𠀁"],
    ["አበ", "በአ"],
    ["က", "ခ"],
    ["✅", "❌"],
    ["ὁ", "ἡ"],
    // Marks that repeat the letter before.
    ["aー", "aa"],
    ["ßー", "ßs"],
    ["가ー", "가가"],
];

/// Names that stay apart, in the original and here.
const APART: &[[&str; 2]] = &[
    ["PIN", "Pin"],
    ["STRASSE", "Strasse"],
    ["STRASSE", "STRAßE"],
    ["Æon", "Aeon"],
    ["résumé", "resume"],
    ["è", "é"],
    ["Bär", "Baer"],
    ["Bär", "Bar"],
    ["Søren", "Soren"],
    ["Łódź", "Lódź"],
    ["đ", "d"],
    ["ð", "d"],
    ["ñ", "n"],
    ["ő", "ö"],
    ["ç", "c"],
    ["ä", "å"],
    ["mật", "mất"],
    ["mật", "mạt"],
    ["ơ", "o"],
    ["ё", "е"],
    ["й", "и"],
    ["ї", "і"],
    ["ς", "σ"],
    ["ά", "α"],
    ["а", "a"],
    ["パス", "バス"],
    ["ハス", "バス"],
    ["パス", "ぱす"],
    ["中文", "中国"],
    ["한글", "한국"],
    ["كلمة", "كلمات"],
    ["סיסמה", "סיסמא"],
    ["ที่", "ที"],
    ["पासवर्ड", "पासवड"],
    ["ა", "ბ"],
    ["ա", "բ"],
    ["Fuß", "Fußball"],
    ["Fußball", "Fuß"],
    ["Fußball", "Fußpilz"],
    ["Fußball", "Fus"],
    ["Fuß 1", "Fuss 2"],
    ["Straße 2", "Strasse"],
    ["o\u{FB03}ce", "off"],
    ["a-b", "ab"],
    ["a_b", "ab"],
    ["a.b", "ab"],
    ["a b", "a  b"],
    ["a b", "a\u{A0}b"],
    ["a", "a "],
    ["1", "¹"],
    ["…", "..."],
    ["“a”", "\"a\""],
    ["€", "$"],
    ["☆", "★"],
    ["Bank", "Bank 🔑"],
];

/// Names that stay apart in the original and are the same here.
const DOUBTFUL: &[[&str; 2]] = &[
    ["Bank", "Bank🔑"],
    ["🔑", "🔑🔑"],
    ["mật", "ma\u{323}\u{302}t"],
    ["한", "\u{1112}\u{1161}\u{11AB}"],
    ["\u{212B}", "Å"],
    ["カー", "カカ"],
    ["pass\u{AD}wort", "passwort"],
    ["Fuss", "Fußball"],
];

#[test]
fn names_that_the_original_takes_for_one() {
    let Some(original) = Original::find() else {
        return;
    };
    let lists = |all: &[[&str; 2]]| -> Vec<Vec<String>> {
        all.iter().map(|two| two.map(String::from).into()).collect()
    };
    each(&PLACES, |place| {
        let same = place.saved(&original, &lists(SAME));
        assert_eq!(same.lost, SAME.len(), "{place:?}: {:?}", same.pairs);
        assert_eq!(same.check(), 0, "{place:?}");
        let apart = place.saved(&original, &lists(APART));
        assert_eq!(apart.lost, 0, "{place:?}: {:?}", apart.pairs);
        assert_eq!(apart.check(), 0, "{place:?}");
        let doubtful = place.saved(&original, &lists(DOUBTFUL));
        assert_eq!(doubtful.lost, 0, "{place:?}: {:?}", doubtful.pairs);
        assert_eq!(doubtful.check(), DOUBTFUL.len(), "{place:?}");
    });
}

/// The custom data of the database and of groups is compared in the same way,
/// the custom data in the header of the file by the exact names.
#[test]
fn custom_data_outside_of_entries() {
    let Some(original) = Original::find() else {
        return;
    };
    // Numbers keep the pairs apart in one list.
    let numbered = |(number, two): (usize, &[&str; 2])| two.map(|name| format!("{number}x{name}"));
    let names: Vec<String> = SAME
        .iter()
        .take(18)
        .enumerate()
        .flat_map(numbered)
        .collect();
    let data = Place::CustomData.entry(&names, &[]).custom_data;
    let mut database = example::database();
    database.meta.custom_data.clone_from(&data);
    database.root.custom_data = data;
    let (settings, key) = &*crate::doc::CHEAP;
    let mut settings = settings.clone();
    let mut header = VariantDictionary::new();
    for name in &names {
        header.set(name, VariantValue::Bool(true));
    }
    settings.public_custom_data = Some(header.clone());
    let ours = keemesh_core::file::save(&database, &settings, key, &Limits::DESKTOP).unwrap();

    let key = default_key();
    let password = format!("-newpw:{}", key.password.as_deref().unwrap());
    let back = original.change(&ours, &key, "ChangeMasterKey", &[&password]);
    let back = back.unwrap().data;
    let (database, _) = opened(&back);
    for data in [database.meta.custom_data, database.root.custom_data] {
        assert_eq!(data.unwrap().items.len(), names.len() / 2);
    }
    let (unlocked, _) = unlock(&back, &key).unwrap();
    let found = unlocked.settings.public_custom_data.unwrap();
    assert_eq!(found.iter().count(), names.len());
}

/// Every character that a name can have.
fn characters() -> impl Iterator<Item = char> + Clone {
    (' '..='\u{FFFD}').chain(['😀', '🔑', '𠀀', '𝄞', '\u{1D15E}', '\u{2F800}'])
}

/// Each character alone after a letter, also in parts and in all the forms
/// that Unicode has for it.
#[test]
fn every_character() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut names = BTreeSet::new();
    for character in characters() {
        let name = format!("n{character}");
        names.insert(name.nfd().collect());
        names.insert(name.nfkd().collect());
        names.insert(name.nfkc().collect());
        names.insert(name);
    }
    // Which of several equal names is seen depends on the order.
    let forward: Vec<String> = names.into_iter().collect();
    let backward = forward.iter().rev().cloned().collect();
    let mut mixed = forward.clone();
    let mut maker = Maker::new(1, false);
    for end in (1..mixed.len()).rev() {
        mixed.swap(end, maker.below(end + 1));
    }
    let too_many = each(&[forward, backward, mixed], |names| {
        let saved = Place::Field.saved(&original, core::slice::from_ref(names));
        (names.len(), saved.lost, saved.check())
    });
    println!("names, lost, only expected: {too_many:?}");
}

/// Characters with which something happens in the comparison.
const SPECIAL: [char; 22] = [
    'a', 'A', 's', 'S', 'e', 'h', 'ß', 'æ', 'þ', '\u{FB01}', 'ſ', 'ä', 'Å', 'ế', 'ơ', 'ー', '々',
    '\u{200D}', '\u{AD}', '🔑', ' ', '\u{3099}',
];

/// Whether the original writes a character out as several letters.
fn is_ligature(character: char) -> bool {
    "ÆÞßæþĲĳŒœǄǅǆǇǈǉǊǋǌǢǣǱǲǳǼǽ\u{5F0}\u{5F1}\u{5F2}\u{FB00}\u{FB01}\u{FB02}\u{FB03}\u{FB04}\u{FB05}\u{FB06}"
        .contains(character)
}

/// Whether a name with one more character is among the things that the module
/// names and does not find.
fn is_exception(name: &str, next: char) -> bool {
    const S: [char; 3] = ['s', 'ſ', 'ß'];
    let is_repeating = |mark| "ーｰヽヾゝゞ〱〲々\u{FE7C}\u{FE7D}".contains(mark);
    let is_first = !name.contains('x');
    let is_korean = |character| ('가'..='힣').contains(&character);
    let is_japanese =
        |character| ('ぁ'..='ゔ').contains(&character) || ('ァ'..='ヺ').contains(&character);
    let has_accent = |last: char| !is_korean(last) && last.nfd().count() > 1;
    match name.chars().next_back() {
        _ if is_first && (S.contains(&next) || is_ligature(next)) => true,
        _ if S.contains(&next) => name.contains(S),
        _ if is_ligature(next) && name.contains(is_ligature) => true,
        Some(last) if is_repeating(next) => {
            let is_chinese = ('一'..='\u{9FA5}').contains(&last);
            !(last.is_ascii_alphabetic()
                || is_chinese
                || next != '々' && (is_korean(last) || is_japanese(last)))
                || S.contains(&last)
                || has_accent(last)
                || is_repeating(last)
        }
        Some(last) if is_combining_mark(next) => {
            is_ligature(last)
                || is_repeating(last)
                || !last.is_alphanumeric()
                || is_korean(last)
                || has_accent(last)
                || (next == '\u{3099}' || next == '\u{309A}') && !is_japanese(last)
        }
        _ => false,
    }
}

/// Different names from a few characters, so that many of them are alike. The
/// characters are from all scripts, some of them neighbours.
fn random_names(maker: &mut Maker) -> Vec<String> {
    let all: Vec<char> = characters().collect();
    let near = maker.below(all.len() - 64);
    let mut few: Vec<char> = (0..5).map(|_| all[near + maker.below(64)]).collect();
    few.extend((0..2).map(|_| maker.one_of(&all)));
    few.extend((0..3).map(|_| maker.one_of(&SPECIAL)));
    few.extend((0..2).map(|_| all[0x300 - 0x20 + maker.below(0x46)]));
    let mut names = BTreeSet::new();
    for _ in 0..80 {
        let length = 1 + maker.below(4);
        let mut name = String::new();
        for _ in 0..length {
            let next = maker.one_of(&few);
            if name.is_empty() && maker.once_in(2) {
                name.push('x');
            }
            if !is_exception(&name, next) {
                name.push(next);
            }
        }
        names.insert(if maker.once_in(3) {
            name.nfd().collect()
        } else {
            name
        });
    }
    // Not sorted by their characters.
    let mut names: Vec<_> = names.into_iter().collect();
    for end in (1..names.len()).rev() {
        names.swap(end, maker.below(end + 1));
    }
    names
}

/// Compares the names in so many files for each place.
fn compare_random_names(original: &Original, seed: u64, files: u64) {
    let tasks: Vec<_> = PLACES
        .iter()
        .flat_map(|place| (0..files).map(move |file| (*place, seed + file)))
        .collect();
    let counts = each(&tasks, |&(place, seed)| {
        let mut maker = Maker::new(seed, false);
        let lists: Vec<_> = (0..600).map(|_| random_names(&mut maker)).collect();
        let saved = place.saved(original, &lists);
        [lists.iter().map(Vec::len).sum(), saved.lost, saved.check()]
    });
    let sum = |index: usize| counts.iter().map(|count| count[index]).sum::<usize>();
    let (names, lost, more) = (sum(0), sum(1), sum(2));
    println!("{names} names, {lost} lost in the original, {more} more expected");
}

#[test]
fn random_names_of_all_scripts() {
    if let Some(original) = Original::find() {
        compare_random_names(&original, 1, 1);
    }
}

#[test]
#[ignore = "takes a minute"]
fn many_random_names_of_all_scripts() {
    if let Some(original) = Original::find() {
        compare_random_names(&original, 1000, 100);
    }
}
