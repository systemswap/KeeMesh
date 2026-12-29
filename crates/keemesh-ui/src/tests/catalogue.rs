//! The texts of the window and their translations, read from the files that
//! are bundled into the program (I18N-02).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// A text of the source: its context, the text and its plural form.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) struct Text {
    context: Option<String>,
    text: String,
    plural: Option<String>,
}

/// The translations of one language, one text for each form of the plural.
pub(super) type Catalogue = BTreeMap<Text, Vec<String>>;

fn crate_folder() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Takes a text in quotation marks from the front. Returns it and the rest.
fn quoted(source: &str) -> Option<(String, &str)> {
    let source = source.trim_start().strip_prefix('"')?;
    let mut text = String::new();
    let mut characters = source.char_indices();
    while let Some((place, character)) = characters.next() {
        match character {
            '"' => return Some((text, &source[place + 1..])),
            '\\' => match characters.next()?.1 {
                'n' => text.push('\n'),
                other => text.push(other),
            },
            other => text.push(other),
        }
    }
    None
}

/// The texts in `@tr("context" => "text" | "plural" % n)`.
fn texts_of(source: &str) -> Vec<Text> {
    let mut texts = Vec::new();
    for call in source.split("@tr(").skip(1) {
        let (mut text, mut rest) = quoted(call).expect("a text after @tr(");
        let mut found = Text::default();
        if let Some(after) = rest.trim_start().strip_prefix("=>") {
            found.context = Some(std::mem::take(&mut text));
            (text, rest) = quoted(after).expect("a text after the context");
        }
        found.text = text;
        if let Some(after) = rest.trim_start().strip_prefix('|') {
            found.plural = Some(quoted(after).expect("a plural").0);
        }
        texts.push(found);
    }
    texts
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "slint")
        {
            files.push(path);
        }
    }
}

/// The files of the user interface with their content.
pub(super) fn slint_files() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    collect(&crate_folder().join("ui"), &mut files);
    let read = |file: PathBuf| {
        let source = std::fs::read_to_string(&file).unwrap();
        (file, source)
    };
    files.into_iter().map(read).collect()
}

/// All texts of the window.
fn texts() -> BTreeSet<Text> {
    let files = slint_files();
    let texts = files.iter().flat_map(|(_, source)| texts_of(source));
    texts.collect()
}

/// The translations into a language.
pub(super) fn catalogue(language: &str) -> Catalogue {
    let file = format!("../../i18n/{language}/LC_MESSAGES/keemesh-ui.po");
    let source = std::fs::read_to_string(crate_folder().join(file)).unwrap();
    let mut catalogue = Catalogue::new();
    for block in source.split("\n\n") {
        let mut text = Text::default();
        let mut forms: Vec<String> = Vec::new();
        for line in block.lines().filter(|line| !line.starts_with(['#', '"'])) {
            let (key, value) = line.split_once(' ').expect("a key and a text");
            let Some((value, "")) = quoted(value) else {
                panic!("{line}")
            };
            match key {
                "msgctxt" => text.context = Some(value),
                "msgid" => text.text = value,
                "msgid_plural" => text.plural = Some(value),
                _ => {
                    assert!(key.starts_with("msgstr"), "{line}");
                    forms.push(value);
                }
            }
        }
        // The first block is the header.
        if !text.text.is_empty() {
            assert!(catalogue.insert(text, forms).is_none(), "{block}");
        }
    }
    catalogue
}

/// The first translation of a text, or the text itself: a name that comes
/// from the user has none. A text without a context goes first.
pub(super) fn translated(catalogue: &Catalogue, text: &str) -> String {
    let mut found = catalogue.iter().filter(|(source, _)| source.text == text);
    // They are sorted by the context, and none comes first.
    let form = found.next().and_then(|(_, forms)| forms.first());
    form.cloned().unwrap_or_else(|| text.to_owned())
}

/// All texts of the program in both languages, without those that have a value
/// of the user in them.
pub(super) fn wordings() -> BTreeSet<String> {
    let german = catalogue("de");
    let source = german
        .keys()
        .flat_map(|text| std::iter::once(&text.text).chain(&text.plural));
    let all = source.chain(german.values().flatten());
    all.filter(|text| !text.contains('{')).cloned().collect()
}

/// The places in a text where a value comes in, such as `{0}`.
fn placeholders(text: &str) -> Vec<&str> {
    let parts = text.split('{').skip(1);
    let mut found: Vec<&str> = parts
        .filter_map(|rest| Some(rest.split_once('}')?.0))
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn every_text_has_a_german_translation_and_none_is_left_over() {
    let (texts, german) = (texts(), catalogue("de"));
    assert!(texts.len() > 300, "the texts are found");
    let missing: Vec<_> = texts
        .iter()
        .filter(|text| !german.contains_key(text))
        .collect();
    assert!(missing.is_empty(), "without a translation: {missing:#?}");
    let left_over: Vec<_> = german.keys().filter(|text| !texts.contains(text)).collect();
    assert!(left_over.is_empty(), "no longer used: {left_over:#?}");
}

#[test]
fn a_translation_has_the_values_and_forms_of_its_source() {
    for (source, forms) in catalogue("de") {
        let count = if source.plural.is_some() { 2 } else { 1 };
        assert_eq!(forms.len(), count, "{source:?}");
        let sources = [Some(&source.text), source.plural.as_ref()];
        for (form, source) in forms.iter().zip(sources.into_iter().flatten()) {
            assert!(!form.trim().is_empty(), "{source}");
            assert_eq!(placeholders(form), placeholders(source), "{source}");
            // The sign for a dialog that opens.
            assert_eq!(form.ends_with('…'), source.ends_with('…'), "{source}");
        }
    }
}

#[test]
fn texts_are_found_in_all_their_forms() {
    let texts = texts_of(r#"@tr("One"); b: @tr("Key" => "a \"b\""); @tr("{n} c" | "{n} d" % n)"#);
    let text = |context: Option<&str>, text: &str, plural: Option<&str>| Text {
        context: context.map(str::to_owned),
        text: text.to_owned(),
        plural: plural.map(str::to_owned),
    };
    let expected = [
        text(None, "One", None),
        text(Some("Key"), "a \"b\"", None),
        text(None, "{n} c", Some("{n} d")),
    ];
    assert_eq!(texts, expected);
}
