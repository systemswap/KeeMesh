//! Watches over a test with very many steps.
//!
//! A test that waits for ever says nothing, and where the tests run without anybody, the
//! whole run is ended from outside some time later. So a test ends itself before that, and
//! says which step it was and where the time has gone.

use std::{
    collections::BTreeMap,
    io::{Write, stderr},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// A step takes a few milliseconds, all of them together some seconds.
const ONE: Duration = Duration::from_secs(30);
const ALL: Duration = Duration::from_secs(6 * 60);

/// Whoever sets one of these wants many more steps, and waits for them.
const MORE: [&str; 2] = ["KEEMESH_ANSWERS", "KEEMESH_EVERY_BYTE"];

struct State {
    is_over: bool,
    count: usize,
    about: String,
    part: &'static str,
    /// When this step and this part of it have begun.
    step: Instant,
    since: Instant,
    /// How long every part has taken in all steps.
    parts: BTreeMap<&'static str, Duration>,
    slowest: (Duration, String),
}

impl State {
    fn end_part(&mut self) {
        let took = self.since.elapsed();
        *self.parts.entry(self.part).or_default() += took;
        self.since = Instant::now();
    }

    fn end_step(&mut self) {
        self.end_part();
        let took = self.step.elapsed();
        if took > self.slowest.0 {
            self.slowest = (took, self.about.clone());
        }
        self.step = Instant::now();
    }
}

pub(crate) struct Steps {
    shared: Arc<(Mutex<State>, Condvar)>,
    guard: Option<JoinHandle<()>>,
}

impl Steps {
    pub(crate) fn new(test: &'static str) -> Self {
        let now = Instant::now();
        let shared = Arc::new((
            Mutex::new(State {
                is_over: false,
                count: 0,
                about: "the preparation".to_owned(),
                part: "preparation",
                step: now,
                since: now,
                parts: BTreeMap::new(),
                slowest: (Duration::ZERO, String::new()),
            }),
            Condvar::new(),
        ));
        let guard = {
            let shared = Arc::clone(&shared);
            thread::spawn(move || watch(test, now, &shared))
        };
        Self {
            shared,
            guard: Some(guard),
        }
    }

    /// The next step begins, with this part of it.
    pub(crate) fn next(&self, about: String, part: &'static str) {
        let mut state = self.shared.0.lock().unwrap();
        state.end_step();
        state.count += 1;
        state.about = about;
        state.part = part;
    }

    /// The next part of the same step begins.
    pub(crate) fn part(&self, part: &'static str) {
        let mut state = self.shared.0.lock().unwrap();
        state.end_part();
        state.part = part;
    }
}

impl Drop for Steps {
    fn drop(&mut self) {
        // A test that has failed says why by itself.
        if let Ok(mut state) = self.shared.0.lock() {
            state.is_over = true;
        }
        self.shared.1.notify_all();
        let _ = self.guard.take().unwrap().join();
    }
}

fn watch(test: &str, begin: Instant, (state, changed): &(Mutex<State>, Condvar)) {
    let has_more = MORE.iter().any(|name| std::env::var_os(name).is_some());
    let all = if has_more { Duration::MAX } else { ALL };
    let mut state = state.lock().unwrap();
    while !state.is_over {
        if state.step.elapsed() > ONE || begin.elapsed() > all {
            state.end_part();
            // `eprintln` would be kept until the end of the test, which never comes.
            let _ = writeln!(
                stderr(),
                "\n{test} takes too long: step {} since {:?}, all since {:?}\n\
                 now: {}, {}\nslowest: {:?}, {}\nparts: {:?}",
                state.count,
                state.step.elapsed(),
                begin.elapsed(),
                state.about,
                state.part,
                state.slowest.0,
                state.slowest.1,
                state.parts,
            );
            std::process::exit(101);
        }
        let second = Duration::from_secs(1);
        state = changed.wait_timeout(state, second).unwrap().0;
    }
}
