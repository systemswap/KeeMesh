//! What the tests against a real server have in common, whatever its protocol is
//! (TEST-21).
//!
//! All files that a run creates have names that begin with `keemesh-test-` and a
//! random number. They are deleted at the end, also if something fails. Nothing
//! else is opened or changed; the names in the folder are read.

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

use keemesh_core::{crypto::Progress, model::Uuid};
use keemesh_sync::{
    status::Status,
    target::{
        Capabilities, Condition, Control, Existing, Folder, Listing, Look, Moment, Place, Result,
        Target, TargetError,
    },
};

use super::device::{Device, empty};

/// The largest file of the test.
const LIMIT: u64 = 16 << 20;

/// One run of the test.
pub(crate) struct Run {
    /// What the names of all files of this run begin with.
    prefix: String,
    /// Whether everything has to be as it should. If not, what is different is
    /// only told.
    is_strict: bool,
    start: Instant,
    /// The milliseconds that nobody has really waited. `None` with a real server.
    skipped: Option<AtomicU64>,
    /// Whether a login was refused. Nothing more is asked of the server then.
    is_refused: AtomicBool,
}

/// A user with a real clock.
pub(crate) struct Person<'a> {
    run: &'a Run,
    /// So often it can be asked whether the user has cancelled until this is so.
    patience: AtomicUsize,
}

/// A target for a run. After the first login that is refused, nobody signs in
/// again, whichever target it was.
pub(crate) struct Watched<'a, T> {
    run: &'a Run,
    pub(crate) target: T,
}

pub(crate) fn variable(name: &str) -> String {
    let Ok(value) = std::env::var(name) else {
        panic!("NOT RUN: the variable {name} is missing");
    };
    value
}

pub(crate) fn note(text: &str) {
    println!("real server: {text}");
}

/// The time from one moment to another one, with its sign.
pub(crate) fn difference(from: Moment, to: Moment) -> String {
    match (to.since(from), from.since(to)) {
        (Some(later), _) => format!("+{:.3} s", later.as_secs_f64()),
        (None, Some(earlier)) => format!("-{:.3} s", earlier.as_secs_f64()),
        (None, None) => "unknown".to_owned(),
    }
}

fn content(length: usize) -> Vec<u8> {
    let numbers = 0..u32::try_from(length.div_ceil(4)).unwrap();
    let mut content: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
    content.truncate(length);
    content
}

impl Run {
    pub(crate) fn new(is_strict: bool) -> Self {
        let number = Uuid::new_random().unwrap();
        let number = u128::from_le_bytes(*number.as_bytes());
        Self {
            prefix: format!("keemesh-test-{number:032x}"),
            is_strict,
            start: Instant::now(),
            skipped: None,
            is_refused: AtomicBool::new(false),
        }
    }

    /// With a server of the tests nobody has to wait.
    pub(crate) fn without_waiting(mut self) -> Self {
        self.skipped = Some(AtomicU64::new(0));
        self
    }

    /// The name of the database.
    pub(crate) fn database(&self) -> String {
        self.beside(" Übung & Co.kdbx")
    }

    /// The name of another file.
    pub(crate) fn beside(&self, end: &str) -> String {
        format!("{}{end}", self.prefix)
    }

    /// Whether this is one of the files of the run, also a temporary one.
    pub(crate) fn is_mine(&self, name: &str) -> bool {
        name.trim_start_matches('.').starts_with(&self.prefix)
    }

    pub(crate) fn person(&self) -> Person<'_> {
        self.person_who_cancels_after(usize::MAX)
    }

    pub(crate) fn person_who_cancels_after(&self, count: usize) -> Person<'_> {
        Person {
            run: self,
            patience: AtomicUsize::new(count),
        }
    }

    pub(crate) fn watch<T: Target>(&self, target: T) -> Watched<'_, T> {
        Watched { run: self, target }
    }

    /// Every server should do this, but not all do.
    fn expect(&self, is_right: bool, what: &str) {
        assert!(is_right || !self.is_strict, "not so: {what}");
        let result = if is_right { "yes" } else { "NO" };
        note(&format!("{what}: {result}"));
    }

    /// The first login. If it is refused, nothing more is tried.
    pub(crate) fn first_look(&self, target: &mut dyn Target) {
        match target.look(Place::Database, &self.person()) {
            Err(TargetError::SignInRefused) => {
                panic!("the login was refused, this was the only one")
            }
            first => assert!(first.unwrap().is_none(), "the file is there already"),
        }
    }

    /// Does the work, and deletes afterwards everything that this run has created,
    /// whatever has happened.
    pub(crate) fn finish<T: Target>(
        &self,
        target: &mut Watched<'_, T>,
        work: impl FnOnce(&mut Watched<'_, T>),
    ) {
        let result = catch_unwind(AssertUnwindSafe(|| work(target)));
        if self.is_refused.load(Ordering::SeqCst) {
            note("a login was refused, so what is left was NOT deleted");
        } else {
            let count = self.clean(target);
            note(&format!("{count} files were left and are deleted now"));
        }
        if let Err(error) = result {
            resume_unwind(error);
        }
        note("everything is right");
    }

    fn clean(&self, target: &mut dyn Target) -> usize {
        let person = &self.person();
        let mine = |target: &mut dyn Target| -> Vec<String> {
            // After a failure the session can be over. The next call begins a new
            // one.
            let list = |target: &mut dyn Target| target.list(Folder::OfDatabase, person);
            let list = match list(target) {
                Err(TargetError::NotReachable) => list(target),
                other => other,
            };
            let items = list
                .expect("the files cannot be listed and may still be there")
                .items;
            let names = items.into_iter().map(|item| item.name);
            names.filter(|name| self.is_mine(name)).collect()
        };
        let left = mine(target);
        for name in &left {
            let result = target.delete(Place::Beside(name), person);
            note(&format!("deleting: {result:?}"));
        }
        assert_eq!(mine(target), [""; 0], "these files are still there");
        left.len()
    }

    /// Everything that is done with files.
    pub(crate) fn files(&self, target: &mut dyn Target) {
        let person = &self.person();
        // All of these letters mean something in an address.
        let names = [" new.kdbx", " sécond ü #1 100%25 a+b & c;d=e.kdbx"];
        let [temporary, second] = names.map(|end| self.beside(end));
        let (temporary, second) = (Place::Beside(&temporary), Place::Beside(&second));
        let (old, new) = (content(300_001), content(70_000));
        let missing = Err(TargetError::Missing);
        let load = target.load(Place::Database, LIMIT, person);
        assert_eq!(load.map(drop), missing);
        assert_eq!(target.delete(temporary, person), missing);
        let rename = target.rename(temporary, second, Existing::Keep, person);
        assert_eq!(rename, missing);
        note("missing files are told as such");

        target
            .write(temporary, &old, Condition::IfMissing, person)
            .unwrap();
        self.clocks(target, temporary);
        let written = look(target, temporary, person);
        let again = target.write(temporary, &new, Condition::IfMissing, person);
        let is_old = target.load(temporary, LIMIT, person).unwrap() == old;
        let is_right = again == Err(TargetError::Changed) && is_old;
        self.expect(is_right, "a new file does not replace another one");
        if !is_old {
            overwrite(target, temporary, &old, person);
        }
        let after = look(target, temporary, person);
        assert_eq!(written.attributes.size, Some(300_001));
        if is_right {
            assert!(after.attributes.is_same(&written.attributes));
        }
        note(&format!("a file looks like this: {:?}", after.attributes));

        // There and back, so every letter is in both names once.
        for (from, to) in [(temporary, second), (second, temporary)] {
            target.rename(from, to, Existing::Keep, person).unwrap();
            assert!(target.look(from, person).unwrap().is_none());
            assert!(target.load(to, LIMIT, person).unwrap() == old);
        }
        note("names with special letters arrive as they are");

        target
            .rename(temporary, Place::Database, Existing::Keep, person)
            .unwrap();
        target
            .write(temporary, &new, Condition::IfMissing, person)
            .unwrap();
        let before = look(target, Place::Database, person);
        let rename = target.rename(temporary, Place::Database, Existing::Keep, person);
        let is_old = target.load(Place::Database, LIMIT, person).unwrap() == old;
        let is_right = rename == Err(TargetError::Changed) && is_old;
        self.expect(is_right, "a renamed file does not replace another one");
        if is_old {
            target
                .rename(temporary, Place::Database, Existing::Replace, person)
                .unwrap();
        }
        assert!(target.load(Place::Database, LIMIT, person).unwrap() == new);
        let after = look(target, Place::Database, person);
        assert!(!after.attributes.is_same(&before.attributes));
        assert!(target.look(temporary, person).unwrap().is_none());
        note("a file takes the place of another one in one step");

        let list = target.list(Folder::OfDatabase, person).unwrap();
        let mut mine = list.items.iter().filter(|item| self.is_mine(&item.name));
        let item = mine.next().unwrap();
        assert_eq!(
            (item.name.as_str(), item.size),
            (target.name(), Some(70_000))
        );
        assert!(mine.next().is_none());
        for content in [&old[..], &new, b"short"] {
            overwrite(target, Place::Database, content, person);
        }
        target.delete(Place::Database, person).unwrap();
        assert!(target.look(Place::Database, person).unwrap().is_none());
        note("list, writing in place and deletion work");
    }

    /// Shows how the clock of the server goes. What matters is that it is not
    /// ahead: a file must not look older than it is (SYNC-10).
    fn clocks(&self, target: &mut dyn Target, written: Place<'_>) {
        let person = self.person();
        let first = look(target, written, &person);
        let Some(clock) = first.clock else {
            note("the server does not tell its time");
            return;
        };
        note(&format!(
            "from the time of this device to the one of the server: {}",
            difference(person.now(), clock)
        ));
        if let Some(modified) = first.attributes.modified {
            note(&format!(
                "from the time of the write to the one of the server right after it: {}",
                difference(modified, clock)
            ));
        }
        // Whether the server says the time of now, or one that it has kept.
        person.pause(Duration::from_millis(2500));
        let again = look(target, written, &person).clock.unwrap();
        note(&format!(
            "after 2.5 s of this device the clock of the server has gone on by {}",
            difference(clock, again)
        ));
    }

    pub(crate) fn many_sizes(&self, target: &mut dyn Target) {
        let person = &self.person();
        let name = self.beside(" size.kdbx");
        let place = Place::Beside(&name);
        let piece = 256 * 1024;
        for length in [0, 1, 65_535, 65_536, 65_537, piece, piece + 1, 5_000_000] {
            let content = content(length);
            target
                .write(place, &content, Condition::IfMissing, person)
                .unwrap();
            assert!(
                target.load(place, LIMIT, person).unwrap() == content,
                "{length}"
            );
            target.delete(place, person).unwrap();
        }
        note("files from 0 to 5,000,000 bytes arrive as they are");
    }

    /// The user cancels while a large file is on its way. Whatever the server has of
    /// it can be deleted at once.
    pub(crate) fn a_cancelled_write(&self, target: &mut dyn Target, questions: usize) {
        let name = self.beside(" cancelled.kdbx");
        let place = Place::Beside(&name);
        let person = self.person_who_cancels_after(questions);
        let content = content(12_000_000);
        let write = target.write(place, &content, Condition::IfMissing, &person);
        match write {
            Err(TargetError::Unknown) => {}
            Ok(()) if !self.is_strict => note("the server was faster than the user"),
            Err(TargetError::Cancelled) if !self.is_strict => note("nothing was sent yet"),
            other => panic!("{other:?}"),
        }
        let person = self.person();
        for seconds in [0, 1, 4] {
            person.pause(Duration::from_secs(seconds));
            let look = target.look(place, &person).unwrap();
            let left = look.map(|look| look.attributes.size);
            note(&format!(
                "{seconds} s later a cancelled write has left this size: {left:?}"
            ));
            if left.is_some() {
                target.delete(place, &person).unwrap();
            }
        }
    }

    pub(crate) fn a_missing_folder(&self, target: &mut dyn Target) {
        let missing = target.look(Place::Database, &self.person());
        assert_eq!(missing.unwrap_err(), TargetError::NoFolder);
        note("a missing folder is told apart from a missing file");
    }

    pub(crate) fn two_devices(&self, to_one: &mut dyn Target, to_other: &mut dyn Target) {
        let person = &self.person();
        let mut one = Device::new(empty());
        let mut other = one.other();
        one.enter("from the first device");
        other.enter("from the second device");
        assert_eq!(one.sync(to_one, person), (Status::Synced, true));
        assert_eq!(other.sync(to_other, person), (Status::Synced, true));
        assert_eq!(one.sync(to_one, person), (Status::Synced, false));
        assert_eq!(
            one.titles(),
            ["from the first device", "from the second device"]
        );
        assert_eq!(one.titles(), other.titles());
        let list = to_one.list(Folder::OfDatabase, person).unwrap();
        let mine = list.items.iter().filter(|item| self.is_mine(&item.name));
        assert_eq!(mine.count(), 1);
        to_one.delete(Place::Database, person).unwrap();
        note("two devices have synced with each other");
    }
}

fn look(target: &mut dyn Target, place: Place<'_>, person: &Person<'_>) -> Look {
    let look = target.look(place, person).unwrap();
    look.expect("the file is there")
}

fn overwrite(target: &mut dyn Target, place: Place<'_>, content: &[u8], person: &Person<'_>) {
    target
        .write(place, content, Condition::OverwriteUnseen, person)
        .unwrap();
    assert!(target.load(place, LIMIT, person).unwrap() == content);
}

impl keemesh_core::crypto::Control for Person<'_> {
    fn is_cancelled(&self) -> bool {
        let take = |count: usize| match count {
            usize::MAX => Some(count),
            count => count.checked_sub(1),
        };
        let patience = &self.patience;
        let left = patience.try_update(Ordering::SeqCst, Ordering::SeqCst, take);
        left.is_err()
    }

    fn progress(&self, _: Progress) {}
}

impl Control for Person<'_> {
    fn now(&self) -> Moment {
        SystemTime::now().into()
    }

    fn uptime(&self) -> Duration {
        let skipped = self.run.skipped.as_ref();
        let skipped = skipped.map_or(0, |skipped| skipped.load(Ordering::SeqCst));
        self.run.start.elapsed() + Duration::from_millis(skipped)
    }

    fn pause(&self, duration: Duration) {
        match &self.run.skipped {
            Some(skipped) => {
                let time = u64::try_from(duration.as_millis()).unwrap();
                skipped.fetch_add(time, Ordering::SeqCst);
            }
            None => thread::sleep(duration),
        }
    }
}

impl<T: Target> Watched<'_, T> {
    fn ask<R>(&mut self, call: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        if self.run.is_refused.load(Ordering::SeqCst) {
            return Err(TargetError::SignInRefused);
        }
        let result = call(&mut self.target);
        if matches!(result, Err(TargetError::SignInRefused)) {
            self.run.is_refused.store(true, Ordering::SeqCst);
        }
        result
    }
}

impl<T: Target> Target for Watched<'_, T> {
    fn name(&self) -> &str {
        self.target.name()
    }

    fn capabilities(&self) -> Capabilities {
        self.target.capabilities()
    }

    fn look(&mut self, place: Place<'_>, control: &dyn Control) -> Result<Option<Look>> {
        self.ask(|target| target.look(place, control))
    }

    fn load(&mut self, place: Place<'_>, limit: u64, control: &dyn Control) -> Result<Vec<u8>> {
        self.ask(|target| target.load(place, limit, control))
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        self.ask(|target| target.write(place, content, condition, control))
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        self.ask(|target| target.rename(from, to, existing, control))
    }

    fn delete(&mut self, place: Place<'_>, control: &dyn Control) -> Result<()> {
        self.ask(|target| target.delete(place, control))
    }

    fn list(&mut self, folder: Folder, control: &dyn Control) -> Result<Listing> {
        self.ask(|target| target.list(folder, control))
    }
}
