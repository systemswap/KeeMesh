//! The settings of the program (UI-41, I18N-05, SEC-01, SEC-10, DB-08a).

use keemesh_core::model::Time;
use keemesh_platform::SystemEvent;
use keemesh_service::{
    Occasion,
    config::{Language, Layout, Settings, Theme},
};
use slint::{ComponentHandle, Model};

use super::{
    Desk, Handle, Place, connect,
    convert::int,
    questions::{Pending, Subject},
};
use crate::{
    generated::{
        self, Browser, ErrorTexts, LanguageChoice, LayoutChoice, MainWindow, Preferences,
        PreferencesSection, Question, Schemes, ThemeChoice, Unwatched,
    },
    presenter::date,
};

/// The minutes that are suggested when the lock is switched on again.
const USUAL_MINUTES: u32 = 5;

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Preferences>();
        on_choose_section => |desk, section| desk.preferences_section = Some(section);
        on_set_language => |desk, language| desk.change_settings(|settings| {
            settings.language = match language {
                LanguageChoice::Automatic => Language::Automatic,
                LanguageChoice::German => Language::German,
                LanguageChoice::English => Language::English,
            };
        });
        on_set_theme => |desk, theme| desk.change_settings(|settings| {
            settings.theme = match theme {
                ThemeChoice::System => Theme::System,
                ThemeChoice::Light => Theme::Light,
                ThemeChoice::Dark => Theme::Dark,
            };
        });
        on_set_colour_scheme => |desk, index| desk.set_colour_scheme(index);
        on_set_layout => |desk, layout| desk.change_settings(|settings| {
            settings.layout = match layout {
                LayoutChoice::Automatic => Layout::Automatic,
                LayoutChoice::Compact => Layout::Compact,
                LayoutChoice::Wide => Layout::Wide,
            };
        });
        on_set_text_size => |desk, pixels| desk.set_text_size(pixels);
        on_keep_text_size => |desk| desk.save_config();
        on_set_tree_lines => |desk, is_on| desk.change_settings(|settings| {
            settings.tree_lines = is_on;
        });
        on_set_tree_entries => |desk, is_on| {
            desk.change_settings(|settings| settings.tree_entries = is_on);
            desk.apply_tree_settings();
        };
        on_set_sort_tree_by_title => |desk, is_on| {
            desk.change_settings(|settings| settings.sort_tree_by_title = is_on);
            desk.apply_tree_settings();
        };
        on_set_save_automatically => |desk, is_on| desk.set_save_automatically(is_on);
        on_set_locks_automatically => |desk, is_on| desk.set_locks_automatically(is_on);
        on_set_lock_after_minutes => |desk, minutes| desk.set_lock_minutes(minutes);
        on_set_lock_with_screen => |desk, is_on| desk.change_settings(|settings| {
            settings.lock_with_screen = is_on;
        });
        on_set_clear_clipboard_after => |desk, seconds| desk.change_settings(|settings| {
            let range = Settings::CLEAR_CLIPBOARD_AFTER_SECONDS;
            settings.clear_clipboard_after_seconds = in_range(seconds, &range);
        });
        on_close => |desk| desk.close_preferences();
    }
}

fn layout_choice(layout: Layout) -> LayoutChoice {
    match layout {
        Layout::Automatic => LayoutChoice::Automatic,
        Layout::Compact => LayoutChoice::Compact,
        Layout::Wide => LayoutChoice::Wide,
    }
}

fn in_range(value: i32, range: &std::ops::RangeInclusive<u32>) -> u32 {
    u32::try_from(value)
        .unwrap_or(0)
        .clamp(*range.start(), *range.end())
}

fn shown_event(event: &SystemEvent) -> Unwatched {
    match event {
        SystemEvent::ScreenLocked => Unwatched::ScreenLock,
        SystemEvent::GoingToSleep => Unwatched::Standby,
        SystemEvent::SessionEnding => Unwatched::SessionEnd,
        SystemEvent::UserSwitched => Unwatched::UserSwitch,
    }
}

/// Whether the texts are German (I18N-05).
pub(super) fn is_german(language: Language, system: Option<&str>) -> bool {
    match language {
        Language::German => true,
        Language::English => false,
        Language::Automatic => {
            system.is_some_and(|system| system.split(['-', '_']).next() == Some("de"))
        }
    }
}

impl Desk {
    pub(super) fn open_preferences(&mut self) {
        if self.place != Place::Preferences {
            self.place_before = self.place;
            self.place = Place::Preferences;
            if self.is_compact {
                // It begins with the list of the sections.
                self.preferences_section = None;
            }
            self.icon_list.start_afresh();
        }
    }

    /// Goes back to where the settings were opened from.
    pub(super) fn close_preferences(&mut self) {
        self.place = self.place_before;
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.config.settings);
        self.apply_preferences();
        self.save_config();
    }

    /// Shows texts of this size. The file follows when the user has let go of the
    /// slider: until then the value changes many times.
    fn set_text_size(&mut self, pixels: i32) {
        let range = Settings::TEXT_SIZE_OFFSET;
        self.config.settings.text_size_offset = pixels.clamp(*range.start(), *range.end());
        self.apply_preferences();
    }

    fn set_colour_scheme(&mut self, index: i32) {
        let schemes = self.window().global::<Schemes>().get_all();
        let chosen = usize::try_from(index).ok();
        if let Some(scheme) = chosen.and_then(|index| schemes.row_data(index)) {
            self.change_settings(|settings| settings.colour_scheme = scheme.key.into());
        }
    }

    /// The place of the chosen colour scheme in the list of all. One that is not
    /// known, for example from a newer version, stands for the default.
    fn place_of_colour_scheme(&self, window: &MainWindow) -> i32 {
        let schemes = window.global::<Schemes>().get_all();
        let place_of = |key: &str| schemes.iter().position(|scheme| scheme.key == key);
        let place = place_of(&self.config.settings.colour_scheme)
            .or_else(|| place_of(&Settings::default().colour_scheme));
        place.map_or(0, int)
    }

    /// Makes the settings take effect, without a restart (I18N-06).
    pub(super) fn apply_preferences(&mut self) {
        let window = self.window();
        window
            .global::<generated::Theme>()
            .set_choice(match self.config.settings.theme {
                Theme::System => ThemeChoice::System,
                Theme::Light => ThemeChoice::Light,
                Theme::Dark => ThemeChoice::Dark,
            });
        window
            .global::<generated::Theme>()
            .set_colour_scheme(self.place_of_colour_scheme(&window));
        // The window then tells which layout that means, see `MainWindow`.
        let metrics = window.global::<generated::Metrics>();
        metrics.set_layout(layout_choice(self.config.settings.layout));
        // Within its range, so it is exact.
        #[allow(clippy::cast_precision_loss)]
        metrics.set_extra(self.config.settings.text_size_offset as f32);
        let browser = window.global::<Browser>();
        browser.set_tree_lines(self.config.settings.tree_lines);
        // English is the language of the source.
        let language = if self.is_german() { "de" } else { "" };
        // It is unknown only if the translation is not part of the program.
        let _ = slint::select_bundled_translation(language);
        let example = date::day_in_months(Time::now(), 12, self.local_time.as_ref());
        let example =
            example.map(|time| date::day_text(time, self.date_form(), self.local_time.as_ref()));
        window
            .global::<ErrorTexts>()
            .set_date_example(example.unwrap_or_default().into());
        self.auto_lock
            .set_minutes(self.config.settings.lock_after_minutes);
        // The rows contain dates in the form of the language.
        self.shown.list = 0;
    }

    fn set_save_automatically(&mut self, is_on: bool) {
        self.change_settings(|settings| settings.save_automatically = is_on);
        if is_on {
            for id in self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
                self.save_if_due(id, Occasion::SwitchedOn);
            }
        }
    }

    fn set_locks_automatically(&mut self, is_on: bool) {
        if is_on {
            self.set_lock_after(Some(USUAL_MINUTES));
        } else {
            // Only after a warning (SEC-01).
            self.ask(Pending::about(Question::NeverLock, Subject::Program));
        }
    }

    fn set_lock_minutes(&mut self, minutes: i32) {
        self.set_lock_after(Some(in_range(minutes, &Settings::LOCK_AFTER_MINUTES)));
    }

    pub(super) fn set_lock_after(&mut self, minutes: Option<u32>) {
        self.change_settings(|settings| settings.lock_after_minutes = minutes);
    }

    /// Remembers the size of the window and of the areas in it (UI-11).
    pub(super) fn remember_window(&mut self) {
        let window = self.window();
        let size = window
            .window()
            .size()
            .to_logical(window.window().scale_factor());
        let browser = window.global::<Browser>();
        let whole =
            |length: f32| (length.is_finite() && length >= 1.0).then_some(length.round() as u32);
        let remembered = keemesh_service::config::Window {
            width: whole(size.width).or(self.config.window.width),
            height: whole(size.height).or(self.config.window.height),
            tree_width: whole(browser.get_tree_width()),
            list_height: whole(browser.get_list_height()),
        };
        if remembered != self.config.window {
            self.config.window = remembered;
            self.save_config();
        }
    }

    /// Gives the window the size that it had.
    pub(super) fn restore_window(&self) {
        let window = self.window();
        let browser = window.global::<Browser>();
        let remembered = &self.config.window;
        if let Some((width, height)) = remembered.width.zip(remembered.height) {
            let size = slint::LogicalSize::new(width as f32, height as f32);
            window.window().set_size(size);
        }
        if let Some(width) = remembered.tree_width {
            browser.set_tree_width(width as f32);
        }
        if let Some(height) = remembered.list_height {
            browser.set_list_height(height as f32);
        }
    }

    pub(super) fn show_preferences(&mut self, window: &MainWindow) {
        self.show_icon_list(window);
        let page = window.global::<Preferences>();
        let section = self.preferences_section;
        page.set_section(section.unwrap_or(PreferencesSection::Appearance));
        page.set_has_section(section.is_some());
        let settings = &self.config.settings;
        page.set_language(match settings.language {
            Language::Automatic => LanguageChoice::Automatic,
            Language::German => LanguageChoice::German,
            Language::English => LanguageChoice::English,
        });
        page.set_theme(match settings.theme {
            Theme::System => ThemeChoice::System,
            Theme::Light => ThemeChoice::Light,
            Theme::Dark => ThemeChoice::Dark,
        });
        page.set_layout(layout_choice(settings.layout));
        page.set_text_size(settings.text_size_offset);
        page.set_tree_lines(settings.tree_lines);
        page.set_tree_entries(settings.tree_entries);
        page.set_sort_tree_by_title(settings.sort_tree_by_title);
        page.set_save_automatically(settings.save_automatically);
        page.set_locks_automatically(settings.lock_after_minutes.is_some());
        let minutes = settings.lock_after_minutes.unwrap_or(USUAL_MINUTES);
        page.set_lock_after_minutes(i32::try_from(minutes).unwrap_or(i32::MAX));
        page.set_lock_with_screen(settings.lock_with_screen);
        // What is switched off is not missed. The end of the session always
        // locks.
        let matters = |event: &&SystemEvent| {
            settings.lock_with_screen || **event == SystemEvent::SessionEnding
        };
        let unwatched = self.announced.unwatched.iter().filter(matters);
        self.lists
            .unwatched
            .set(unwatched.map(shown_event).collect());
        let seconds = settings.clear_clipboard_after_seconds;
        page.set_clear_clipboard_after(i32::try_from(seconds).unwrap_or(i32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_systems_get_german_texts_and_all_others_english_ones() {
        let automatic = |system| is_german(Language::Automatic, system);
        assert!(automatic(Some("de_DE")) && automatic(Some("de")) && automatic(Some("de-AT")));
        assert!(!automatic(Some("en_GB")) && !automatic(Some("den")) && !automatic(None));
        assert!(is_german(Language::German, Some("en_GB")));
        assert!(!is_german(Language::English, Some("de_DE")));
    }
}
