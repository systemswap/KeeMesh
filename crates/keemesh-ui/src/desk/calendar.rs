//! The calendar beside the field for an expiry date (UI-50b).

use slint::ComponentHandle;

use super::{Desk, Handle, connect, convert::place, dialogs::OpenDialog};
use crate::{
    generated::{CalendarDay, DateOwner, DatePicker, DayMove, EditorSection, MainWindow},
    presenter::{
        calendar::{Day, Month, Weekday},
        date,
    },
};

const MONTHS_PER_YEAR: i64 = 12;

/// The calendar while it is open.
pub(super) struct Calendar {
    /// The field that it belongs to.
    owner: DateOwner,
    /// The text that the calendar has followed last. As long as the user pages
    /// through the months, the text does not lead back.
    text: Option<String>,
    month: Month,
    chosen: Option<Day>,
    /// The day at which the keyboard is. `None` while it is in the text.
    pointed: Option<Day>,
}

impl Calendar {
    /// Shows the day that has been typed. A text that is no date yet changes
    /// nothing.
    fn follow(&mut self, text: String) {
        if self.text.as_ref() == Some(&text) {
            return;
        }
        if let Some(day) = date::day_in(&text) {
            self.chosen = Some(day);
            self.month = day.month();
        }
        self.pointed = None;
        self.text = Some(text);
    }

    /// Moves the keyboard through the days. The first arrow key leads from the
    /// text into them.
    fn step(&mut self, step: DayMove, today: Option<Day>, first: Weekday) {
        let months = match step {
            DayMove::MonthBack => -1,
            DayMove::MonthOn => 1,
            DayMove::YearBack => -MONTHS_PER_YEAR,
            DayMove::YearOn => MONTHS_PER_YEAR,
            _ => 0,
        };
        let Some(day) = self.pointed else {
            self.month = self.month.plus(months);
            if months == 0 {
                let is_shown = |day: &Day| day.month() == self.month;
                let day = self.chosen.filter(is_shown).or(today.filter(is_shown));
                self.pointed = Some(day.unwrap_or(self.month.first_day()));
            }
            return;
        };
        let day = match step {
            DayMove::Left => day.plus_days(-1),
            DayMove::Right => day.plus_days(1),
            DayMove::Up => day.plus_days(-7),
            DayMove::Down => day.plus_days(7),
            DayMove::WeekStart => day.end_of_week(first, false),
            DayMove::WeekEnd => day.end_of_week(first, true),
            _ => day.plus_months(months),
        };
        self.pointed = Some(day);
        self.month = day.month();
    }

    fn turn(&mut self, months: i64) {
        self.month = self.month.plus(months);
        self.pointed = None;
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<DatePicker>();
        on_open => |desk, owner| desk.open_calendar(owner);
        on_close => |desk| desk.calendar = None;
        on_turn => |desk, months| if let Some(calendar) = &mut desk.calendar {
            calendar.turn(months.into());
        };
        on_move => |desk, step| desk.step_calendar(step);
        on_choose => |desk, index| desk.choose_day_at(index);
        on_choose_pointed => |desk| {
            let day = desk.calendar.as_ref().and_then(|calendar| calendar.pointed);
            desk.choose_day(day);
        };
    }
}

impl Desk {
    /// The day that it is for the user.
    pub(super) fn today(&self) -> Option<Day> {
        date::today((self.date)(), self.local_time.as_ref())
    }

    fn open_calendar(&mut self, owner: DateOwner) {
        self.calendar = self.today().map(|today| Calendar {
            owner,
            text: None,
            month: today.month(),
            chosen: None,
            pointed: None,
        });
    }

    /// The text of the field for which the calendar is open. `None` if the
    /// field is not there any more, or not on top.
    fn text_for_calendar(&self, owner: DateOwner) -> Option<String> {
        if !self.questions.is_empty() || self.path_request.is_some() {
            return None;
        }
        match (owner, &self.open_dialog) {
            (DateOwner::Entry, OpenDialog::None) => {
                let editor = self.tab(self.usable_tab()?)?.editor.as_ref()?;
                let is_shown = editor.section == EditorSection::Entry && editor.draft.expires();
                is_shown.then(|| editor.draft.expiry_text().to_owned())
            }
            (DateOwner::Group, OpenDialog::Group(dialog)) => {
                let is_shown = dialog.form.properties.expires;
                is_shown.then(|| dialog.form.expiry_text.clone())
            }
            _ => None,
        }
    }

    fn step_calendar(&mut self, step: DayMove) {
        let (today, first) = (self.today(), Weekday::first_of_week(self.date_form()));
        if let Some(calendar) = &mut self.calendar {
            calendar.step(step, today, first);
        }
    }

    fn choose_day_at(&mut self, index: i32) {
        let first = Weekday::first_of_week(self.date_form());
        let days = self
            .calendar
            .as_ref()
            .map(|calendar| calendar.month.days(first));
        let day = days
            .zip(place(index))
            .and_then(|(days, index)| *days.get(index)?);
        self.choose_day(day);
    }

    /// Enters a day into the field and closes the calendar.
    fn choose_day(&mut self, day: Option<Day>) {
        let owner = self.calendar.as_ref().map(|calendar| calendar.owner);
        let text = owner.and_then(|owner| self.text_for_calendar(owner));
        let Some((owner, text, day)) = owner
            .zip(text)
            .zip(day)
            .map(|((owner, text), day)| (owner, text, day))
        else {
            return;
        };
        let text = date::with_day(&text, day, self.date_form());
        match owner {
            DateOwner::Entry => self.set_expiry_of_entry(&text),
            DateOwner::Group => self.set_expiry_of_group(&text),
            DateOwner::None => {}
        }
        self.calendar = None;
    }

    pub(super) fn show_calendar(&mut self, window: &MainWindow) {
        let picker = window.global::<DatePicker>();
        let owner = self.calendar.as_ref().map(|calendar| calendar.owner);
        let text = owner.and_then(|owner| self.text_for_calendar(owner));
        let (today, form) = (self.today(), self.date_form());
        let first = Weekday::first_of_week(form);
        let calendar = self.calendar.as_mut().zip(text);
        let Some((calendar, text)) = calendar else {
            self.calendar = None;
            if picker.get_owner() != DateOwner::None {
                // The day that is chosen comes from the content.
                picker.set_owner(DateOwner::None);
                picker.set_in_days(false);
                self.lists.days.set(Vec::new());
            }
            return;
        };
        calendar.follow(text);
        let month = calendar.month;
        let days = month.days(first).map(|day| {
            let Some(day) = day else {
                return CalendarDay::default();
            };
            CalendarDay {
                number: day.date().day.into(),
                date: date::text_of(day, form).into(),
                outside: day.month() != month,
                today: Some(day) == today,
                chosen: Some(day) == calendar.chosen,
                pointed: Some(day) == calendar.pointed,
            }
        });
        self.lists.days.set(days.to_vec());
        picker.set_year(i32::try_from(month.year()).unwrap_or(0));
        picker.set_month(month.number().into());
        picker.set_first_weekday(first.0.into());
        picker.set_in_days(calendar.pointed.is_some());
        picker.set_owner(calendar.owner);
    }
}
