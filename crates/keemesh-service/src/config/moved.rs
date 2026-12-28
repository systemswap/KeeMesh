//! Databases that have moved to another place, with the files in which they were
//! before (DB-07).
//!
//! The configuration names the new place and the former file from the same moment
//! on. As long as it names a former file, the user has not decided about it, and is
//! asked when the database is opened.

use std::path::{Path, PathBuf};

use keemesh_sync::fingerprint::Checksum;
use serde_json::Value;

use super::{
    Config, Notes,
    document::{Field, Object},
};
use crate::relocation::Former;

/// A file in which a database was, as long as the user has not decided about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormerFile {
    pub(crate) path: PathBuf,
    /// What was copied. With any other content, it is not the same file any more.
    pub(crate) content: Checksum,
}

impl Config {
    /// A database goes on in another file, see [`crate::Session::relocated`]. Its
    /// place in the list and everything that was remembered of it stay, above all
    /// its sync targets. If its name is the one of the file, it follows the file.
    ///
    /// The former file is noted as well: whoever writes the configuration now has
    /// both or none of it. It stays noted until [`Config::forget_former`].
    pub fn relocated(&mut self, former: &Former) {
        self.relocate(former.path(), former.new_path());
        let noted = FormerFile {
            path: former.path().to_owned(),
            content: former.content,
        };
        self.notes_of(former.new_path()).former.push(noted);
    }

    /// The database goes on in its former file, see [`crate::Session::back_to`].
    pub fn back_to(&mut self, former: &Former) {
        self.relocate(former.new_path(), former.path());
    }

    /// The former files of a database about which the user has not decided yet, the
    /// oldest one first. Each has to be looked at before the user is asked, see
    /// [`Former::look_job`].
    #[must_use]
    pub fn formers(&self, database: &Path) -> Vec<Former> {
        let noted = self.notes.get(database).map(|notes| &notes.former);
        let formers = noted.into_iter().flatten();
        formers
            .map(|noted| Former::noted(database, noted))
            .collect()
    }

    /// The user has decided about a former file, or there is nothing to decide any
    /// more. Nobody is asked about it again.
    pub fn forget_former(&mut self, former: &Former) {
        let is_it =
            |noted: &FormerFile| (&*noted.path, noted.content) == (former.path(), former.content);
        // The database can have moved once more since.
        for notes in self.notes.values_mut() {
            notes.former.retain(|noted| !is_it(noted));
        }
    }

    /// The file of a database lies at another place now.
    ///
    /// An entry for the new place is one for a file that was missing there, and
    /// it goes. Rescued states of that file are not forgotten. Its former files are:
    /// they can be all that is left of it, so nobody is asked about deleting them.
    pub(crate) fn relocate(&mut self, from: &Path, to: &Path) {
        if from == to {
            return;
        }
        if self.find(from).is_some() {
            self.databases.retain(|database| database.path != to);
        }
        if let Some(database) = self.find(from) {
            to.clone_into(&mut database.path);
            let name_of = |file: &Path| {
                let name = file.file_stem().unwrap_or_default();
                name.to_string_lossy().into_owned()
            };
            if database.name == name_of(from) {
                database.name = name_of(to);
            }
        }
        let gone = self.notes.remove(to).unwrap_or_default();
        let mut notes = self.notes.remove(from).unwrap_or_default();
        notes.rescued.extend(gone.rescued);
        self.notes.insert(to.to_owned(), notes);
        // The file that is there from now on is in use. It is not the one that was
        // left there before.
        for notes in self.notes.values_mut() {
            notes.forget_former_at(to);
        }
    }
}

impl Notes {
    /// The file at this place is used again.
    pub(super) fn forget_former_at(&mut self, path: &Path) {
        self.former.retain(|noted| noted.path != path);
    }
}

const PATH: &str = "path";
const CHECKSUM: &str = "checksum";
/// The field of a database with its former files.
pub(super) const FORMER_FILES: &str = "former_files";

impl Field for FormerFile {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            path: PathBuf::read(value.get(PATH)?)?,
            content: Checksum::read(value.get(CHECKSUM)?)?,
        })
    }

    fn write(&self) -> Value {
        Value::Object(Object::from_iter([
            (PATH.to_owned(), self.path.write()),
            (CHECKSUM.to_owned(), self.content.write()),
        ]))
    }
}

/// Takes the object that a database had in the document before it moved. What this
/// program does not know of the database is in it, and would be lost otherwise.
///
/// `old` has only the objects of databases that are not in the list any more.
pub(super) fn take_former_object(
    old: &mut Vec<Value>,
    path: &Path,
    notes: Option<&Notes>,
) -> Option<Value> {
    let path_of = |value: &Value| PathBuf::read(value.get("working_copy")?);
    let is_at = |value: &Value, place: &Path| path_of(value).as_deref() == Some(place);
    // It has moved here. The last place is the one that was written last.
    let formers = notes
        .into_iter()
        .flat_map(|notes| notes.former.iter().rev());
    let moved = formers
        .filter_map(|former| old.iter().position(|value| is_at(value, &former.path)))
        .next();
    // Or it has gone back, because its new place could not be written.
    let is_back = |value: &Value| {
        let formers = value.get(FORMER_FILES).and_then(Vec::<FormerFile>::read);
        formers.is_some_and(|formers| formers.iter().any(|former| former.path == path))
    };
    let place = moved.or_else(|| old.iter().position(is_back))?;
    Some(old.remove(place))
}
