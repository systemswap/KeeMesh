//! Leaves the editor or the history for something that the user chooses
//! beside it: in the tree, in the filter, in the search or in the toolbar
//! (UI-12).

use keemesh_core::model::Uuid;

use super::{
    Desk,
    editor::Editor,
    questions::{Pending, Subject},
    tab::TabId,
    view::Content,
};
use crate::{
    generated::{Command, Question},
    presenter::draft::Target,
};

/// What is shown or done in place of the editor or the history.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Wish {
    /// The list of this group.
    Group(Uuid),
    /// This entry in the list of its group.
    Entry(Uuid),
    List(Content),
    Run(Command),
}

impl Desk {
    /// Turns to what the user has chosen. If the editor has changes, the user
    /// decides about them first; nothing that was entered gets lost.
    pub(super) fn turn_to(&mut self, id: TabId, wish: Wish) {
        let Some(tab) = self.tab_mut(id) else { return };
        if let Some(editor) = &tab.editor {
            if let (Wish::Entry(entry), Target::Existing { entry: open }) =
                (&wish, editor.draft.target)
                && *entry == open
            {
                return;
            }
            if editor.is_changed() {
                tab.view.wish = Some(wish);
                self.ask(Pending::about(Question::LeaveEditor, Subject::Tab(id)));
                return;
            }
        }
        self.leave_editor_for(id, wish);
    }

    /// The user has decided about the editor.
    pub(super) fn fulfil_wish(&mut self, id: TabId) {
        let wish = self.tab_mut(id).and_then(|tab| tab.view.wish.take());
        if let Some(wish) = wish {
            self.leave_editor_for(id, wish);
        }
    }

    /// The user goes back to the editor: everything is as it was.
    pub(super) fn drop_wish(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.view.wish.take().is_some() && self.current_tab() == Some(id) {
            self.show_search_text();
        }
    }

    fn leave_editor_for(&mut self, id: TabId, wish: Wish) {
        if let Some(tab) = self.tab_mut(id) {
            debug_assert!(!tab.editor.as_ref().is_some_and(Editor::is_changed));
            tab.editor = None;
            tab.history = None;
        }
        match wish {
            Wish::Group(group) => self.select_group(id, group),
            Wish::Entry(entry) => self.select_in_tree(id, entry),
            Wish::List(content) => self.show_content(id, content),
            Wish::Run(command) => self.run_in_browser(id, command),
        }
    }
}
