//! What can be entered at all.
//!
//! The format cannot hold every text, and other programs refuse a file with
//! two fields of the same name. Both can be in a file all the same. What is
//! there already does not stand in the way of a change to something else.

use super::place::problem;
use crate::{
    error::{EditProblem, Result},
    memory::collect,
    model::EntryVersion,
    secret::SharedText,
    xml::{can_hold, lossy_texts},
};

/// Checks the content that the caller hands in for an entry. `before` is the
/// version that it replaces.
///
/// # Errors
///
/// * [`EditProblem::Characters`] if a text other than the value of a field
///   has a character that would be lost in the file. The value of a field can
///   have any character, because it can be encrypted, and so can a text at a
///   place that was encrypted in the file already.
/// * [`EditProblem::RepeatedName`] if two fields, two attachments or two items
///   of custom data have the same name.
pub(super) fn check_version(version: &EntryVersion, before: Option<&EntryVersion>) -> Result<()> {
    refuse_lossy(lossy_texts(version), || {
        before.map(lossy_texts).into_iter().flatten()
    })?;
    for names in [field_names, file_names, item_names] {
        let repeated = repeated(names(version)?)?;
        if repeated.is_empty() {
            continue;
        }
        let known = match before {
            Some(before) => self::repeated(names(before)?)?,
            None => Vec::new(),
        };
        if repeated
            .iter()
            .any(|name| known.binary_search(name).is_err())
        {
            return Err(problem(EditProblem::RepeatedName));
        }
    }
    Ok(())
}

/// Refuses texts that would lose characters in the file. `before` gives those
/// that were there already.
///
/// # Errors
///
/// [`EditProblem::Characters`].
pub(super) fn refuse_lossy<'t, Before: Iterator<Item = &'t str>>(
    lossy: impl Iterator<Item = &'t str>,
    before: impl FnOnce() -> Before,
) -> Result<()> {
    let mut lossy = lossy.peekable();
    if lossy.peek().is_none() {
        return Ok(());
    }
    let mut before: Vec<&str> = collect(before())?;
    before.sort_unstable();
    if lossy.all(|text| before.binary_search(&text).is_ok()) {
        Ok(())
    } else {
        Err(problem(EditProblem::Characters))
    }
}

/// Checks a single text that is never encrypted.
///
/// # Errors
///
/// [`EditProblem::Characters`].
pub(super) fn check_text(text: &str) -> Result<()> {
    if can_hold(text) {
        Ok(())
    } else {
        Err(problem(EditProblem::Characters))
    }
}

fn field_names(version: &EntryVersion) -> Result<Vec<&str>> {
    let fields = version.fields.iter();
    collect(fields.map(|field| field.name.expose()))
}

fn file_names(version: &EntryVersion) -> Result<Vec<&str>> {
    let files = version.attachments.iter();
    collect(files.map(|file| file.name.expose()))
}

fn item_names(version: &EntryVersion) -> Result<Vec<&str>> {
    let items = version.custom_data.iter().flat_map(|data| &data.items);
    let names = items.filter_map(|item| item.key.as_ref());
    collect(names.map(SharedText::expose))
}

/// The names that occur more than once, sorted.
fn repeated(mut names: Vec<&str>) -> Result<Vec<&str>> {
    names.sort_unstable();
    let next = names.iter().skip(1);
    let repeated = names.iter().zip(next).filter(|(name, next)| name == next);
    let mut repeated: Vec<&str> = collect(repeated.map(|(name, _)| *name))?;
    repeated.dedup();
    Ok(repeated)
}
