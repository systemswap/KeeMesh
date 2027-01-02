//! Lets devices that sync at the same time make their calls in a certain order.

use std::sync::{Arc, Condvar, Mutex};

/// Where a device is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum At {
    Works,
    Waits(String),
    Done,
}

struct Turns {
    at: Vec<At>,
    /// Who may make its next call.
    next: Option<usize>,
}

/// Lets one device after the other make a call.
pub(crate) struct Conductor {
    turns: Mutex<Turns>,
    changed: Condvar,
}

impl Conductor {
    pub(crate) fn new(devices: usize) -> Arc<Self> {
        Arc::new(Self {
            turns: Mutex::new(Turns {
                at: vec![At::Works; devices],
                next: None,
            }),
            changed: Condvar::new(),
        })
    }

    /// The device comes to a call and waits for its turn.
    pub(crate) fn wait(&self, device: usize, what: &str) {
        let mut turns = self.turns.lock().unwrap();
        turns.at[device] = At::Waits(what.to_owned());
        self.changed.notify_all();
        while turns.next != Some(device) {
            turns = self.changed.wait(turns).unwrap();
        }
        turns.next = None;
        turns.at[device] = At::Works;
    }

    /// The device makes no call any more.
    pub(crate) fn end(&self, device: usize) {
        self.turns.lock().unwrap().at[device] = At::Done;
        self.changed.notify_all();
    }

    /// Gives the turns until all are done. `choose` gets who can be next, and what.
    pub(crate) fn conduct(&self, mut choose: impl FnMut(&[(usize, String)]) -> usize) {
        loop {
            let mut turns = self.turns.lock().unwrap();
            while turns.next.is_some() || turns.at.contains(&At::Works) {
                turns = self.changed.wait(turns).unwrap();
            }
            let waiting = turns.at.iter().enumerate();
            let waiting: Vec<_> = waiting
                .filter_map(|(device, at)| match at {
                    At::Waits(what) => Some((device, what.clone())),
                    _ => None,
                })
                .collect();
            if waiting.is_empty() {
                return;
            }
            turns.next = Some(choose(&waiting));
            self.changed.notify_all();
        }
    }
}

/// Whether two calls of different devices give the same in both orders.
pub(crate) fn is_independent(one: &str, other: &str) -> bool {
    let reads = |what: &str| {
        what.starts_with("look") || what.starts_with("load") || what.starts_with("list")
    };
    let is_own = |what: &str| {
        // A file of its own, which only a list shows to others.
        what == "look beside" || what.starts_with("write beside") || what == "delete beside"
    };
    reads(one) && reads(other)
        || is_own(one) && !other.starts_with("list")
        || is_own(other) && !one.starts_with("list")
}
