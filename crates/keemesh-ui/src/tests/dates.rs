//! The calendar beside the field for an expiry date (UI-50b).

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use keemesh_core::model::{Time, Value};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, Setup, TREE, TwoHoursAhead, open_filled_on_shelf},
    sample,
};
use crate::{
    generated::{
        CalendarDay, Command, DateOwner, DatePicker, EntryEditor, GroupForm, Page, Question,
    },
    presenter::date::{self, DateForm},
};

const FIELD: &str = "Expiry date";

/// An entry in the editor that expires on 28 December 2026.
fn with_editor() -> Bench {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.add_entry("Mail");
    bench.run(Command::EditEntry);
    bench
        .window
        .global::<EntryEditor>()
        .invoke_set_expires(true);
    bench.settle();
    bench.enter(FIELD, "2026-12-28");
    bench
}

fn field(bench: &Bench) -> ElementHandle {
    let mut fields = bench.all(FIELD);
    assert_eq!(fields.len(), 1);
    fields.remove(0)
}

fn open(bench: &Bench) {
    bench.click_at(&field(bench), 1);
    assert!(is_open(bench));
}

fn is_open(bench: &Bench) -> bool {
    let is_open = bench.window.global::<DatePicker>().get_owner() != DateOwner::None;
    assert_eq!(is_open, bench.has("Previous month"));
    is_open
}

/// The month that is shown.
fn month(bench: &Bench) -> (i32, i32) {
    let picker = bench.window.global::<DatePicker>();
    (picker.get_year(), picker.get_month())
}

/// The dates in the calendar that have a mark.
fn marked(bench: &Bench, mark: impl Fn(&CalendarDay) -> bool) -> Vec<String> {
    let days = bench.window.global::<DatePicker>().get_days();
    days.iter()
        .filter(mark)
        .map(|day| day.date.to_string())
        .collect()
}

fn chosen(bench: &Bench) -> Vec<String> {
    marked(bench, |day| day.chosen)
}

fn pointed(bench: &Bench) -> Vec<String> {
    marked(bench, |day| day.pointed)
}

/// Replaces the text of the field that has the keyboard.
fn type_instead(bench: &Bench, text: &str) {
    bench.control_key('a');
    bench.type_text(text);
}

#[test]
fn a_click_on_a_day_enters_it() {
    let bench = with_editor();
    assert!(!is_open(&bench));
    open(&bench);
    assert_eq!(month(&bench), (2026, 12));
    assert_eq!(chosen(&bench), ["2026-12-28"]);
    bench.press("Next month");
    bench.press("Next year");
    assert_eq!(month(&bench), (2028, 1));
    // What is typed is not touched by leafing through the months.
    assert_eq!(bench.text_in(FIELD), "2026-12-28");
    let day = &bench.all("2028-02-05")[0];
    bench.click_at(day, 1);
    assert_eq!(bench.text_in(FIELD), "2028-02-05");
    assert!(!is_open(&bench));
    // The caret is still in the field.
    bench.type_text(" 13:45");
    assert_eq!(bench.text_in(FIELD), "2028-02-05 13:45");
    bench.press("Save");
    bench.run(Command::EditEntry);
    assert_eq!(bench.text_in(FIELD), "2028-02-05 13:45");
    // The time of day stays when the day changes.
    open(&bench);
    bench.press("2028-02-29");
    assert_eq!(bench.text_in(FIELD), "2028-02-29 13:45");
}

#[test]
fn the_calendar_follows_what_is_typed() {
    let bench = with_editor();
    open(&bench);
    type_instead(&bench, "2028-02-");
    // Not finished: the calendar waits.
    assert_eq!(month(&bench), (2026, 12));
    assert_eq!(chosen(&bench), ["2026-12-28"]);
    // The second of the month, until the next digit comes.
    bench.type_text("2");
    assert_eq!(chosen(&bench), ["2028-02-02"]);
    bench.type_text("9");
    assert_eq!(month(&bench), (2028, 2));
    assert_eq!(chosen(&bench), ["2028-02-29"]);
    assert!(is_open(&bench));
    // The other form is understood as well.
    type_instead(&bench, "1.3.2029");
    assert_eq!(chosen(&bench), ["2029-03-01"]);
    // Enter only closes the calendar and does not save.
    bench.key(Key::Return);
    assert!(!is_open(&bench));
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_eq!(bench.text_in(FIELD), "1.3.2029");
}

#[test]
fn escape_closes_the_calendar_before_the_editor() {
    let bench = with_editor();
    open(&bench);
    bench.key(Key::Escape);
    assert!(!is_open(&bench));
    assert_eq!(
        (bench.page(), bench.question()),
        (Page::EntryEditor, Question::None)
    );
    assert_eq!(bench.text_in(FIELD), "2026-12-28");
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::LeaveEditor);
}

#[test]
fn the_keyboard_alone_is_enough() {
    let bench = with_editor();
    bench.click_at(&field(&bench), 1);
    bench.key(Key::Escape);
    bench.key_with(Key::Alt, Key::DownArrow);
    assert!(is_open(&bench));
    // The first arrow leads into the days.
    assert_eq!(pointed(&bench), [""; 0]);
    bench.key(Key::DownArrow);
    assert_eq!(pointed(&bench), ["2026-12-28"]);
    for (key, day) in [
        (Key::RightArrow, "2026-12-29"),
        (Key::DownArrow, "2027-01-05"),
        (Key::LeftArrow, "2027-01-04"),
        (Key::UpArrow, "2026-12-28"),
        (Key::PageDown, "2027-01-28"),
        (Key::PageUp, "2026-12-28"),
        (Key::End, "2027-01-03"),
        (Key::Home, "2026-12-28"),
    ] {
        bench.key(key);
        assert_eq!(pointed(&bench), [day], "{key:?}");
    }
    bench.key_with(Key::Shift, Key::PageDown);
    assert_eq!(pointed(&bench), ["2027-12-28"]);
    // Whoever types is back in the text.
    bench.key(Key::Backspace);
    assert_eq!(pointed(&bench), [""; 0]);
    assert_eq!(bench.text_in(FIELD), "2026-12-2");
    bench.type_text("8");
    bench.key(Key::DownArrow);
    bench.key(Key::RightArrow);
    bench.key(Key::Return);
    assert!(!is_open(&bench));
    assert_eq!(bench.text_in(FIELD), "2026-12-29");
    assert_eq!(bench.page(), Page::EntryEditor);
    // The next field closes it.
    bench.key_with(Key::Alt, Key::DownArrow);
    bench.key(Key::Tab);
    bench.redraw();
    assert!(!is_open(&bench));
}

#[test]
fn a_click_beside_the_calendar_closes_only_the_calendar() {
    let bench = with_editor();
    open(&bench);
    let cancel = bench.all("Cancel").remove(0);
    bench.click_at(&cancel, 1);
    assert!(!is_open(&bench));
    assert_eq!(
        (bench.page(), bench.question()),
        (Page::EntryEditor, Question::None)
    );
    // The caret has not left the field.
    bench.type_text(" 08:00");
    assert_eq!(bench.text_in(FIELD), "2026-12-28 08:00");
}

#[test]
fn an_empty_field_begins_with_today() {
    let bench = with_editor();
    bench.enter(FIELD, "");
    open(&bench);
    let today = date::day_text(Time::now(), DateForm::International, &TwoHoursAhead);
    assert_eq!(marked(&bench, |day| day.today), [today.as_str()]);
    assert_eq!(chosen(&bench), [""; 0]);
    bench.key(Key::DownArrow);
    bench.key(Key::Return);
    assert_eq!(bench.text_in(FIELD), today);
}

#[test]
fn there_is_nothing_beyond_the_last_year() {
    let bench = with_editor();
    bench.enter(FIELD, "9999-11-15");
    open(&bench);
    bench.press("Next month");
    assert_eq!(month(&bench), (9999, 12));
    for next in ["Next month", "Next year"] {
        bench.press(next);
        assert_eq!(month(&bench), (9999, 12));
    }
    assert!(bench.has("9999-12-30") && !bench.has("9999-12-31"));
    bench.press("9999-12-30");
    assert_eq!(bench.text_in(FIELD), "9999-12-30");
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    bench.run(Command::EditEntry);
    bench.enter(FIELD, "0001-02-15");
    open(&bench);
    for _ in 0..3 {
        bench.press("Previous month");
    }
    assert_eq!(month(&bench), (1, 1));
}

/// 9999-12-31 23:59:59 in UTC, which other programs write for "never", and a
/// usual time with seconds that the field does not show.
const EXACT: [i64; 2] = [315_537_897_599, 63_902_131_187];

#[test]
fn an_expiry_that_nobody_touches_stays_exact_to_the_second() {
    for seconds in EXACT {
        std::thread::spawn(move || {
            let exact = Value::Known(Time::from_seconds(seconds));
            let (bench, path) = open_filled_on_shelf(Vec::new(), |database, now| {
                let root = database.root.uuid;
                let group = sample::group(database, root, "Shops", 1, now)?;
                let usual = sample::usual("Mail", "somebody", "", 0);
                sample::entry(database, root, &usual, now, |version| {
                    let times = version.times.get_or_insert_default();
                    (times.expires, times.expiry) = (Value::Known(true), exact.clone());
                    Ok(())
                })?;
                let group = database.group_mut(group).expect("just added");
                let times = group.times.get_or_insert_default();
                (times.expires, times.expiry) = (Value::Known(true), exact.clone());
                Ok(())
            });
            bench.select("Mail");
            bench.run(Command::EditEntry);
            // Whoever only looks at the calendar changes nothing.
            open(&bench);
            bench.press("Next month");
            bench.key(Key::Escape);
            bench.enter("Title", "Post");
            bench.press("Save");
            assert_eq!(bench.page(), Page::Main);
            bench.select_in_tree("Shops");
            bench.run(Command::EditGroup);
            open(&bench);
            bench.key(Key::Escape);
            bench.enter("Name", "Stores");
            bench.press("Save");
            sample::read(&path, |database| {
                let group = &database.root.groups[0];
                let entry = &database.root.entries[0].current;
                assert_eq!((group.name(), entry.title()), ("Stores", "Post"));
                for times in [&group.times, &entry.times] {
                    assert_eq!(times.as_ref().unwrap().expiry, exact);
                }
            });
        })
        .join()
        .unwrap();
    }
}

#[test]
fn without_expiry_the_date_is_visible_but_not_usable() {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.add_entry("Mail");
    let is_usable = || {
        let is_usable = field(&bench).accessible_enabled().unwrap();
        assert_eq!(bench.is_enabled("Calendar"), is_usable);
        is_usable
    };
    let expires = |expires| {
        let editor = bench.window.global::<EntryEditor>();
        editor.invoke_set_expires(expires);
        bench.settle();
    };
    bench.run(Command::EditEntry);
    assert!(!is_usable() && !bench.is_enabled("In a year"));
    // The file has a date for every entry, here the one of its creation.
    assert_eq!(bench.text_in(FIELD), "");
    bench.click_at(&field(&bench), 1);
    bench.type_text("2030-01-01");
    bench.enter(FIELD, "2030-01-01");
    assert!(!is_open(&bench));
    assert_eq!(bench.text_in(FIELD), "");

    // A year from today, and not a day that is over.
    expires(true);
    assert!(is_usable() && bench.is_enabled("In a year"));
    let suggested = bench.text_in(FIELD);
    let today = date::expiry_text(Time::now(), DateForm::International, &TwoHoursAhead);
    assert!(suggested > today, "{suggested} after {today}");
    // Switched off, the date stays to be seen, and it comes back.
    bench.enter(FIELD, "2031-05-06");
    open(&bench);
    expires(false);
    assert!(!is_open(&bench) && !is_usable());
    assert_eq!(bench.text_in(FIELD), "2031-05-06");
    expires(true);
    assert_eq!(bench.text_in(FIELD), "2031-05-06");
    bench.press("Save");

    bench.run(Command::NewGroup);
    assert!(!is_usable());
    bench.window.global::<GroupForm>().invoke_set_expires(true);
    bench.settle();
    assert!(is_usable() && !bench.text_in(FIELD).is_empty());
}

#[test]
fn a_group_has_the_same_calendar() {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.run(Command::NewGroup);
    bench.type_text("Insurance");
    bench.window.global::<GroupForm>().invoke_set_expires(true);
    bench.settle();
    bench.enter(FIELD, "2026-12-28");
    open(&bench);
    bench.press("2027-01-06");
    assert_eq!(bench.text_in(FIELD), "2027-01-06");
    open(&bench);
    bench.key(Key::Escape);
    assert!(!is_open(&bench));
    assert!(bench.has(FIELD), "the dialog is still open");
    bench.press("Create");
    assert!(bench.rows(TREE).contains(&"Insurance".to_owned()));
}

/// Where the calendar is: left, top, right and bottom end.
fn frame(element: &ElementHandle) -> [f32; 4] {
    let (corner, size) = (element.absolute_position(), element.size());
    [
        corner.x,
        corner.y,
        corner.x + size.width,
        corner.y + size.height,
    ]
}

#[test]
fn the_calendar_is_inside_the_window_and_beside_the_field() {
    let bench = with_editor();
    for (text_size, width, height, is_right) in [
        (0, 1200, 760, true),
        (0, 760, 700, false),
        (0, 760, 480, false),
        (0, 360, 720, false),
        (-2, 1200, 760, true),
        (6, 1500, 900, true),
        (6, 840, 900, false),
        (6, 360, 1000, false),
        (6, 320, 1000, false),
    ] {
        bench.enlarge(text_size);
        bench
            .stage
            .resize(bench.window.window(), (width, height), 1.0);
        bench.redraw();
        open(&bench);
        bench.redraw();
        let calendar = bench
            .all("Calendar")
            .into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::Groupbox));
        let [left, top, right, bottom] = frame(&calendar.unwrap());
        let [_, field_top, field_right, field_bottom] = frame(&field(&bench));
        let size = format!("{text_size}, {width} x {height}: {left} {top} {right} {bottom}");
        #[allow(clippy::cast_precision_loss)]
        let (width, height) = (width as f32, height as f32);
        assert!(left >= 8.0 && top >= 8.0, "{size}");
        assert!(right <= width - 8.0 && bottom <= height - 8.0, "{size}");
        // The user sees what is typed.
        assert_eq!(left >= field_right, is_right, "{size}");
        assert!(
            is_right || top >= field_bottom || bottom <= field_top,
            "{size}, field {field_top} {field_bottom}"
        );
        bench.key(Key::Escape);
    }
}

#[test]
fn the_calendar_speaks_german() {
    let bench = Bench::with(
        std::sync::Arc::new(TestFolder::new()),
        Setup {
            language: Some("de_DE"),
            ..Setup::default()
        },
    );
    bench.create_database("Beispiel");
    bench.add_entry("Post");
    bench.run(Command::EditEntry);
    bench
        .window
        .global::<EntryEditor>()
        .invoke_set_expires(true);
    bench.settle();
    bench.enter(FIELD, "28.03.2026");
    let label = |text: &str| {
        !ElementHandle::find_by_accessible_label(&bench.window, text)
            .collect::<Vec<_>>()
            .is_empty()
    };
    bench.click_at(&field(&bench), 1);
    assert!(label("März") && label("Mo") && label("So") && !label("Su"));
    bench.press("Next month");
    assert!(label("April"));
    // Monday is the first day of the week: 30 March is the first cell.
    let days = bench.window.global::<DatePicker>().get_days();
    assert_eq!(days.row_data(0).unwrap().date, "30.03.2026");
    bench.click_at(&bench.all("01.04.2026")[0], 1);
    assert_eq!(bench.text_in(FIELD), "01.04.2026");
}

#[test]
fn locking_closes_the_calendar() {
    let bench = with_editor();
    open(&bench);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!is_open(&bench));
    assert_eq!(
        bench.window.global::<DatePicker>().get_days().row_count(),
        0
    );
}

#[test]
fn a_question_closes_the_calendar() {
    let bench = with_editor();
    open(&bench);
    assert!(!bench.window.invoke_close_asked());
    bench.settle();
    assert_eq!(bench.question(), Question::LeaveEditor);
    assert!(!is_open(&bench));
}
