//! What has been entered in the entry editor (UI-12).
//!
//! The draft starts as a copy of the version that is edited. Everything the
//! editor does not show stays in that copy, so nothing gets lost when it is
//! saved (KDBX-05).

mod code;

pub(crate) use code::CodeDraft;
use keemesh_core::{
    Result, edit,
    kdbx::Attachment,
    model::{Database, EntryVersion, Field, Time, Unknown, Uuid, Value, field_name},
    secret::{SecretBytes, SharedText},
    totp, xml,
};

use super::{
    date::{self, DateForm, LocalTime},
    details::is_part_of_code,
    problem,
};

/// What is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// A new entry for this group.
    New { group: Uuid },
    /// An entry of the database.
    Existing { entry: Uuid },
}

/// The state of the editor.
#[derive(Debug)]
pub(crate) struct Draft {
    pub(crate) target: Target,
    /// The version from which the editor started.
    base: EntryVersion,
    /// The version as it is now, without the own fields.
    version: EntryVersion,
    own: Vec<OwnField>,
    expires: bool,
    expiry: ExpiryDraft,
    pub(crate) code: CodeDraft,
}

/// A field that a user has added.
#[derive(Debug, Clone)]
pub(crate) struct OwnField {
    pub(crate) field: Field,
    pub(crate) is_revealed: bool,
    /// The place in the version from which the editor started.
    place: usize,
}

/// The text of the expiry date. As long as it is untouched, the time behind it
/// stays exact to the second.
#[derive(Debug)]
struct ExpiryDraft {
    text: String,
    original: Option<Time>,
    is_touched: bool,
}

/// A field of the editor whose content cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// One of the standard fields or the tags: a character that a database
    /// cannot store.
    Text,
    Expiry,
    Code,
    /// The name or the value of an own field.
    Own(usize),
}

/// Why the editor cannot be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Obstacle {
    pub(crate) place: Place,
    pub(crate) code: &'static str,
}

impl Draft {
    /// The editor for a new entry.
    pub(crate) fn of_new(database: &Database, group: Uuid) -> Result<Self> {
        let version = edit::new_entry(database)?;
        Self::start(database, Target::New { group }, version, String::new())
    }

    /// The editor for an entry. `expiry_text` is its expiry date in the form
    /// of the language.
    pub(crate) fn of_existing(
        database: &Database,
        version: &EntryVersion,
        form: DateForm,
        local: &dyn LocalTime,
    ) -> Result<Self> {
        let expiry = version.times.as_ref().and_then(|times| times.expiry.get());
        let text = expiry.map(|time| date::expiry_text(time, form, local));
        let target = Target::Existing {
            entry: version.uuid,
        };
        Self::start(database, target, version.copy()?, text.unwrap_or_default())
    }

    fn start(
        database: &Database,
        target: Target,
        version: EntryVersion,
        expiry: String,
    ) -> Result<Self> {
        let code = CodeDraft::of(&version)?;
        let times = version.times.as_ref();
        let mut draft = Self {
            target,
            base: version.copy()?,
            expires: times.is_some_and(keemesh_core::model::Times::expires),
            expiry: ExpiryDraft {
                text: expiry,
                original: times.and_then(|times| times.expiry.get()),
                is_touched: false,
            },
            code,
            own: Vec::new(),
            version,
        };
        // The fields of a code are edited as a code. If it cannot be used,
        // they are shown as they are.
        let hides_code = draft.code.is_present();
        for (place, field) in std::mem::take(&mut draft.version.fields)
            .into_iter()
            .enumerate()
        {
            let name = field.name.expose();
            let is_standard = field_name::STANDARD.contains(&name);
            if is_standard || (hides_code && is_part_of_code(name)) {
                draft.version.fields.push(field);
            } else {
                draft.own.push(OwnField {
                    field: Field {
                        protected: database.is_protected(&field)
                            || totp::is_secret_field(field.name.expose()),
                        ..field
                    },
                    is_revealed: false,
                    place,
                });
            }
        }
        Ok(draft)
    }

    pub(crate) fn text(&self, name: &str) -> &str {
        self.version.text(name)
    }

    /// Sets one of the standard fields.
    pub(crate) fn set_text(&mut self, name: &str, text: &str) -> Result<()> {
        // A new field gets the protection of the database, see
        // `edit::new_entry`; the flag only counts if there was no field.
        let is_protected = match self.version.field(name) {
            Some(field) => field.protected,
            None => name == field_name::PASSWORD,
        };
        self.version
            .set_field(name, SharedText::copy_of(text)?, is_protected);
        Ok(())
    }

    /// The tags as one text, separated by commas.
    pub(crate) fn tags(&self) -> Result<String> {
        Ok(self.version.tags()?.join(", "))
    }

    pub(crate) fn set_tags(&mut self, text: &str) -> Result<()> {
        let tags: Vec<&str> = text
            .split([',', ';'])
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .collect();
        if tags != self.version.tags()? {
            self.version.set_tags(&tags)?;
        }
        Ok(())
    }

    pub(crate) fn expires(&self) -> bool {
        self.expires
    }

    pub(crate) fn expiry_text(&self) -> &str {
        &self.expiry.text
    }

    pub(crate) fn set_expires(&mut self, expires: bool) {
        self.expires = expires;
    }

    pub(crate) fn set_expiry_text(&mut self, text: &str) {
        text.clone_into(&mut self.expiry.text);
        self.expiry.is_touched = true;
    }

    fn expiry(&self, local: &dyn LocalTime) -> Option<Time> {
        if self.expiry.is_touched {
            date::parse(&self.expiry.text, local)
        } else {
            self.expiry.original
        }
    }

    /// The code of the problem with the expiry date.
    pub(crate) fn expiry_problem(&self, local: &dyn LocalTime) -> Option<&'static str> {
        (self.expires && self.expiry(local).is_none()).then_some(problem::DATE)
    }

    pub(crate) fn icon(&self) -> super::icon::IconRef {
        super::icon::IconRef::of_version(&self.version)
    }

    /// Chooses a built-in icon.
    pub(crate) fn set_icon(&mut self, number: u32) {
        self.version.icon = Value::Known(number);
        self.version.custom_icon = Value::Absent;
    }

    /// Chooses an icon that is stored in the database.
    pub(crate) fn set_own_icon(&mut self, icon: Uuid) {
        self.version.custom_icon = Value::Known(icon);
    }

    pub(crate) fn own_fields(&self) -> &[OwnField] {
        &self.own
    }

    /// Adds an empty field.
    pub(crate) fn add_own_field(&mut self) {
        self.own.push(OwnField {
            field: Field {
                name: SharedText::new(),
                value: SharedText::new(),
                protected: false,
                unknown: Unknown::default(),
            },
            is_revealed: true,
            place: usize::MAX,
        });
    }

    pub(crate) fn own_field_mut(&mut self, index: usize) -> Option<&mut OwnField> {
        self.own.get_mut(index)
    }

    pub(crate) fn remove_own_field(&mut self, index: usize) {
        if index < self.own.len() {
            self.own.remove(index);
        }
    }

    /// Hides the values of the protected fields again (SEC-30).
    pub(crate) fn hide_own_fields(&mut self) {
        for own in &mut self.own {
            own.is_revealed = false;
        }
    }

    /// The code of the problem with the name of an own field.
    pub(crate) fn name_problem(&self, index: usize) -> Option<&'static str> {
        let own = self.own.get(index)?;
        let name = own.field.name.expose();
        // An empty row that nobody has filled in is left out when saving.
        if name.is_empty() {
            return (!own.field.value.is_empty()).then_some(problem::NAME_MISSING);
        }
        let is_taken = field_name::STANDARD.contains(&name)
            || self.version.field(name).is_some()
            || self
                .own
                .iter()
                .take(index)
                .any(|other| other.field.name.expose() == name);
        is_taken.then_some(problem::NAME_REPEATED)
    }

    /// The attachments: names and sizes in bytes.
    pub(crate) fn attachments(&self) -> impl Iterator<Item = (&str, usize)> {
        let files = self.version.attachments.iter();
        files.map(|file| (file.name.expose(), file.content.data().len()))
    }

    /// Adds a file. If there is an attachment with this name, the new one gets
    /// a number behind its name instead of replacing it.
    pub(crate) fn add_attachment(&mut self, name: &str, content: SecretBytes) {
        let (stem, extension) = match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
            _ => (name, String::new()),
        };
        let mut free = name.to_owned();
        let mut number = 2;
        while self.version.attachment(&free).is_some() {
            free = format!("{stem} ({number}){extension}");
            number += 1;
        }
        self.version
            .set_attachment(&free, Attachment::new(content, false));
    }

    pub(crate) fn attachment(&self, index: usize) -> Option<(&str, &Attachment)> {
        let file = self.version.attachments.get(index)?;
        Some((file.name.expose(), &file.content))
    }

    pub(crate) fn remove_attachment(&mut self, index: usize) {
        if index < self.version.attachments.len() {
            self.version.attachments.remove(index);
        }
    }

    /// Whether anything was entered that closing would lose. If that cannot be
    /// found out, the answer is yes: a question too many loses nothing.
    pub(crate) fn is_changed(&self) -> bool {
        let is_same = |version: EntryVersion| edit::is_same_content(&version, &self.base);
        self.expires != self.base_expires()
            || (self.expires && self.expiry.is_touched)
            || self.code.is_changed()
            || !self.assembled().and_then(is_same).unwrap_or(false)
    }

    fn base_expires(&self) -> bool {
        self.base
            .times
            .as_ref()
            .is_some_and(keemesh_core::model::Times::expires)
    }

    /// The version with the own fields in it, each at its old place.
    fn assembled(&self) -> Result<EntryVersion> {
        let mut version = self.version.copy()?;
        let place = |field: &Field| {
            let mut base = self.base.fields.iter();
            base.position(|other| other.name == field.name)
                .unwrap_or(usize::MAX)
        };
        let fields = std::mem::take(&mut version.fields);
        let mut placed: Vec<(usize, Field)> = fields
            .into_iter()
            .map(|field| (place(&field), field))
            .collect();
        let own = self.own.iter().filter(|own| !own.is_blank());
        placed.extend(own.map(|own| (own.place, own.field.clone())));
        placed.sort_by_key(|(place, _)| *place);
        version.fields = placed.into_iter().map(|(_, field)| field).collect();
        Ok(version)
    }

    /// Everything that keeps the draft from being saved.
    pub(crate) fn obstacles(&self, local: &dyn LocalTime) -> Vec<Obstacle> {
        let mut found = Vec::new();
        let mut add = |place, code| found.push(Obstacle { place, code });
        let mut standard = field_name::STANDARD.iter();
        match self.tags() {
            Err(error) => add(Place::Text, error.code()),
            Ok(tags) => {
                if standard.any(|name| !xml::can_hold(self.version.text(name)))
                    || !xml::can_hold(&tags)
                {
                    add(Place::Text, problem::CHARACTERS);
                }
            }
        }
        if let Some(code) = self.expiry_problem(local) {
            add(Place::Expiry, code);
        }
        for (index, own) in self.own.iter().enumerate() {
            if let Some(code) = self.name_problem(index) {
                add(Place::Own(index), code);
            } else if !xml::can_hold(own.field.name.expose())
                || !xml::can_hold(own.field.value.expose())
            {
                add(Place::Own(index), problem::CHARACTERS);
            }
        }
        if let Some(code) = self.code.problem() {
            add(Place::Code, code);
        }
        found
    }

    /// The version to save. Only without [`Draft::obstacles`]: what is not
    /// usable is left as it was before.
    pub(crate) fn finish(&self, local: &dyn LocalTime) -> Result<EntryVersion> {
        let mut version = self.assembled()?;
        if self.expires != self.base_expires() || (self.expires && self.expiry.is_touched) {
            let expiry = self.expiry(local);
            let times = version.times.get_or_insert_default();
            // An expiry without a date would be one that nobody notices.
            times.expires = Value::Known(self.expires && expiry.is_some());
            if let Some(expiry) = expiry.filter(|_| self.expires) {
                times.expiry = Value::Known(expiry);
            }
        }
        self.code.apply(&mut version)?;
        Ok(version)
    }

    /// The version to save when the database is locked and nobody can be
    /// asked (SEC-03): as much as possible of what was entered. Characters
    /// that a database cannot store are left out, a name that is taken gets a
    /// number, and an unreadable date leaves the old one.
    pub(crate) fn finish_without_asking(&mut self, local: &dyn LocalTime) -> Result<EntryVersion> {
        for name in field_name::STANDARD {
            if !xml::can_hold(self.version.text(name)) {
                let text = storable(self.version.text(name));
                self.set_text(name, &text)?;
            }
        }
        let tags = self.tags()?;
        if !xml::can_hold(&tags) {
            self.set_tags(&storable(&tags))?;
        }
        for index in 0..self.own.len() {
            let Some(own) = self.own.get_mut(index) else {
                continue;
            };
            for text in [&mut own.field.name, &mut own.field.value] {
                if !xml::can_hold(text.expose()) {
                    *text = SharedText::copy_of(&storable(text.expose()))?;
                }
            }
            let name = own.field.name.expose().to_owned();
            let mut number = 2;
            while self.name_problem(index).is_some() {
                let free = if name.is_empty() {
                    format!("{number}")
                } else {
                    format!("{name} ({number})")
                };
                number += 1;
                if let Some(own) = self.own.get_mut(index) {
                    own.field.name = SharedText::copy_of(&free)?;
                }
            }
        }
        if self.expiry_problem(local).is_some() {
            self.expires = self.base_expires();
            self.expiry.is_touched = false;
        }
        if self.code.problem().is_some() {
            self.code.keep_original();
        }
        self.finish(local)
    }
}

impl OwnField {
    fn is_blank(&self) -> bool {
        self.field.name.is_empty() && self.field.value.is_empty()
    }
}

/// The text without the characters that a database cannot store.
fn storable(text: &str) -> String {
    let mut buffer = [0; 4];
    text.chars()
        .filter(|character| xml::can_hold(character.encode_utf8(&mut buffer)))
        .collect()
}

#[cfg(test)]
mod tests;
