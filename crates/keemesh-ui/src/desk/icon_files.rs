//! Turns files into icons (ICON-11, ICON-13, ICON-21, ICON-21a).
//!
//! One file is read after the other, each in a job of its own: one that breaks
//! the decoder is rejected and the others are taken, and never more than one
//! picture is in memory in its full size.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    Error,
    icon::{self, Fingerprint, IconProblem},
    model::{CustomIcons, Database, Time, Uuid},
    secret::SharedText,
};
use slint::Image;

use super::{
    Desk,
    convert::file_name,
    files::{Purpose, read_chosen},
    forms::FormId,
    pictures::Decoded,
    tab::TabId,
};
use crate::{
    jobs::guarded,
    presenter::{
        icon_choice::{NewIcon, NewIcons, Stored},
        import::Report,
    },
};

/// What becomes of the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goal {
    /// They belong to the form until it is saved.
    Form(FormId),
}

impl Goal {
    pub(super) fn tab(self) -> TabId {
        let Self::Form(form) = self;
        form.tab
    }
}

/// Files on their way.
struct Import {
    goal: Goal,
    files: VecDeque<PathBuf>,
    report: Report,
}

/// A file that can become an icon.
struct Read {
    icon: NewIcon,
    picture: Decoded,
    /// The icon that has the same picture, among those that were not decoded
    /// when the job started.
    same: Option<Uuid>,
}

/// The code for a file that is no usable picture. It is also used if the
/// decoder has broken down over it.
fn damaged() -> &'static str {
    Error::Icon(IconProblem::Damaged).code()
}

fn read(path: &Path, others: &CustomIcons) -> Result<Read, &'static str> {
    let too_large = Error::Icon(IconProblem::FileTooLarge).code();
    let content = read_chosen(path, icon::MAX_FILE_SIZE, too_large)?;
    let imported = icon::import(content.expose()).map_err(|error| error.code())?;
    let picture = Decoded::of(&imported.picture);
    // These come from the database and can be anything. If one of them breaks
    // the decoder, the picture is stored a second time at worst.
    let same = guarded(|| icon::find_same(others, &picture.fingerprint)?.uuid);
    Ok(Read {
        icon: NewIcon {
            uuid: Uuid::new_random().map_err(|error| error.code())?,
            name: icon::name_from_file(&file_name(path)),
            file: Arc::new(imported.file),
            fingerprint: picture.fingerprint,
        },
        picture,
        same: same.flatten(),
    })
}

impl Desk {
    /// Lets the user choose pictures.
    pub(super) fn choose_pictures(&mut self, goal: Goal) {
        self.choose_file(Purpose::Icons(goal));
    }

    /// Reads the files that the user has chosen.
    pub(super) fn read_icons(&mut self, goal: Goal, files: Vec<PathBuf>) {
        self.note_icon_import(goal, true, Report::default());
        // The program does not end in between.
        self.exports += 1;
        let Goal::Form(form) = goal;
        self.begin_to_read(form);
        self.read_next_icon(Import {
            goal,
            files: files.into(),
            report: Report::default(),
        });
    }

    fn read_next_icon(&mut self, mut import: Import) {
        let tab = self.tab(import.goal.tab()).filter(|tab| tab.has_content());
        let Some((tab, path)) = tab.zip(import.files.pop_front()) else {
            self.icons_read(import);
            return;
        };
        let others = tab.pictures.unread();
        let name = file_name(&path);
        self.jobs.run(
            move || read(&path, &others),
            move |desk, result| {
                match result.unwrap_or(Err(damaged())) {
                    Ok(read) => desk.take_icon(&mut import, name, read),
                    Err(code) => import.report.reject(name, code),
                }
                desk.read_next_icon(import);
            },
        );
    }

    /// Takes a picture over, unless there is the same one (ICON-13).
    fn take_icon(&mut self, import: &mut Import, file: String, read: Read) {
        let Read {
            icon,
            picture,
            same,
        } = read;
        let id = import.goal.tab();
        let Some(tab) = self.tab(id).filter(|tab| tab.has_content()) else {
            return;
        };
        let same = same.or_else(|| tab.pictures.find(&icon.fingerprint));
        // It can have been deleted while the file was read.
        let same = same.filter(|same| self.icon_name(id, *same).is_some());
        if let Some(same) = same {
            let name = self.icon_name(id, same).unwrap_or_default();
            import.report.know(file, name.expose());
            if let Some(form) = self.icon_form(import.goal) {
                form.choice.choose_own(same);
            }
            return;
        }
        let Some(form) = self.icon_form(import.goal) else {
            return;
        };
        if let Some(same) = form.choice.new.find(&icon.fingerprint) {
            import.report.know(file, &same.name);
            let same = same.uuid;
            form.choice.choose_own(same);
        } else {
            form.choice.choose_own(icon.uuid);
            let image = Image::from_rgba8(picture.pixels);
            form.picker.keep_picture(icon.uuid, image);
            form.choice.new.push(icon);
        }
    }

    /// Every file was read.
    fn icons_read(&mut self, import: Import) {
        let Import { goal, report, .. } = import;
        let is_usable = !report.has_rejected();
        self.note_icon_import(goal, false, report);
        let Goal::Form(form) = goal;
        let result = self.end_to_read(form, is_usable);
        self.export_ended(result.is_ok());
        self.report(goal.tab(), result);
    }

    /// Changes a database together with the icons that were added in a form:
    /// all of it or nothing (ICON-21a).
    pub(super) fn change_with_icons<T>(
        &mut self,
        id: TabId,
        new: &NewIcons,
        change: impl FnOnce(&mut Database, &Stored, Time) -> keemesh_core::Result<T>,
    ) -> Result<T, &'static str> {
        let known = self.known_pictures(id);
        self.change(id, |database, now| {
            let stored = new.store(database, &known, now)?;
            change(database, &stored, now)
        })
    }

    /// The pictures in a database, to store none of them twice.
    fn known_pictures(&self, id: TabId) -> HashMap<Fingerprint, Uuid> {
        let pictures = self.tab(id).map(|tab| tab.pictures.fingerprints());
        pictures.unwrap_or_default()
    }

    /// The name of an icon in the database, or `None` if there is no such one.
    pub(super) fn icon_name(&self, id: TabId, icon: Uuid) -> Option<SharedText> {
        let database = self.tab(id)?.session.database()?;
        let icon = database.meta.custom_icon(icon)?;
        Some(icon.name.clone().unwrap_or_default())
    }
}
