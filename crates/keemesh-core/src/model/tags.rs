//! The text form of tags.

use crate::secret::SharedText;

/// What separates the tags in a text. The original writes semicolons and
/// reads both.
const SEPARATORS: [char; 2] = [';', ','];

/// The tags in a text, each one once and in their order.
pub(super) fn split(text: Option<&SharedText>) -> Vec<&str> {
    let text = text.map_or("", SharedText::expose);
    let tags = text.split(SEPARATORS).map(str::trim);
    let tags = tags.filter(|tag| !tag.is_empty());
    // The number of tags comes from the file. Sorting finds the repeated ones
    // without comparing each with each.
    let mut sorted: Vec<(&str, usize)> = tags.zip(0..).collect();
    sorted.sort_unstable();
    sorted.dedup_by(|later, earlier| later.0 == earlier.0);
    sorted.sort_unstable_by_key(|(_, index)| *index);
    sorted.into_iter().map(|(tag, _)| tag).collect()
}

/// The text for these tags in the form of the original.
pub(super) fn join(tags: &[&str]) -> SharedText {
    let mut tags: Vec<String> = tags
        .iter()
        .map(|tag| tag.trim().replace(SEPARATORS, "."))
        .filter(|tag| !tag.is_empty())
        .collect();
    tags.sort_unstable();
    tags.dedup();
    SharedText::from(tags.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_separators() {
        let text = SharedText::from(" b ;a,, c d;b;;a");
        assert_eq!(split(Some(&text)), ["b", "a", "c d"]);
        assert!(split(None).is_empty());
        assert!(split(Some(&" ;,".into())).is_empty());
    }

    #[test]
    fn writes_the_form_of_the_original() {
        let text = join(&["money", " bank", "a,b;c", "", "money"]);
        assert_eq!(text.expose(), "a.b.c;bank;money");
        assert_eq!(split(Some(&text)), ["a.b.c", "bank", "money"]);
        assert!(join(&[]).is_empty());
    }
}
