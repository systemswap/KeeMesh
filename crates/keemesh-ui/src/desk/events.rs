//! What the system announces: somebody else can sit at the computer soon
//! (SEC-02).

use std::time::Duration;

use keemesh_platform::{Delay, SystemEvent, SystemEvents, SystemNews};
use keemesh_service::Occasion;

use super::Desk;

/// The time that the window has to show that the databases are locked. The
/// system goes on after it, and a picture of the screen can stay for long.
const LAST_PICTURE: Duration = Duration::from_millis(100);

/// What the system has announced.
#[derive(Default)]
pub(super) struct Announced {
    /// The system waits as long as these exist.
    delays: Vec<Delay>,
    /// What nobody tells on this system.
    pub(super) unwatched: Vec<SystemEvent>,
}

impl Desk {
    pub(super) fn listen_to_the_system(&mut self, events: SystemEvents) {
        if self.jobs.listen(events, Self::hear).is_err() {
            self.announced.unwatched = SystemEvent::ALL.to_vec();
        }
    }

    /// Locks everything if the user wants that. What cannot be saved goes the
    /// same way as after a while without activity.
    fn hear(&mut self, news: SystemNews) {
        match news {
            SystemNews::Event(event, delay) => {
                if let Some(occasion) = Occasion::of(event, &self.config.settings) {
                    self.announced.delays.push(delay);
                    self.lock_all(occasion);
                }
            }
            SystemNews::Unwatched(event) => {
                let unwatched = &mut self.announced.unwatched;
                if !unwatched.contains(&event) {
                    unwatched.push(event);
                }
            }
        }
    }

    /// Lets the system go on when every change is in a file, or when that is
    /// not possible: waiting would not help then.
    pub(super) fn let_the_system_go_on(&mut self) {
        if self.announced.delays.is_empty() || self.is_writing() {
            return;
        }
        let delays = std::mem::take(&mut self.announced.delays);
        slint::Timer::single_shot(LAST_PICTURE, move || drop(delays));
    }

    /// Whether something is still on its way to the disk.
    fn is_writing(&self) -> bool {
        let is_under_way = |tab: &super::Tab| tab.saving.is_under_way();
        self.config_jobs > 0
            || self.exports > 0
            || self.new_database.is_running()
            || self.tabs.iter().any(is_under_way)
    }
}
