//! Removing icons from a database, with what takes their place (ICON-22,
//! ICON-23).

use keemesh_core::{
    edit::{self, IconUses},
    model::Uuid,
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    convert::{index, int, line, place},
    dialogs::OpenDialog,
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{IconRemoval as Page, MainWindow, NamedIcon, ObjectIcon, Question},
    presenter::icon::{self, IconRef, NameSearch, OwnIcon},
};

/// From this number of icons on, there is a field to search for one.
const MANY: usize = 12;

/// Icons that are removed if the user says yes.
pub(super) struct IconRemoval {
    tab: TabId,
    icons: Vec<Uuid>,
    uses: IconUses,
    /// What takes their place. `None`: the built-in icon that each entry and
    /// each group has as well.
    replacement: Option<Uuid>,
    search: String,
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Page>();
        on_find => |desk, text| if let Some(removal) = &mut desk.icon_removal {
            removal.search = text.into();
        };
        on_choose => |desk, index| desk.choose_replacement(index);
    }
}

impl Desk {
    /// Asks before icons are removed from a database, also if nothing uses
    /// them.
    pub(super) fn ask_to_remove_icons(&mut self, id: TabId, icons: Vec<Uuid>) {
        let Some(tab) = self.tab(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let all = match edit::icon_uses(database) {
            Ok(uses) => uses,
            Err(error) => return self.report_problem(Some(id), error.code()),
        };
        let mut sum = IconUses::default();
        for uses in icons.iter().filter_map(|icon| all.get(icon)) {
            sum.entries += uses.entries;
            sum.groups += uses.groups;
            sum.earlier_versions += uses.earlier_versions;
        }
        let Some(first) = icons.first() else { return };
        let name = self.icon_name(id, *first).unwrap_or_default();
        let pending = Pending::about(Question::RemoveIcons, Subject::Object(id, *first));
        self.ask(pending.named(name.expose()).with_count(icons.len()));
        self.icon_removal = Some(IconRemoval {
            tab: id,
            icons,
            uses: sum,
            replacement: None,
            search: String::new(),
        });
    }

    /// The icons that can take the place of those that are removed, as far as
    /// they fit the search, and whether they are so many that one needs it. The
    /// chosen one is always there: nobody should overlook what they get.
    fn replacements(&self, removal: &IconRemoval) -> (Vec<OwnIcon>, bool) {
        let database = self.tab(removal.tab).and_then(|tab| tab.session.database());
        let mut icons = database.map(icon::own_icons).unwrap_or_default();
        icons.retain(|icon| !removal.icons.contains(&icon.uuid));
        let are_many = icons.len() >= MANY;
        let search = NameSearch::new(&removal.search);
        icons.retain(|icon| {
            Some(icon.uuid) == removal.replacement || search.finds(icon.name.expose())
        });
        (icons, are_many)
    }

    /// The first one in the window stands for the built-in icon.
    fn choose_replacement(&mut self, index: i32) {
        let Some(removal) = &self.icon_removal else {
            return;
        };
        let (icons, _) = self.replacements(removal);
        let chosen = place(index)
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| icons.get(index));
        let chosen = chosen.map(|icon| icon.uuid);
        if let Some(removal) = &mut self.icon_removal {
            removal.replacement = chosen;
        }
    }

    /// The user has said yes.
    pub(super) fn remove_icons(&mut self) {
        let Some(removal) = self.icon_removal.take() else {
            return;
        };
        let (icons, replacement) = (removal.icons, removal.replacement);
        let result = self.change(removal.tab, |database, now| {
            edit::delete_icons(database, &icons, replacement, now)
        });
        if result.is_ok() {
            self.forget_icons(removal.tab, &icons, replacement);
        }
        self.report(removal.tab, result);
    }

    /// Asks before all icons are removed that nothing uses (ICON-23).
    pub(super) fn ask_to_remove_unused_icons(&mut self, id: TabId) {
        let count = self.unused_icons(id).len();
        if count > 0 {
            let question = Question::RemoveUnusedIcons;
            self.ask(Pending::about(question, Subject::Tab(id)).with_count(count));
        }
    }

    pub(super) fn remove_unused_icons(&mut self, id: TabId) {
        let icons = self.unused_icons(id);
        let result = self.change(id, |database, now| {
            edit::delete_icons(database, &icons, None, now)
        });
        self.report(id, result);
    }

    /// The icons that nothing in the database uses. Those that an open form
    /// has chosen are about to be used.
    pub(super) fn unused_icons(&self, id: TabId) -> Vec<Uuid> {
        let Some(tab) = self.tab(id) else {
            return Vec::new();
        };
        let database = tab.session.database();
        // An error is a lack of memory. Then nothing is offered.
        let uses = database.and_then(|database| edit::icon_uses(database).ok());
        let editor = tab.editor.as_ref();
        let in_editor = editor.and_then(|editor| editor.draft.icon.chosen().custom);
        let in_dialog = match &self.open_dialog {
            OpenDialog::Group(dialog) if dialog.tab == id => dialog.form.icon.chosen().custom,
            _ => None,
        };
        let is_chosen = |icon: Uuid| [in_editor, in_dialog].contains(&Some(icon));
        let uses = uses.into_iter().flatten();
        let unused = uses.filter(|(icon, uses)| uses.is_unused() && !is_chosen(*icon));
        unused.map(|(icon, _)| icon).collect()
    }

    /// Lets the open forms do without icons that are gone from the database,
    /// so that they never bring back a reference to them.
    fn forget_icons(&mut self, id: TabId, icons: &[Uuid], replacement: Option<Uuid>) {
        let editor = self.tab_mut(id).and_then(|tab| tab.editor.as_mut());
        if let Some(editor) = editor {
            editor.draft.forget_icons(icons, replacement);
        }
        if let OpenDialog::Group(dialog) = &mut self.open_dialog
            && dialog.tab == id
        {
            dialog.form.forget_icons(icons, replacement);
        }
    }

    /// Shows what belongs to the open question.
    pub(super) fn show_icon_removal(&mut self, window: &MainWindow) {
        let page = window.global::<Page>();
        let is_open = self
            .questions
            .iter()
            .any(|pending| pending.question == Question::RemoveIcons);
        if !is_open {
            self.icon_removal = None;
        }
        let shown = self.icon_removal.as_ref();
        let shown = shown.and_then(|removal| Some((removal, self.tab(removal.tab)?)));
        let Some((removal, tab)) = shown else {
            page.set_search("".into());
            self.lists.replacements.set(Vec::new());
            return;
        };
        let (icons, are_many) = self.replacements(removal);
        page.set_searchable(are_many);
        let current = icons
            .iter()
            .position(|icon| Some(icon.uuid) == removal.replacement);
        let built_in = NamedIcon {
            icon: ObjectIcon::default(),
            name: "".into(),
        };
        let own = icons.iter().map(|icon| NamedIcon {
            icon: tab.pictures.icon(IconRef {
                number: 0,
                custom: Some(icon.uuid),
            }),
            name: line(icon.name.expose()),
        });
        let rows = std::iter::once(built_in).chain(own).collect();
        self.lists.replacements.set(rows);
        page.set_current(match (removal.replacement, current) {
            (None, _) => 0,
            (Some(_), place) => index(place.map(|place| place + 1)),
        });
        page.set_entries(int(removal.uses.entries));
        page.set_groups(int(removal.uses.groups));
        page.set_earlier_versions(int(removal.uses.earlier_versions));
        if page.get_search() != removal.search.as_str() {
            page.set_search(removal.search.as_str().into());
        }
    }
}
