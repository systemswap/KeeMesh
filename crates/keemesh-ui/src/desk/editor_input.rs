//! What the user enters in the entry editor, and what the editor shows.

use keemesh_core::{
    model::{Database, Time, field_name},
    secret::{SecretText, SharedText},
    totp::{Algorithm, CodeForm, DEFAULT_DIGITS},
    xml,
};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, convert, details::setup_row, editor::Editor, files::Purpose};
use crate::{
    generated::{
        CodeRow, EditedField, EditorField, EditorSection, EntryEditor, MainWindow, ObjectIcon,
    },
    presenter::{
        date,
        draft::{Draft, OwnField, Place, Target},
        icon::{self, IconRef},
        path_text, problem,
        strength::Strength,
        tree::path_to,
    },
};

/// From this size on, every sync takes noticeably longer (UI-52).
const LARGE_ATTACHMENT: usize = 5 << 20;

/// The months after which an entry expires if the user only switches the
/// expiry on.
const USUAL_MONTHS: u32 = 12;

/// The order of the list in the window.
const ALGORITHMS: [Algorithm; 3] = [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512];

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<EntryEditor>();
        on_choose_section => |desk, section| desk.with_editor(|editor, _| {
            editor.section = section;
        });
        on_edited => |desk, field, text| desk.edit_text(field, &text);
        on_reveal_password => |desk, is_revealed| desk.with_editor(|editor, _| {
            editor.is_password_revealed = is_revealed;
        });
        on_generate_password => |desk| desk.open_generator(desk.usable_tab());
        on_set_expires => |desk, expires| desk.set_expires(expires);
        on_expire_in => |desk, months| desk.expire_in(u32::try_from(months).unwrap_or(0));

        on_add_field => |desk| desk.with_editor(|editor, _| editor.draft.add_own_field());
        on_rename_field => |desk, index, name| desk.change_own_field(index, |own| {
            own.field.name = SharedText::copy_of(&name)?;
            Ok(())
        });
        on_change_field => |desk, index, value| desk.change_own_field(index, |own| {
            own.field.value = SharedText::copy_of(&value)?;
            Ok(())
        });
        on_protect_field => |desk, index, is_protected| desk.change_own_field(index, |own| {
            own.field.protected = is_protected;
            // Whoever switches it on has just seen the value.
            own.is_revealed = true;
            Ok(())
        });
        on_reveal_field => |desk, index, is_revealed| desk.change_own_field(index, |own| {
            own.is_revealed = is_revealed;
            Ok(())
        });
        on_remove_field => |desk, index| desk.with_editor(|editor, _| {
            if let Some(index) = convert::place(index) {
                editor.draft.remove_own_field(index);
            }
        });

        on_add_attachment => |desk| desk.choose_attachment();
        on_save_attachment => |desk, index| desk.save_draft_attachment(index);
        on_remove_attachment => |desk, index| desk.with_editor(|editor, _| {
            if let Some(index) = convert::place(index) {
                editor.draft.remove_attachment(index);
            }
        });

        on_set_code_settings => |desk, digits, period, algorithm, is_steam| {
            desk.set_code_settings(digits, period, algorithm, is_steam)
        };
        on_remove_code => |desk| desk.with_editor(|editor, window| {
            editor.draft.code.set_text("");
            window.global::<EntryEditor>().set_code_key("".into());
        });
        on_copy_code => |desk| desk.copy_draft_code();

        on_choose_standard_icon => |desk, number| desk.with_editor(|editor, _| {
            editor.draft.set_icon(u32::try_from(number).unwrap_or(0));
        });
        on_choose_own_icon => |desk, index| desk.choose_own_icon(index);

        on_save => |desk| if let Some(id) = desk.usable_tab() {
            desk.save_editor(id);
        };
        on_cancel => |desk| if let Some(id) = desk.usable_tab() {
            desk.cancel_editor(id);
        };
    }
}

impl Editor {
    pub(super) fn set_text(&mut self, name: &str, text: &str) {
        let result = self.draft.set_text(name, text);
        self.note(result);
    }

    fn note(&mut self, result: keemesh_core::Result<()>) {
        self.problem = result.err().map_or("", |error| error.code());
    }
}

impl Desk {
    /// The editor that is shown.
    pub(super) fn with_editor(&mut self, act: impl FnOnce(&mut Editor, &MainWindow)) {
        let window = self.window();
        let tab = self.usable_tab().and_then(|id| self.tab_mut(id));
        if let Some(editor) = tab.and_then(|tab| tab.editor.as_mut()) {
            act(editor, &window);
        }
    }

    fn edit_text(&mut self, field: EditorField, text: &str) {
        self.with_editor(|editor, _| match field {
            EditorField::Title => editor.set_text(field_name::TITLE, text),
            EditorField::UserName => editor.set_text(field_name::USER_NAME, text),
            EditorField::Password => editor.set_text(field_name::PASSWORD, text),
            EditorField::Address => editor.set_text(field_name::URL, text),
            EditorField::Notes => editor.set_text(field_name::NOTES, text),
            EditorField::Tags => {
                let result = editor.draft.set_tags(text);
                editor.note(result);
            }
            EditorField::Expiry => editor.draft.set_expiry_text(text),
            EditorField::CodeKey => editor.draft.code.set_text(text),
        });
    }

    fn change_own_field(
        &mut self,
        index: i32,
        change: impl FnOnce(&mut OwnField) -> keemesh_core::Result<()>,
    ) {
        self.with_editor(|editor, _| {
            let own = convert::place(index).and_then(|index| editor.draft.own_field_mut(index));
            if let Some(own) = own {
                let result = change(own);
                editor.note(result);
            }
        });
    }

    fn set_expires(&mut self, expires: bool) {
        let is_empty = |editor: &Editor| editor.draft.expiry_text().is_empty();
        let tab = self.usable_tab().and_then(|id| self.tab(id));
        if expires
            && tab
                .and_then(|tab| tab.editor.as_ref())
                .is_some_and(is_empty)
        {
            self.expire_in(USUAL_MONTHS);
        } else {
            self.with_editor(|editor, _| editor.draft.set_expires(expires));
        }
    }

    /// Lets the entry expire at the start of the day after `months`.
    fn expire_in(&mut self, months: u32) {
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let day = date::day_in_months(Time::now(), months, local);
        let Some(text) = day.map(|day| date::expiry_text(day, form, local)) else {
            return;
        };
        self.with_editor(|editor, _| editor.draft.set_expires(true));
        self.set_expiry_of_entry(&text);
    }

    /// Puts a date into the field.
    pub(super) fn set_expiry_of_entry(&mut self, text: &str) {
        self.with_editor(|editor, window| {
            editor.draft.set_expiry_text(text);
            window.global::<EntryEditor>().set_expiry(text.into());
        });
    }

    fn choose_attachment(&mut self) {
        if self.usable_tab().is_some() {
            self.with_editor(|editor, _| editor.problem = "");
            self.choose_file(Purpose::AddAttachment);
        }
    }

    fn save_draft_attachment(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        let editor = self.tab(id).and_then(|tab| tab.editor.as_ref());
        let file = editor
            .zip(convert::place(index))
            .and_then(|(editor, index)| editor.draft.attachment(index))
            .map(|(name, content)| (name.to_owned(), content.clone()));
        if let Some((name, content)) = file {
            self.choose_file_for(id, name, content);
        }
    }

    fn set_code_settings(&mut self, digits: i32, period: i32, algorithm: i32, is_steam: bool) {
        let algorithm = convert::place(algorithm).and_then(|place| ALGORITHMS.get(place));
        let form = if is_steam {
            CodeForm::Steam
        } else {
            CodeForm::Digits(u8::try_from(digits).unwrap_or(u8::MAX))
        };
        let period = u32::try_from(period).unwrap_or(0);
        self.with_editor(|editor, _| {
            let code = &mut editor.draft.code;
            code.set_settings(algorithm.copied().unwrap_or_default(), form, period);
        });
    }

    fn copy_draft_code(&mut self) {
        let tab = self.usable_tab().and_then(|id| self.tab(id));
        let codes = tab.and_then(|tab| tab.editor.as_ref()?.draft.code.codes(Time::now()));
        if let Some(codes) = codes {
            self.copy(SecretText::expose(&codes.current));
        }
    }

    fn choose_own_icon(&mut self, index: i32) {
        let tab = self.usable_tab().and_then(|id| self.tab(id));
        let icons = tab
            .and_then(|tab| tab.session.database())
            .map(icon::own_icons);
        let icon = icons
            .zip(convert::place(index))
            .and_then(|(icons, index)| icons.get(index).copied());
        if let Some(icon) = icon {
            self.with_editor(|editor, _| editor.draft.set_own_icon(icon));
        }
    }

    pub(super) fn show_editor(&mut self, window: &MainWindow) {
        let Some(tab) = self.current_tab().and_then(|id| self.tab(id)) else {
            return;
        };
        let Some((editor, database)) = tab.editor.as_ref().zip(tab.session.database()) else {
            return;
        };
        let page = window.global::<EntryEditor>();
        let draft = &editor.draft;
        if self.shown.editor != editor.number {
            fill_texts(&page, draft);
            page.set_opened(page.get_opened().wrapping_add(1));
        }
        show_place(&page, draft, database);
        page.set_section(editor.section);
        page.set_changed(editor.is_changed());
        page.set_waiting(editor.reads.are_awaited());
        page.set_password_revealed(editor.is_password_revealed);
        let strength = Strength::of_typed(draft.text(field_name::PASSWORD));
        page.set_strength(convert::strength(strength));
        page.set_expires(draft.expires());
        self.show_own_fields(editor);
        self.show_attachments(&page, draft);
        show_code(&page, draft);
        page.set_icon(tab.pictures.icon(draft.icon(), database));
        if editor.section == EditorSection::Icon {
            let own = icon::own_icons(database);
            let chosen = own
                .iter()
                .position(|icon| Some(*icon) == draft.icon().custom);
            let pictures = own.iter().map(|icon| {
                let icon = IconRef {
                    number: 0,
                    custom: Some(*icon),
                };
                tab.pictures.icon(icon, database)
            });
            self.lists.own_icons.set(pictures.collect());
            page.set_own_icon(convert::index(chosen));
        }
        self.show_obstacles(&page, editor);
        if editor.section == EditorSection::History {
            self.show_history(window);
        }
        self.shown.editor = editor.number;
    }

    fn show_obstacles(&self, page: &EntryEditor<'_>, editor: &Editor) {
        let obstacles = if editor.is_tried {
            editor.draft.obstacles(self.local_time.as_ref())
        } else {
            Vec::new()
        };
        let at = |place: Place| {
            let mut found = obstacles.iter().filter(|obstacle| obstacle.place == place);
            found.next().map_or("", |obstacle| obstacle.code)
        };
        page.set_expiry_problem(at(Place::Expiry).into());
        page.set_code_problem(at(Place::Code).into());
        let problem = if editor.problem.is_empty() {
            at(Place::Text)
        } else {
            editor.problem
        };
        page.set_problem(problem.into());
    }

    fn show_own_fields(&self, editor: &Editor) {
        let own = editor.draft.own_fields().iter().enumerate();
        let rows = own.map(|(index, own)| {
            let is_hidden = own.field.protected && !own.is_revealed;
            EditedField {
                name: own.field.name.expose().into(),
                value: if is_hidden {
                    ""
                } else {
                    own.field.value.expose()
                }
                .into(),
                protected: own.field.protected,
                revealed: own.is_revealed,
                name_problem: own_problem(editor, index, own).unwrap_or_default().into(),
            }
        });
        self.lists.edited_fields.set(rows.collect());
    }

    fn show_attachments(&self, page: &EntryEditor<'_>, draft: &Draft) {
        let rows = draft
            .attachments()
            .map(|(name, size)| self.attachment_row(name, size));
        self.lists.edited_attachments.set(rows.collect());
        let large = draft
            .attachments()
            .find(|(_, size)| *size >= LARGE_ATTACHMENT);
        page.set_large_attachment(large.map_or("", |(name, _)| name).into());
    }

    /// Removes everything that was entered from the window.
    pub(super) fn clear_editor(&mut self, window: &MainWindow) {
        let page = window.global::<EntryEditor>();
        for clear in [
            EntryEditor::set_title,
            EntryEditor::set_user_name,
            EntryEditor::set_password,
            EntryEditor::set_address,
            EntryEditor::set_tags,
            EntryEditor::set_expiry,
            EntryEditor::set_notes,
            EntryEditor::set_code_key,
            EntryEditor::set_name,
            EntryEditor::set_group,
            EntryEditor::set_large_attachment,
        ] {
            clear(&page, "".into());
        }
        page.set_password_revealed(false);
        page.set_strength(convert::strength(Strength::NONE));
        page.set_code(CodeRow::default());
        page.set_icon(ObjectIcon::default());
        self.lists.edited_fields.set(Vec::new());
        self.lists.edited_attachments.set(Vec::new());
        self.lists.own_icons.set(Vec::new());
        self.clear_history(window);
        self.shown.editor = 0;
        // What was shown is hidden when the user comes back (SEC-30).
        for editor in self.tabs.iter_mut().filter_map(|tab| tab.editor.as_mut()) {
            editor.is_password_revealed = false;
            editor.draft.hide_own_fields();
        }
    }
}

/// The code of what is wrong with an own field. That a name is taken is said
/// while it is typed, everything else after the first try to save.
fn own_problem(editor: &Editor, index: usize, own: &OwnField) -> Option<&'static str> {
    let problem = editor.draft.name_problem(index);
    if !editor.is_tried {
        return problem.filter(|code| *code != problem::NAME_MISSING);
    }
    let texts = [&own.field.name, &own.field.value];
    let is_storable = texts.iter().all(|text| xml::can_hold(text.expose()));
    problem.or((!is_storable).then_some(problem::CHARACTERS))
}

/// Which entry it is and where it is, for the title of the page.
fn show_place(page: &EntryEditor<'_>, draft: &Draft, database: &Database) {
    let (group, name) = match draft.target {
        Target::New { group } => (path_text(&path_to(database, group)), ""),
        Target::Existing { entry } => {
            let entry = database.entry(entry);
            (
                String::new(),
                entry.map_or("", |entry| entry.current.title()),
            )
        }
    };
    page.set_is_new(matches!(draft.target, Target::New { .. }));
    page.set_group(group.into());
    page.set_name(name.into());
}

/// Fills the fields when an editor is opened. After that they belong to the
/// user: the program only listens.
fn fill_texts(page: &EntryEditor<'_>, draft: &Draft) {
    page.set_title(draft.text(field_name::TITLE).into());
    page.set_user_name(draft.text(field_name::USER_NAME).into());
    page.set_password(draft.text(field_name::PASSWORD).into());
    page.set_address(draft.text(field_name::URL).into());
    page.set_notes(draft.text(field_name::NOTES).into());
    page.set_tags(draft.tags().unwrap_or_default().into());
    page.set_expiry(draft.expiry_text().into());
    page.set_code_key(draft.code.text().into());
}

fn show_code(page: &EntryEditor<'_>, draft: &Draft) {
    let code = &draft.code;
    page.set_has_code(code.setup().is_some());
    let row = code.setup().map(|setup| setup_row(setup, Time::now()));
    page.set_code(row.unwrap_or_default());
    let (digits, is_steam) = match code.form() {
        CodeForm::Digits(digits) => (digits, false),
        CodeForm::Steam => (DEFAULT_DIGITS, true),
    };
    page.set_code_digits(digits.into());
    page.set_code_steam(is_steam);
    page.set_code_period(i32::try_from(code.period()).unwrap_or(i32::MAX));
    let algorithm = ALGORITHMS
        .iter()
        .position(|algorithm| *algorithm == code.algorithm());
    page.set_code_algorithm(convert::index(algorithm));
}
