//! The page with the settings of a database, and its central file: the one that
//! several devices keep in sync (SYNC-30 to SYNC-32a).
//!
//! The configuration can hold several targets. The page has one, the first.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use keemesh_core::model::Time;
use keemesh_service::{
    Error,
    config::Target,
    sync::{
        CheckedPlace, Expected, FollowUp, PlaceJob, Question as SyncQuestion, Status, TargetPlace,
        TargetState,
    },
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    files::Purpose,
    questions::{FileFacts, Pending, Subject},
    tab::{Tab, TabId},
};
use crate::{
    generated::{Answer, DatabaseSettings, MainWindow, Notice, Page, Question, SyncInfo, Topic},
    presenter::{date, problem},
};

/// The choice of a central file, until a sync has begun with it.
#[derive(Debug, Default)]
pub(super) struct Choice {
    /// The place that is being looked at.
    pub(super) checking: Option<(PathBuf, Expected)>,
    /// The code of the error why the last one cannot be used.
    problem: &'static str,
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<DatabaseSettings>();
        on_relocate => |desk| desk.choose_file(Purpose::NewPlace);
        on_choose_central => |desk| desk.choose_file(Purpose::CentralFile);
        on_create_central => |desk| desk.choose_file(Purpose::NewCentralFile);
        on_sync_now => |desk| {
            if let Some(id) = desk.usable_tab() {
                desk.sync_by_hand(id);
            }
        };
        on_solve => |desk| desk.ask_about_sync();
        on_forget_central => |desk| desk.ask_to_forget_central();
    }
}

fn path_of(target: &Target) -> Option<&Path> {
    match target.place() {
        TargetPlace::LocalPath(path) => Some(path),
        _ => None,
    }
}

/// The question to which the user can agree, for the code of a state.
fn question_about(code: &str) -> Option<Question> {
    match code {
        "target-missing" => Some(Question::CreateCentralAgain),
        "target-unreadable" => Some(Question::ReplaceCentral),
        "confirm-clocks" | "confirm-future" => Some(Question::SyncWithOtherClock),
        "confirm-cost" => Some(Question::OpenCostlyCentral),
        "confirm-conversion" => Some(Question::ConvertCentral),
        "old-format" => Some(Question::ConvertDatabase),
        _ => None,
    }
}

impl Desk {
    pub(super) fn open_database_settings(&mut self) {
        if let Some(id) = self.usable_tab()
            && let Some(tab) = self.tab_mut(id)
        {
            tab.view.is_settings_open = true;
            tab.sync.choice.problem = "";
            tab.relocation.problem.clear();
        }
    }

    pub(super) fn close_database_settings(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.view.is_settings_open = false;
        }
    }

    fn central(&self, tab: &Tab) -> Option<&Target> {
        self.config.targets(tab.session.path()).first()
    }

    /// The state from the last sync since the database was unlocked, as long as
    /// it is still the present one.
    fn live_state<'a>(&self, tab: &'a Tab) -> Option<&'a TargetState> {
        let target = self.central(tab)?;
        let mut states = tab.sync.states.iter();
        let (_, state) = states.find(|(id, _)| *id == target.id())?;
        (target.status() == Some(state.code())).then_some(state)
    }

    /// The code of how the database stands with its central file.
    fn sync_state(&self, tab: &Tab) -> String {
        match tab.sync.problem {
            Some(code @ problem::JOB_LOST) => return code.to_owned(),
            Some(code) if code == Error::OldFormat.code() => return code.to_owned(),
            _ => {}
        }
        let status = self.central(tab).and_then(Target::status);
        match status {
            // What it was about is not known any more. The next sync finds it
            // out again.
            Some(code) if code.starts_with("confirm-") && self.live_state(tab).is_none() => {
                Status::Pending.code().to_owned()
            }
            status => status.unwrap_or_default().to_owned(),
        }
    }

    /// How the database that is shown stands with its central file.
    fn sync_info(&self, tab: &Tab) -> SyncInfo {
        let Some(target) = self.central(tab) else {
            return SyncInfo::default();
        };
        let text = |seconds: Option<i64>| {
            let time = seconds.and_then(Time::from_unix);
            let text = |time| date::moment_text(time, self.date_form(), self.local_time.as_ref());
            time.map(text).unwrap_or_default().into()
        };
        let last = target.last_synced();
        let last = last.and_then(|last| last.duration_since(UNIX_EPOCH).ok());
        let last = last.and_then(|last| i64::try_from(last.as_secs()).ok());
        let (device, other) = match self.live_state(tab) {
            Some(TargetState::Asked(Status::Confirm(question))) => match question {
                SyncQuestion::Clocks { device, target } => (Some(*device), Some(*target)),
                SyncQuestion::FromTheFuture { device, change } => (Some(*device), Some(*change)),
                _ => (None, None),
            },
            _ => (None, None),
        };
        SyncInfo {
            has_central: true,
            path: path_of(target)
                .map(|path| path.to_string_lossy().as_ref().into())
                .unwrap_or_default(),
            state: self.sync_state(tab).into(),
            reason: tab.sync.problem.unwrap_or_default().into(),
            syncing: tab.session.is_syncing(),
            last: text(last),
            device_time: text(device.map(|moment| moment.seconds())),
            other_time: text(other.map(|moment| moment.seconds())),
        }
    }

    /// Shows the page and what the sign in the bar tells. Nothing of a database
    /// that is locked.
    pub(super) fn show_central(&self, window: &MainWindow) {
        let page = window.global::<DatabaseSettings>();
        let tab = self.current_tab().and_then(|id| self.tab(id));
        let Some(tab) = tab.filter(|tab| tab.has_content()) else {
            page.set_sync(SyncInfo::default());
            page.set_path("".into());
            page.set_problem("".into());
            page.set_place_problem("".into());
            page.set_moving(false);
            page.set_checking(false);
            page.set_uses_key_file(false);
            return;
        };
        page.set_sync(self.sync_info(tab));
        page.set_path(tab.session.path().to_string_lossy().as_ref().into());
        page.set_problem(tab.sync.choice.problem.into());
        page.set_place_problem(tab.relocation.problem.as_str().into());
        page.set_moving(tab.relocation.moving.is_some());
        page.set_checking(tab.sync.choice.checking.is_some());
        page.set_uses_key_file(tab.unlock.has_key_file());
    }

    /// The user has chosen a place. It is looked at before anything changes, and
    /// what is there stays as it is.
    pub(super) fn choose_central(&mut self, id: TabId, mut path: PathBuf, expected: Expected) {
        if expected == Expected::Nothing && path.extension().is_none() {
            path.set_extension("kdbx");
        }
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.has_content()) else {
            return;
        };
        let wanted = (path.clone(), expected);
        tab.sync.choice = Choice {
            checking: Some(wanted.clone()),
            problem: "",
        };
        let job = PlaceJob {
            place: TargetPlace::LocalPath(path),
            expected,
            working_copy: tab.session.path().to_owned(),
        };
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                // The user may have locked the database, which forgets the
                // choice.
                let Some(tab) = desk.tab_mut(id) else { return };
                if tab.sync.choice.checking.as_ref() != Some(&wanted) {
                    return;
                }
                tab.sync.choice.checking = None;
                match result {
                    Some(Ok(checked)) => desk.use_central(id, checked),
                    Some(Err(error)) => tab.sync.choice.problem = error.code(),
                    None => tab.sync.choice.problem = problem::JOB_LOST,
                }
            },
        );
    }

    /// Makes a place the central file, instead of the one before, and starts with
    /// a sync.
    fn use_central(&mut self, id: TabId, checked: CheckedPlace) {
        let now = self.now();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let path = tab.session.path().to_owned();
        let new = match self.config.add_checked_target(&path, checked) {
            Ok(new) => new,
            Err(error) => {
                tab.sync.choice.problem = error.code();
                return;
            }
        };
        let targets = self.config.targets(&path).iter().map(Target::id);
        for old in targets.filter(|old| *old != new).collect::<Vec<_>>() {
            self.config.remove_target(&path, old);
        }
        // One that is running knows only the old place.
        tab.session.cancel_sync();
        tab.sync.forget_states();
        tab.sync.schedule.triggered(now);
        self.config.note_saves(&tab.session, SystemTime::now());
        self.tell_what_sync_asks(id);
        self.save_config();
        self.start_due_sync(id);
    }

    /// A new database is only on this device. The user is asked once whether others
    /// are to have it as well.
    pub(super) fn offer_central(&mut self, id: TabId) {
        self.ask(Pending::about(Question::SetUpCentral, Subject::Tab(id)));
    }

    /// The user wants a central file for a new database, so it is a new file as
    /// well. If they choose no place, the page says what else is possible.
    pub(super) fn set_up_central(&mut self) {
        self.open_database_settings();
        self.choose_file(Purpose::NewCentralFile);
    }

    fn ask_to_forget_central(&mut self) {
        self.ask_about_central(Question::ForgetCentral);
    }

    /// Asks what the sync cannot decide itself. Nothing happens without a "yes".
    fn ask_about_sync(&mut self) {
        let tab = self.usable_tab().and_then(|id| self.tab(id));
        if let Some(question) = tab.and_then(|tab| question_about(&self.sync_state(tab))) {
            self.ask_about_central(question);
        }
    }

    fn ask_about_central(&mut self, question: Question) {
        let Some(id) = self.usable_tab() else { return };
        let target = self.tab(id).and_then(|tab| self.central(tab));
        let Some(target) = target else { return };
        let path = path_of(target).unwrap_or(Path::new(""));
        let file = FileFacts {
            path: path.to_string_lossy().into_owned(),
            ..FileFacts::default()
        };
        self.ask(Pending::about(question, Subject::Tab(id)).with_file(file));
    }

    /// The user has answered a question about the central file.
    pub(super) fn answered_about_central(&mut self, id: TabId, question: Question, answer: Answer) {
        if answer == Answer::Back {
            return;
        }
        if question == Question::ForgetCentral {
            return self.forget_central(id);
        }
        // A sync that has ended behind the question can have found something
        // else. The answer is not for that.
        let Some(tab) = self.tab(id) else { return };
        if question_about(&self.sync_state(tab)) != Some(question) {
            return;
        }
        let state = self.live_state(tab);
        let costs = match state {
            Some(TargetState::Asked(Status::Confirm(SyncQuestion::Cost(costs)))) => costs.clone(),
            _ => Vec::new(),
        };
        let place = tab.session.path().to_owned();
        let target = self.central(tab).map(Target::id);
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let agreed = &mut tab.sync.consent.agreed;
        match question {
            Question::CreateCentralAgain => agreed.create_again = true,
            Question::ReplaceCentral => agreed.replace_unreadable = true,
            Question::SyncWithOtherClock => {
                agreed.other_clock = true;
                if let Some(target) = target.filter(|_| answer == Answer::Other) {
                    let config = &mut self.config;
                    config.change_target(&place, target, |target| target.allows_other_clock = true);
                }
            }
            Question::OpenCostlyCentral => tab.sync.agreed_costs.extend(costs),
            Question::ConvertCentral => agreed.conversion = true,
            Question::ConvertDatabase => tab.sync.consent.may_convert = true,
            _ => return,
        }
        self.save_config();
        self.sync_by_hand(id);
    }

    /// The database is no longer kept in sync. Both files stay (DB-10).
    fn forget_central(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let path = tab.session.path().to_owned();
        let targets = self.config.targets(&path).iter().map(Target::id);
        for target in targets.collect::<Vec<_>>() {
            self.config.remove_target(&path, target);
        }
        tab.session.cancel_sync();
        tab.sync.forget_states();
        self.config.note_saves(&tab.session, SystemTime::now());
        self.tell_what_sync_asks(id);
        self.save_config();
    }

    /// Tells the user once that the sync needs them, and stops doing so when it
    /// does not any more (SYNC-29).
    pub(super) fn tell_what_sync_asks(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let state = self.sync_state(tab);
        let is_asking = |state: &TargetState| state.follow_up() == FollowUp::User;
        let is_asking = self.live_state(tab).is_some_and(is_asking)
            || question_about(&state) == Some(Question::ConvertDatabase);
        let asks = if is_asking { state } else { String::new() };
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.sync.told == asks {
            return;
        }
        tab.notices
            .retain(|notice| notice.topic != Topic::CentralFileAsks);
        if !asks.is_empty() {
            tab.notices.push(Notice {
                topic: Topic::CentralFileAsks,
                error: asks.as_str().into(),
                ..Notice::default()
            });
        }
        tab.sync.told = asks;
    }

    /// Whether a message is of no use because the page says it itself.
    pub(super) fn is_told_by_page(&self, topic: Topic) -> bool {
        topic == Topic::CentralFileAsks && self.page() == Page::DatabaseSettings
    }
}
