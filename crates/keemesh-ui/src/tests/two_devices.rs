//! Two programs at the same time, each with a working copy of its own, and one
//! central file between them (SYNC-01 to SYNC-08).

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
};

use keemesh_platform::testing::TestFolder;

use super::{
    bench::{Bench, Setup, TREE},
    central::{AFTER_A_SAVE, choose_central, create_central, state},
    sample,
};
use crate::generated::{Command, Page};

type Order = Box<dyn FnOnce(&Bench) + Send>;

/// Another device. Slint knows one platform for each thread, so it has a thread
/// of its own.
struct Device {
    orders: Option<Sender<Order>>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Device {
    /// Starts it with an open database.
    fn with(folder: &Arc<TestFolder>, working_copy: PathBuf) -> Self {
        let folder = Arc::clone(folder);
        let (orders, wanted) = channel::<Order>();
        let (tell, done) = channel();
        let thread = std::thread::spawn(move || {
            let bench = Bench::with(folder, Setup::default());
            bench.desk.borrow_mut().open_at_start(working_copy);
            bench.settle();
            bench.unlock();
            for order in wanted {
                order(&bench);
                tell.send(()).unwrap();
            }
        });
        Self {
            orders: Some(orders),
            done,
            thread: Some(thread),
        }
    }

    /// Lets the other device do something, and waits for its end.
    fn act(&mut self, act: impl FnOnce(&Bench) + Send + 'static) {
        let orders = self.orders.as_ref().unwrap();
        let is_there = orders.send(Box::new(act)).is_ok() && self.done.recv().is_ok();
        if !is_there {
            self.end();
        }
    }

    fn end(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take()
            && let Err(panic) = thread.join()
            && !std::thread::panicking()
        {
            std::panic::resume_unwind(panic);
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.end();
    }
}

/// Two programs with a database and its central file: the first one has created
/// it, and the second one has begun with a copy.
struct Pair {
    first: Bench,
    second: Device,
    files: [PathBuf; 2],
    central: PathBuf,
    /// The folder of the second one.
    _folder: Arc<TestFolder>,
}

fn pair() -> Pair {
    let (first, local) = super::bench::open_on_shelf(Vec::new());
    first.add_entry("Mail");
    let shared = first.folder.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    create_central(&first, &central);

    let folder = Arc::new(TestFolder::new());
    let copy = folder.path().join("Copy.kdbx");
    std::fs::copy(&central, &copy).unwrap();
    let mut second = Device::with(&folder, copy.clone());
    let chosen = central.clone();
    second.act(move |bench| {
        choose_central(bench, &chosen);
        assert_eq!(state(bench), "synced");
        bench.press("Done");
        assert_eq!(bench.page(), Page::Main);
    });
    first.press("Done");
    Pair {
        first,
        second,
        files: [local, copy],
        central,
        _folder: folder,
    }
}

fn all_titles(path: &Path) -> Vec<String> {
    let mut titles = sample::titles_in(path);
    titles.sort();
    titles
}

#[test]
fn changes_on_both_sides_come_together_by_themselves() {
    let mut pair = pair();
    // Both change something before one of them has synced.
    pair.first.add_entry("From the first");
    pair.second.act(|bench| bench.add_entry("From the second"));
    pair.first.wait(AFTER_A_SAVE);
    pair.second.act(|bench| {
        bench.wait(AFTER_A_SAVE);
        assert_eq!(state(bench), "synced");
    });
    let everything = ["From the first", "From the second", "Mail"];
    assert_eq!(all_titles(&pair.central), everything);
    assert_eq!(all_titles(&pair.files[1]), everything);
    // The first one learns of it at its next occasion.
    pair.first.add_entry("Once more");
    pair.first.wait(AFTER_A_SAVE);
    assert_eq!(state(&pair.first), "synced");
    pair.first.redraw();
    let everything = ["From the first", "From the second", "Mail", "Once more"];
    assert_eq!(all_titles(&pair.files[0]), everything);
    assert_eq!(all_titles(&pair.central), everything);
    // Also on the screen.
    let mut rows = pair.first.rows(TREE);
    rows.retain(|row| row != "Example");
    rows.sort();
    assert_eq!(rows, everything);
}

#[test]
fn unlocking_brings_what_others_have_changed() {
    let mut pair = pair();
    pair.first.run(Command::Lock);
    pair.second.act(|bench| {
        bench.add_entry("From the second");
        // The lock does not wait, and the changes follow it.
        bench.run(Command::Lock);
        assert_eq!(bench.page(), Page::Unlock);
    });
    assert_eq!(all_titles(&pair.central), ["From the second", "Mail"]);
    assert_eq!(all_titles(&pair.files[0]), ["Mail"]);
    pair.first.unlock();
    assert_eq!(state(&pair.first), "synced");
    assert_eq!(all_titles(&pair.files[0]), ["From the second", "Mail"]);
    assert!(pair.first.rows(TREE).contains(&"From the second".into()));
}

/// The editor covers the entry that comes from the other side.
#[test]
fn what_is_being_entered_survives_a_sync() {
    let mut pair = pair();
    let first = &pair.first;
    first.select("Mail");
    first.press("Edit");
    first.enter("Username", "half a na");
    pair.second.act(|bench| {
        bench.select("Mail");
        bench.press("Edit");
        bench.enter("Address", "https://mail.example");
        bench.press("Save");
        bench.add_entry("From the second");
        bench.wait(AFTER_A_SAVE);
    });
    first.run(Command::DatabaseSettings);
    first.press("Sync now");
    assert_eq!(state(first), "synced");
    first.press("Done");
    assert_eq!(first.page(), Page::EntryEditor);
    assert_eq!(first.text_in("Username"), "half a na");
    first.press("Save");
    first.wait(AFTER_A_SAVE);
    assert_eq!(all_titles(&pair.central), ["From the second", "Mail"]);
    let has_both = sample::read(&pair.central, |database| {
        let mut entries = database.root.entries.iter();
        let mail = entries.find(|entry| entry.current.title() == "Mail");
        let mail = mail.unwrap();
        let mut all = vec![&mail.current];
        all.extend(mail.history.iter().flat_map(|history| &history.versions));
        let has = |name: &str, value: &str| {
            let mut versions = all.iter();
            versions.any(|version| {
                let field = version.field(name);
                field.is_some_and(|field| field.value.expose() == value)
            })
        };
        has("UserName", "half a na") && has("URL", "https://mail.example")
    });
    assert!(has_both);
}

/// The other side has deleted what is open in the editor.
#[test]
fn what_is_being_entered_survives_that_its_entry_is_deleted() {
    let mut pair = pair();
    let first = &pair.first;
    first.select("Mail");
    first.press("Edit");
    first.enter("Username", "still wanted");
    pair.second.act(|bench| {
        bench.select("Mail");
        bench.run(Command::DeleteEntry);
        bench.run(Command::EmptyRecycleBin);
        bench.press("Empty recycle bin");
        bench.wait(AFTER_A_SAVE);
    });
    assert_eq!(all_titles(&pair.central), Vec::<String>::new());
    first.run(Command::DatabaseSettings);
    first.press("Sync now");
    first.press("Done");
    first.press("Save");
    assert_eq!(first.page(), Page::Main);
    first.wait(AFTER_A_SAVE);
    assert_eq!(state(first), "synced");
    let users = sample::read(&pair.central, |database| {
        let entries = database.root.entries.iter();
        let users = entries.map(|entry| {
            let user = entry.current.field("UserName");
            user.map(|user| user.value.expose().to_owned())
        });
        users.collect::<Vec<_>>()
    });
    assert_eq!(users, [Some("still wanted".to_owned())]);
}
