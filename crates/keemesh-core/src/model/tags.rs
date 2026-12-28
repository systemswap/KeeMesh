//! The text form of tags.

use crate::{
    error::Result,
    memory::{collect, push},
    secret::{SecretBytes, SecretText, SharedText},
};

/// What separates the tags in a text. The original writes semicolons and
/// reads both.
const SEPARATORS: [char; 2] = [';', ','];

/// The tags in a text, repeated ones as well. It needs no memory, however many
/// there are.
pub(super) fn each(text: Option<&SharedText>) -> impl Iterator<Item = &str> {
    let text = text.map_or("", SharedText::expose);
    let tags = text.split(SEPARATORS).map(str::trim);
    tags.filter(|tag| !tag.is_empty())
}

/// The tags in a text, each one once and in their order.
///
/// Their number comes from the file, and a tag of one letter needs a dozen
/// times its text in the list.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn split(text: Option<&SharedText>) -> Result<Vec<&str>> {
    // Sorting finds the repeated ones without comparing each with each.
    let mut sorted: Vec<(&str, usize)> = Vec::new();
    for tag in each(text).zip(0..) {
        push(&mut sorted, tag)?;
    }
    sorted.sort_unstable();
    sorted.dedup_by(|later, earlier| later.0 == earlier.0);
    sorted.sort_unstable_by_key(|(_, index)| *index);
    let mut tags = Vec::new();
    for (tag, _) in sorted {
        push(&mut tags, tag)?;
    }
    Ok(tags)
}

/// The text for these tags in the form of the original.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn join(tags: &[&str]) -> Result<SharedText> {
    // In the order of the characters a text is sorted like its bytes.
    fn written(tag: &str) -> impl Iterator<Item = char> {
        let is_separator = |character| SEPARATORS.contains(&character);
        tag.chars().map(move |character| {
            if is_separator(character) {
                '.'
            } else {
                character
            }
        })
    }
    let tags = tags.iter().map(|tag| tag.trim());
    let mut tags: Vec<&str> = collect(tags.filter(|tag| !tag.is_empty()))?;
    tags.sort_unstable_by(|left, right| written(left).cmp(written(right)));
    tags.dedup_by(|left, right| written(left).eq(written(right)));
    let mut text = SecretBytes::new();
    for tag in tags {
        if !text.is_empty() {
            text.extend(b";")?;
        }
        for character in written(tag) {
            text.extend(character.encode_utf8(&mut [0; 4]).as_bytes())?;
        }
    }
    Ok(SecretText::from_utf8(text).unwrap_or_default().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_separators() {
        let text = SharedText::from(" b ;a,, c d;b;;a");
        assert_eq!(split(Some(&text)).unwrap(), ["b", "a", "c d"]);
        let all: Vec<&str> = each(Some(&text)).collect();
        assert_eq!(all, ["b", "a", "c d", "b", "a"]);
        assert!(split(None).unwrap().is_empty());
        assert!(split(Some(&" ;,".into())).unwrap().is_empty());
    }

    #[test]
    fn writes_the_form_of_the_original() {
        let text = join(&["money", " bank", "a,b;c", "", "money"]).unwrap();
        assert_eq!(text.expose(), "a.b.c;bank;money");
        assert_eq!(split(Some(&text)).unwrap(), ["a.b.c", "bank", "money"]);
        assert!(join(&[]).unwrap().is_empty());
        let text = join(&["a.b", "a,b", "a-", "a/", "\u{ff5e}", "\u{1f511}"]).unwrap();
        assert_eq!(text.expose(), "a-;a.b;a/;\u{ff5e};\u{1f511}");
    }
}
