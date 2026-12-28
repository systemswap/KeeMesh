//! Names of fields and attachments that every program keeps apart (KDBX-05).
//!
//! The core refuses two of them that are the same, and also two that the
//! original takes for the same. What a file has already stays as it is and
//! does not stand in the way of another change.

use keemesh_core::{
    Result,
    kdbx::Attachment,
    model::field_name,
    names::is_same_for_original,
    secret::{SecretBytes, SharedText},
};

use super::{Draft, problem, storable};

/// So many numbers are tried behind a name before one goes in front of it.
const MOST_NUMBERS_BEHIND: usize = 100;

impl Draft {
    /// The code of the problem with the name of an own field.
    pub(crate) fn name_problem(&self, index: usize) -> Option<&'static str> {
        let own = self.own.get(index)?;
        let name = own.field.name.expose();
        // An empty row that nobody has filled in is left out when saving.
        if name.is_empty() {
            return (!own.field.value.is_empty()).then_some(problem::NAME_MISSING);
        }
        self.conflict(index, name)
            .unwrap_or_else(|error| Some(error.code()))
    }

    /// Why an own field cannot have this name, because of the other fields.
    ///
    /// Of two fields the one gives way whose name was changed. If both were,
    /// it is the later one.
    fn conflict(&self, index: usize, name: &str) -> Result<Option<&'static str>> {
        if self.is_name_from_file(index, name) {
            return Ok(None);
        }
        let others = self.own.iter().enumerate().filter(|(other, own)| {
            let name = own.field.name.expose();
            *other < index || (*other > index && self.is_name_from_file(*other, name))
        });
        let others = others.map(|(_, own)| &own.field);
        let others = others.chain(&self.version.fields);
        let names = others.map(|field| field.name.expose());
        let mut is_similar = false;
        for other in field_name::STANDARD.into_iter().chain(names) {
            if other == name {
                return Ok(Some(problem::NAME_REPEATED));
            }
            is_similar |= !other.is_empty() && is_same_for_original(other, name)?;
        }
        Ok(is_similar.then_some(problem::NAME_SIMILAR))
    }

    /// Whether an own field has this name since the editor was opened.
    fn is_name_from_file(&self, index: usize, name: &str) -> bool {
        let place = self.own.get(index).map(|own| own.place);
        place
            .and_then(|place| self.base.fields.get(place))
            .is_some_and(|field| field.name.expose() == name)
    }

    /// Gives a number to an own field whose name is missing or taken.
    pub(super) fn number_name(&mut self, index: usize) -> Result<()> {
        if self.name_problem(index).is_none() {
            return Ok(());
        }
        let Some(own) = self.own.get(index) else {
            return Ok(());
        };
        let others = self.own.len() + self.version.fields.len();
        let free = free_name(own.field.name.expose(), "", others, |name| {
            Ok(self.conflict(index, name)?.is_some())
        })?;
        if let Some(own) = self.own.get_mut(index) {
            own.field.name = SharedText::copy_of(&free)?;
        }
        Ok(())
    }

    /// Adds a file. If its name is taken, the new one gets a number instead of
    /// replacing the one that is there.
    pub(crate) fn add_attachment(&mut self, name: &str, content: SecretBytes) -> Result<()> {
        // The name of a file can have characters that a database cannot store.
        let name = storable(name);
        let (stem, extension) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name.as_str(), ""),
        };
        let files = &self.version.attachments;
        let free = free_name(stem, extension, files.len(), |name| {
            for file in files {
                if is_same_for_original(file.name.expose(), name)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })?;
        self.version
            .set_attachment(&free, Attachment::new(content, false));
        Ok(())
    }
}

/// The name itself, or the first one with a number that is not taken.
fn free_name(
    stem: &str,
    extension: &str,
    others: usize,
    is_taken: impl Fn(&str) -> Result<bool>,
) -> Result<String> {
    let name = format!("{stem}{extension}");
    if !name.is_empty() && !is_taken(&name)? {
        return Ok(name);
    }
    // Each of the others stands in the way of one number at most, unless it is
    // taken for the beginning of the name whatever follows.
    for number in 2..=others.min(MOST_NUMBERS_BEHIND) + 2 {
        let name = if stem.is_empty() {
            format!("{number}{extension}")
        } else {
            format!("{stem} ({number}){extension}")
        };
        if !is_taken(&name)? {
            return Ok(name);
        }
    }
    let mut number = 2_u64;
    loop {
        let name = format!("({number}) {stem}{extension}");
        if !is_taken(&name)? {
            return Ok(name);
        }
        number += 1;
    }
}
