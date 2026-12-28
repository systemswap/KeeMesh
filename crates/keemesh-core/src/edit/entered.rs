//! What can be entered at all.
//!
//! The format cannot hold every text, other programs refuse a file with two
//! fields of the same name, and the original loses one of two whose names it
//! takes for the same. All of that can be in a file all the same. What is there
//! already does not stand in the way of a change to something else.

use super::place::problem;
use crate::{
    error::{EditProblem, Result},
    memory::collect,
    model::EntryVersion,
    names::find_similar,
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
///   of custom data have the same name, or two attachments names that the
///   original takes for the same.
/// * [`EditProblem::SimilarName`] if two fields or two items of custom data
///   have such names.
/// * [`crate::Error::OutOfMemory`].
pub(super) fn check_version(version: &EntryVersion, before: Option<&EntryVersion>) -> Result<()> {
    refuse_lossy(lossy_texts(version), || {
        before.map(lossy_texts).into_iter().flatten()
    })?;
    let kinds: [(Names, EditProblem); 3] = [
        (field_names, EditProblem::SimilarName),
        (file_names, EditProblem::RepeatedName),
        (item_names, EditProblem::SimilarName),
    ];
    for (names, if_similar) in kinds {
        let mut new = names(version)?;
        new.sort_unstable();
        let mut old = match before {
            Some(before) => names(before)?,
            None => Vec::new(),
        };
        old.sort_unstable();
        let known = repeated(&old)?;
        if repeated(&new)?
            .iter()
            .any(|name| known.binary_search(name).is_err())
        {
            return Err(problem(EditProblem::RepeatedName));
        }
        // A pair is new if one of its names is.
        new.dedup();
        let mut is_new = false;
        find_similar(&new, |left, right| {
            is_new |= [left, right]
                .iter()
                .any(|name| old.binary_search(name).is_err());
        })?;
        if is_new {
            return Err(problem(if_similar));
        }
    }
    Ok(())
}

/// Gives the names of one kind in an entry.
type Names = fn(&EntryVersion) -> Result<Vec<&str>>;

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

/// The names that occur more than once in a sorted list, each of them once.
fn repeated<'t>(names: &[&'t str]) -> Result<Vec<&'t str>> {
    let next = names.iter().skip(1);
    let repeated = names.iter().zip(next).filter(|(name, next)| name == next);
    let mut repeated: Vec<&str> = collect(repeated.map(|(name, _)| *name))?;
    repeated.dedup();
    Ok(repeated)
}
