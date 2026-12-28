//! Unlocking a database (KDBX-07, SEC-45).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    self as core,
    crypto::Progress,
    kdbx::{Confirmed, Cost, CostKind as Kind},
};
use keemesh_service::{
    Error, JobControl, RevealJob, Revealed, Session, SessionState, Unlocked,
    config::{Registered, RescueCopy},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    convert::file_name,
    entered::{Entered, Meanings},
    files::Purpose,
    tab::TabId,
};
use crate::{
    generated::{CostKind, CostRow, MainWindow, Notice, SecretInput, Topic, Unlock},
    presenter::problem,
};

/// What has been entered to unlock a database. The password is in the field
/// for secrets.
#[derive(Default)]
pub(super) struct UnlockForm {
    key_file: Option<PathBuf>,
    problem: &'static str,
    /// What the file demands, until the user has agreed.
    costs: Vec<Cost>,
    confirmed: Confirmed,
    job: Option<Arc<JobControl>>,
    /// The file with changes that an automatic lock could not save, and the
    /// code of the error. The user has not confirmed it yet.
    rescued: Option<(PathBuf, String)>,
}

impl UnlockForm {
    pub(super) fn new(key_file: Option<PathBuf>, rescued: &[RescueCopy]) -> Self {
        Self {
            key_file,
            rescued: rescued
                .last()
                .map(|copy| (copy.path.clone(), String::new())),
            ..Self::default()
        }
    }

    /// Whether the key is being derived and checked.
    pub(super) fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// Stops a job that runs. Its result does not count any more.
    pub(super) fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
    }

    /// For the next unlocking. The key file stays selected.
    pub(super) fn start_afresh(&mut self) {
        self.cancel();
        self.problem = "";
    }

    pub(super) fn show_rescued(&mut self, path: &Path, because: String) {
        self.rescued = Some((path.to_owned(), because));
    }

    pub(super) fn set_key_file(&mut self, path: Option<PathBuf>) {
        self.key_file = path;
        self.problem = "";
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Unlock>();
        on_unlock => |desk| desk.unlock();
        on_cancel => |desk| desk.with_unlock_form(UnlockForm::cancel);
        on_confirm_costs => |desk| desk.with_unlock_form(|form| {
            form.confirmed = Confirmed::values(std::mem::take(&mut form.costs));
        });
        on_refuse_costs => |desk| desk.refuse_costs();
        on_choose_key_file => |desk| desk.choose_file(Purpose::KeyFile);
        on_remove_key_file => |desk| desk.with_unlock_form(|form| form.set_key_file(None));
        on_rescue_read => |desk| desk.with_unlock_form(|form| form.rescued = None);
        // The progress is read whenever the page is shown.
        on_poll => |_desk| ();
    }
}

impl Desk {
    fn with_unlock_form(&mut self, act: impl FnOnce(&mut UnlockForm)) {
        if let Some(tab) = self.current_tab().and_then(|id| self.tab_mut(id)) {
            act(&mut tab.unlock);
        }
    }

    /// Looks what the key derivation demands, before the user types a
    /// password (KDBX-07). It also finds out whether there is a database.
    pub(super) fn look_at_costs(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let job = tab.session.cost_job();
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                let Some(tab) = desk.tab_mut(id).filter(|tab| !tab.has_content()) else {
                    return;
                };
                match result {
                    Some(Ok(costs)) => tab.unlock.costs = costs,
                    Some(Err(error)) => tab.unlock.problem = error.code(),
                    None => tab.unlock.problem = problem::JOB_LOST,
                }
            },
        );
    }

    /// The user does not want to unlock such a file.
    fn refuse_costs(&mut self) {
        if let Some(id) = self.current_tab() {
            self.leave(id, keemesh_service::Occasion::Close);
            self.place = Place::Start;
        }
    }

    fn unlock(&mut self) {
        let Some(id) = self.current_tab() else { return };
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.unlock.job.is_some() || !tab.unlock.costs.is_empty() || tab.has_content() {
            return;
        }
        let entered = Entered {
            password: self.secrets.take(SecretInput::Unlock),
            key_file: tab.unlock.key_file.clone(),
        };
        let control = Arc::new(JobControl::default());
        tab.unlock.job = Some(Arc::clone(&control));
        tab.unlock.problem = "";
        if tab.session.state() == SessionState::Hidden {
            self.reveal(id, entered, control);
        } else {
            self.open(id, entered, control);
        }
    }

    /// Reads the file with the key that was entered.
    fn open(&mut self, id: TabId, entered: Entered, control: Arc<JobControl>) {
        let Some(tab) = self.tab(id) else { return };
        let path = tab.session.path().to_owned();
        let confirmed = tab.unlock.confirmed.clone();
        let used_key_file = entered.key_file.clone();
        let own = Arc::clone(&control);
        self.jobs.run(
            move || {
                entered.meanings()?.try_each(|credentials| {
                    let session = Session::new(path.clone());
                    let job = session.unlock_job(credentials, confirmed.clone());
                    job.run(own.as_ref())
                })
            },
            move |desk, result| {
                if let Some(unlocked) = desk.checked(id, &control, result) {
                    desk.unlocked(id, unlocked, used_key_file);
                }
            },
        );
    }

    /// Checks the key for a database that is still in memory.
    fn reveal(&mut self, id: TabId, entered: Entered, control: Arc<JobControl>) {
        self.jobs.run(
            move || entered.meanings(),
            move |desk, result| {
                let meanings = match result {
                    Some(Ok(meanings)) => meanings,
                    result => {
                        let _: Option<Meanings> = desk.checked(id, &control, result);
                        return;
                    }
                };
                let Some(tab) = desk.tab(id) else { return };
                let attempts = meanings.map(|credentials| tab.session.reveal_job(credentials));
                let own = Arc::clone(&control);
                desk.jobs.run(
                    move || attempts.run(|job: RevealJob| job.run(own.as_ref())),
                    move |desk, result| {
                        if let Some(revealed) = desk.checked(id, &control, result) {
                            desk.revealed(id, revealed);
                        }
                    },
                );
            },
        );
    }

    /// Takes over how the check of a key has ended. Returns what it has
    /// brought, unless the user has cancelled it.
    fn checked<T>(
        &mut self,
        id: TabId,
        control: &Arc<JobControl>,
        result: Option<keemesh_service::Result<T>>,
    ) -> Option<T> {
        let form = &mut self.tab_mut(id)?.unlock;
        let is_wanted = |job: &Arc<JobControl>| Arc::ptr_eq(job, control);
        if !form.job.as_ref().is_some_and(is_wanted) {
            return None;
        }
        form.job = None;
        match result {
            Some(Ok(result)) => return Some(result),
            Some(Err(Error::Core(core::Error::ConfirmationNeeded(costs)))) => form.costs = costs,
            Some(Err(error)) => form.problem = error.code(),
            None => form.problem = problem::JOB_LOST,
        }
        None
    }

    /// Shows a database again that was hidden, with every change.
    fn revealed(&mut self, id: TabId, revealed: Revealed) {
        let now = self.now();
        let Some(tab) = self.tab_mut(id) else { return };
        if !tab.session.revealed(revealed) {
            tab.unlock.problem = Error::Locked.code();
            return;
        }
        tab.unlock.start_afresh();
        tab.unlock.rescued = None;
        tab.hidden_for = None;
        tab.leaving = None;
        self.auto_lock.restart(now);
        self.tell_of_rescued_copies(id);
        self.start_browsing(id);
    }

    /// Copies with changes that could not be saved, until the user has dealt
    /// with them.
    fn tell_of_rescued_copies(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        for copy in self.config.rescued(tab.session.path()) {
            let shown = copy.path.to_string_lossy();
            let notice = Notice {
                topic: Topic::Rescued,
                first: shown.as_ref().into(),
                second: shown.as_ref().into(),
                ..Notice::default()
            };
            if !tab.notices.contains(&notice) {
                tab.notices.push(notice);
            }
        }
    }

    /// Shows a database that has just been unlocked or created.
    pub(super) fn unlocked(&mut self, id: TabId, unlocked: Unlocked, key_file: Option<PathBuf>) {
        let now = self.now();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if !tab.session.unlocked(unlocked) {
            return;
        }
        tab.unlock.start_afresh();
        tab.unlock.costs.clear();
        tab.unlock.rescued = None;
        self.auto_lock.restart(now);

        let path = tab.session.path().to_owned();
        let listed = self
            .config
            .databases
            .iter()
            .find(|listed| listed.path == path);
        // The name in the file wins over the one of the file, but not over
        // the one that tells two states of a database apart.
        let own_name = tab
            .session
            .database()
            .and_then(|database| database.meta.name.as_ref());
        let own_name = own_name
            .map(|name| name.expose().trim())
            .filter(|name| !name.is_empty());
        let name = match (listed, own_name) {
            (Some(listed), _) => listed.name.clone(),
            (None, Some(name)) => name.to_owned(),
            (None, None) => tab.name.clone(),
        };
        tab.name.clone_from(&name);
        tab.notices
            .retain(|notice| notice.topic != Topic::SimilarNames);
        let remarks = tab.session.remarks();
        if remarks.is_some_and(|remarks| remarks.document.similar_names > 0) {
            tab.notices.push(Notice {
                topic: Topic::SimilarNames,
                ..Notice::default()
            });
        }
        for leftover in tab.session.leftovers() {
            let notice = Notice {
                topic: Topic::Leftover,
                first: file_name(&leftover.path).into(),
                second: leftover.path.to_string_lossy().as_ref().into(),
                ..Notice::default()
            };
            if !tab.notices.contains(&notice) {
                tab.notices.push(notice);
            }
        }
        let registered = Registered {
            name,
            path,
            key_file,
        };
        if !self.config.databases.contains(&registered) {
            self.config.register(registered);
            self.save_config();
        }
        self.tell_of_rescued_copies(id);
        self.start_browsing(id);
    }

    pub(super) fn show_unlock(&self, window: &MainWindow) {
        let Some(tab) = self.current_tab().and_then(|id| self.tab(id)) else {
            return;
        };
        let page = window.global::<Unlock>();
        let form = &tab.unlock;
        page.set_name(tab.name.as_str().into());
        page.set_path(tab.session.path().to_string_lossy().as_ref().into());
        let key_file = form
            .key_file
            .as_deref()
            .map(Path::to_string_lossy)
            .unwrap_or_default();
        page.set_key_file(key_file.as_ref().into());
        page.set_busy(form.job.is_some());
        // As long as nothing has failed, there is no reason to worry anybody.
        let because = tab.saving.failure().filter(|_| tab.is_waiting());
        page.set_waiting(because.is_some());
        page.set_waiting_because(because.unwrap_or_default().into());
        page.set_saving(tab.is_waiting() && tab.saving.is_running());
        page.set_progress(
            match form.job.as_ref().and_then(|job| job.last_progress()) {
                Some(Progress::Rounds { done, total }) if total > 0 => done as f32 / total as f32,
                _ => -1.0,
            },
        );
        page.set_problem(form.problem.into());
        self.lists
            .costs
            .set(form.costs.iter().map(cost_row).collect());
        let (path, because) = form
            .rescued
            .as_ref()
            .map_or_else(Default::default, |rescued| {
                (rescued.0.to_string_lossy().into_owned(), rescued.1.clone())
            });
        page.set_rescued_path(path.into());
        page.set_rescued_because(because.into());
    }
}

fn cost_row(cost: &Cost) -> CostRow {
    let mebibytes = (cost.value >> 20).to_string();
    let (kind, value) = match cost.kind {
        Kind::Argon2Memory => (CostKind::Memory, mebibytes),
        Kind::Argon2Iterations => (CostKind::Iterations, cost.value.to_string()),
        Kind::Argon2Work => (CostKind::Work, mebibytes),
        Kind::Argon2Parallelism => (CostKind::Lanes, cost.value.to_string()),
        Kind::AesKdfRounds => (CostKind::Rounds, cost.value.to_string()),
        // `CostKind` can grow. The user sees at least that there is more.
        _ => (CostKind::Other, cost.value.to_string()),
    };
    CostRow {
        kind,
        value: value.into(),
    }
}
