//! The details of the selected entry (UI-50, UI-53, SEC-30).

use keemesh_core::{
    model::{Time, field_name},
    secret::SecretText,
    totp::Setup,
};
use keemesh_platform::WebAddress;
use slint::{ComponentHandle, SharedString};

use super::{
    Desk, Handle, connect,
    convert::{self, line, with_rest},
    tab::TabId,
};
use crate::{
    generated::{self, AttachmentRow, CodeRow, DetailField, MainWindow},
    presenter::{
        date,
        details::{OneTimeCode, ShownField},
        problem,
        shortened::{REST, ROWS, Room},
        size,
    },
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::Details>();
        on_reveal => |desk, field| desk.reveal_field(field);
        on_copy => |desk, field| desk.copy_field_at(field);
        on_open => |desk, field| desk.open_field(field);
        on_copy_code => |desk, index| desk.copy_code(index);
        on_save_attachment => |desk, index| desk.save_shown_attachment(index);
    }
}

/// The code that is valid now, in groups that are easy to type.
pub(super) fn code_row(code: &OneTimeCode, now: Time) -> CodeRow {
    let setup = match code {
        OneTimeCode::Usable(setup) => setup,
        OneTimeCode::Unusable(problem) => {
            return CodeRow {
                problem: (*problem).into(),
                ..CodeRow::default()
            };
        }
    };
    setup_row(setup, now)
}

/// The code of a setup that is valid now.
pub(super) fn setup_row(setup: &Setup, now: Time) -> CodeRow {
    match setup.codes(now) {
        Ok(codes) => CodeRow {
            code: grouped(codes.current.expose()).into(),
            issuer: line(setup.issuer().expose()),
            seconds_left: i32::try_from(codes.seconds_left).unwrap_or(0),
            period: i32::try_from(setup.period()).unwrap_or(1),
            problem: "".into(),
        },
        Err(error) => CodeRow {
            problem: error.code().into(),
            ..CodeRow::default()
        },
    }
}

/// Six digits as "123 456".
fn grouped(code: &str) -> String {
    let count = code.chars().count();
    if count < 6 || !count.is_multiple_of(2) {
        return code.to_owned();
    }
    let half = code
        .char_indices()
        .nth(count / 2)
        .map_or(0, |(place, _)| place);
    let (left, right) = code.split_at(half);
    format!("{left} {right}")
}

impl Desk {
    fn shown_field(&self, index: i32) -> Option<&ShownField> {
        let details = self.tab(self.usable_tab()?)?.view.details.as_ref()?;
        details.fields.get(convert::place(index)?)
    }

    fn reveal_field(&mut self, index: i32) {
        let field = convert::place(index);
        let tab = self.usable_tab().and_then(|id| self.tab_mut(id));
        if let Some((tab, field)) = tab.zip(field)
            && !tab.view.revealed.remove(&field)
        {
            tab.view.revealed.insert(field);
        }
    }

    /// Copies a text for a limited time (SEC-10).
    pub(super) fn copy(&mut self, text: &str) {
        let now = self.now();
        let seconds = self.config.settings.clear_clipboard_after_seconds;
        self.copied_from = self.current_tab();
        if self.clipboard.copy(text, seconds, now).is_err() {
            self.report_problem(self.current_tab(), problem::CLIPBOARD);
        }
    }

    fn copy_field_at(&mut self, index: i32) {
        if let Some(value) = self.shown_field(index).map(|field| field.value.clone()) {
            self.copy(value.expose());
        }
    }

    /// Copies one of the standard fields of the selected entry.
    pub(super) fn copy_field(&mut self, name: &str) {
        let details = self
            .usable_tab()
            .and_then(|id| self.tab(id)?.view.details.as_ref());
        let field = details.and_then(|details| {
            let mut fields = details.fields.iter();
            fields.find(|field| field.name.expose() == name)
        });
        if let Some(value) = field.map(|field| field.value.clone()) {
            self.copy(value.expose());
        }
    }

    fn copy_code(&mut self, index: i32) {
        self.copy_code_of(|codes| codes.get(convert::place(index)?)?.setup());
    }

    /// Copies the first code of the selected entry that there is.
    pub(super) fn copy_first_code(&mut self) {
        self.copy_code_of(|codes| codes.iter().find_map(OneTimeCode::setup));
    }

    fn copy_code_of(&mut self, find: impl FnOnce(&[OneTimeCode]) -> Option<&Setup>) {
        let details = self
            .usable_tab()
            .and_then(|id| self.tab(id)?.view.details.as_ref());
        let setup = details.and_then(|details| find(&details.codes));
        let codes = setup.and_then(|setup| setup.codes(Time::now()).ok());
        if let Some(codes) = codes {
            self.copy(SecretText::expose(&codes.current));
        }
    }

    fn open_field(&mut self, index: i32) {
        let address = self
            .shown_field(index)
            .and_then(|field| WebAddress::new(field.value.expose()));
        self.open_address(address);
    }

    /// Opens the address of the selected entry, if it is one of a website
    /// (UI-53).
    pub(super) fn open_entry_address(&mut self) {
        let details = self
            .usable_tab()
            .and_then(|id| self.tab(id)?.view.details.as_ref());
        let address = details.and_then(|details| {
            let mut fields = details.fields.iter();
            let field = fields.find(|field| field.name.expose() == field_name::URL)?;
            WebAddress::new(field.value.expose())
        });
        self.open_address(address);
    }

    pub(super) fn open_address(&mut self, address: Option<WebAddress>) {
        let Some(address) = address else { return };
        let (open, tab) = (self.open_address, self.current_tab());
        self.jobs.run(
            move || open(&address),
            move |desk, result| {
                if !matches!(result, Some(Ok(()))) {
                    desk.report_problem(tab, problem::BROWSER);
                }
            },
        );
    }

    fn save_shown_attachment(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab(id) else { return };
        let details = tab.view.details.as_ref().zip(tab.session.database());
        let file = details
            .zip(convert::place(index))
            .and_then(|((details, database), index)| {
                let (name, _) = details.attachments.get(index)?;
                let entry = &database.entry(details.entry)?.current;
                Some((name.clone(), entry.attachment(name)?.content.clone()))
            });
        if let Some((name, content)) = file {
            self.choose_file_for(id, name, content);
        }
    }

    pub(super) fn attachment_row(&self, name: &str, bytes: usize) -> AttachmentRow {
        let point = if self.is_german() { ',' } else { '.' };
        AttachmentRow {
            name: line(name),
            size: size::text(bytes, point).into(),
        }
    }

    /// The page of the selected entry in the compact layout.
    pub(super) fn show_entry_page(&self, window: &MainWindow) {
        if let Some(id) = self.current_tab() {
            self.show_details(window, id);
        }
    }

    pub(super) fn show_details(&self, window: &MainWindow, id: TabId) {
        let page = window.global::<generated::Details>();
        let Some(tab) = self.tab(id) else { return };
        let view = &tab.view;
        let details = view.details.as_ref();
        let Some(details) = details.filter(|_| tab.session.database().is_some()) else {
            self.clear_details(window);
            return;
        };
        let mut room = Room::new();
        let fields = details.fields.iter().enumerate().take(ROWS);
        let fields = fields.map(|(index, field)| {
            let is_revealed = view.revealed.contains(&index);
            let value = field.value.expose();
            DetailField {
                kind: convert::field_kind(field.name.expose()),
                name: line(field.name.expose()),
                // A hidden value does not leave the program.
                value: if field.is_protected && !is_revealed {
                    SharedString::default()
                } else {
                    room.take(value).as_ref().into()
                },
                protected: field.is_protected,
                revealed: is_revealed,
                length: convert::int(value.chars().count()),
                openable: !field.is_protected && WebAddress::new(value).is_some(),
                unresolved: field.is_unresolved,
            }
        });
        let fields = with_rest(fields.collect(), details.fields.len(), || DetailField {
            name: REST.into(),
            ..DetailField::default()
        });
        self.lists.fields.set(fields);
        let tags = details.tags.iter().take(ROWS).map(|tag| line(tag));
        let tags = with_rest(tags.collect(), details.tags.len(), || REST.into());
        self.lists.tags.set(tags);
        let files = details.attachments.iter().take(ROWS);
        let files = files.map(|(name, size)| self.attachment_row(name, *size));
        let files = with_rest(files.collect(), details.attachments.len(), || {
            AttachmentRow {
                name: REST.into(),
                ..AttachmentRow::default()
            }
        });
        self.lists.attachments.set(files);
        let now = Time::now();
        let codes = details.codes.iter().take(ROWS);
        self.lists
            .codes
            .set(codes.map(|code| code_row(code, now)).collect());

        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let moment = |time: Option<Time>| {
            time.map(|time| date::moment_text(time, form, local))
                .unwrap_or_default()
        };
        page.set_title(details.title.as_str().into());
        page.set_path(details.path.as_str().into());
        page.set_icon(tab.pictures.icon(details.icon));
        page.set_notes(room.take(&details.notes).as_ref().into());
        page.set_created(moment(details.created).into());
        page.set_modified(moment(details.modified).into());
        let expiry = details
            .expiry
            .map(|time| date::expiry_text(time, form, local));
        page.set_expiry(expiry.unwrap_or_default().into());
        page.set_expired(details.is_expired);
        page.set_earlier_versions(convert::int(details.earlier_versions));
        page.set_merged(details.is_merged);
        page.set_has_entry(true);
    }

    pub(super) fn clear_details(&self, window: &MainWindow) {
        let page = window.global::<generated::Details>();
        self.lists.fields.set(Vec::new());
        self.lists.tags.set(Vec::new());
        self.lists.attachments.set(Vec::new());
        self.lists.codes.set(Vec::new());
        for clear in [
            generated::Details::set_title,
            generated::Details::set_path,
            generated::Details::set_notes,
            generated::Details::set_created,
            generated::Details::set_modified,
            generated::Details::set_expiry,
        ] {
            clear(&page, "".into());
        }
        page.set_icon(generated::ObjectIcon::default());
        page.set_has_entry(false);
    }
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn codes_are_shown_in_two_halves() {
        assert_eq!(grouped("123456"), "123 456");
        assert_eq!(grouped("12345678"), "1234 5678");
        // Codes of five characters and odd ones stay as they are.
        assert_eq!(grouped("2B4KC"), "2B4KC");
        assert_eq!(grouped("1234567"), "1234567");
    }
}
