//! The program ends at every step of a sync (TEST-23, DB-07). It really ends, in
//! a process of its own: nothing is released, and nobody tidies up.
//!
//! Whatever was saved or was at a target is still there, and the next sync comes
//! to its goal.

use std::{
    env,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use keemesh_platform::AppPaths;

use super::*;
use crate::config::{ConfigStore, Registered};

const TASK: &str = "KEEMESH_TEST_SYNC_CRASH";
const CRASHED: i32 = 77;

/// What the device finds and does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scene {
    /// There is something new at the target, and here.
    BothChanged,
    /// The same with two targets, and another program has been at the working
    /// copy.
    EverybodyChanged,
    /// The target has no file yet.
    NewTarget,
    /// The target overwrites its file directly.
    Overwriting,
    /// The file at the target is damaged, and the user has agreed to replace it.
    Damaged,
    /// The user saves and locks the database, and it is sent without the key.
    Locked,
}

const SCENES: [Scene; 6] = [
    Scene::BothChanged,
    Scene::EverybodyChanged,
    Scene::NewTarget,
    Scene::Overwriting,
    Scene::Damaged,
    Scene::Locked,
];

fn store(folder: &Path) -> (ConfigStore, Config) {
    let paths = AppPaths {
        config: folder.join("config"),
        data: folder.join("data"),
        documents: None,
    };
    let (store, config, _) = ConfigStore::open(&paths);
    (store, config)
}

/// The start of the program on the first computer.
fn start(folder: &Path, clock: &breaks::Skipped) -> (Device, ConfigStore) {
    let (store, config) = store(folder);
    let path = folder.join("first.kdbx");
    (Device::new(path, config, Some(Arc::clone(clock))), store)
}

/// The part of the next tests that runs in another process and ends there.
#[test]
fn crash() {
    let Ok(task) = env::var(TASK) else {
        return;
    };
    let mut parts = task.splitn(3, ':');
    let mut part = || parts.next().unwrap();
    let scene = SCENES[part().parse::<usize>().unwrap()];
    let end_at: usize = part().parse().unwrap();
    let count = AtomicUsize::new(0);
    let watch: Arc<StepWatch> = Arc::new(move |_| {
        if count.fetch_add(1, Ordering::SeqCst) == end_at {
            std::process::exit(CRASHED);
        }
        Ok(())
    });
    let (mut device, mut store) = start(Path::new(part()), &breaks::Skipped::default());
    device.watch = Some(Arc::clone(&watch));
    device.agreed.replace_unreadable = scene == Scene::Damaged;
    device.unlock();
    add(&mut device.session, "here");
    if scene == Scene::Locked {
        let job = device.session.save_job().unwrap().unwrap();
        device.session.saved(job.run_with(&*watch).unwrap());
        device.config.note_saves(&device.session, SystemTime::now());
        store.save_job(&device.config).run_with(&*watch).unwrap();
        device.session.lock().unwrap();
        assert_eq!(codes(&device.catch_up()), ["synced"]);
    } else {
        device.sync_well();
    }
    store.save_job(&device.config).run_with(&*watch).unwrap();
}

impl Scene {
    fn targets(self) -> &'static [&'static str] {
        match self {
            Self::EverybodyChanged => &["one", "two"],
            _ => &["one"],
        }
    }
}

/// Everything before the start of that process. Returns what is at each of the
/// targets.
fn prepare(scene: Scene, family: &Family) -> Vec<Vec<String>> {
    let targets = scene.targets();
    let mut first = family.device("first", targets);
    if scene == Scene::Overwriting {
        let id = first.config.targets(&first.path)[0].id();
        let set = |target: &mut crate::config::Target| target.overwrites_directly = true;
        first.config.change_target(&first.path, id, set);
    }
    first.enter("before");
    let mut there = vec![Vec::new(); targets.len()];
    if scene != Scene::NewTarget {
        first.sync_well();
        there.fill(vec!["before".to_owned()]);
    }
    match scene {
        Scene::BothChanged | Scene::EverybodyChanged | Scene::Overwriting => {
            for (name, there) in targets.iter().zip(&mut there) {
                let mut other = family.device(&format!("other {name}"), &[name]);
                let title = format!("from {name}");
                other.enter(&title);
                other.sync_well();
                there.push(title);
            }
        }
        Scene::Damaged => fs::write(family.target("one"), "damaged").unwrap(),
        Scene::NewTarget | Scene::Locked => {}
    }
    if scene == Scene::EverybodyChanged {
        save_with_other_program(&first.path, PASSWORD, adding("other program"));
    }
    first.config.register(Registered {
        name: "First".into(),
        path: first.path.clone(),
        key_file: None,
    });
    let (mut store, _) = store(family.folder.path());
    store.save_job(&first.config).run().unwrap();
    there
}

/// What has become of one run.
struct End {
    /// Whether it came to its end before that step.
    is_over: bool,
    /// Whether the change of the user was saved.
    is_saved: bool,
}

/// Lets the program end at this step.
fn end_at(scene: Scene, step: usize, is_locked: bool) -> End {
    let number = SCENES.iter().position(|it| *it == scene).unwrap();
    let family = Family::new();
    let there = prepare(scene, &family);
    let folder = family.folder.path().to_str().unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "sync::tests::crash::crash"])
        .env(TASK, format!("{number}:{step}:{folder}"))
        .output()
        .unwrap();
    let what = format!("{scene:?}, step {step}, locked: {is_locked}");
    let is_over = match output.status.code() {
        Some(CRASHED) => false,
        Some(0) => true,
        _ => panic!("{what}: {}", String::from_utf8_lossy(&output.stdout)),
    };
    let is_saved = check(scene, &family, &there, is_locked, &what);
    End { is_over, is_saved }
}

/// Lets the program end at one step after the other, until it has seen a whole
/// sync. Every step comes twice: with a sync as the first thing after the start,
/// and with one without the key. Most of the time goes into waiting for the
/// disk, so several run at once.
fn end_at_every_step(scene: Scene) {
    const AT_ONCE: usize = 6;
    let mut was_saved = false;
    for start in (0..).step_by(AT_ONCE) {
        let ends: Vec<[End; 2]> = thread::scope(|scope| {
            let steps = start..start + AT_ONCE;
            let run = |step| move || [false, true].map(|it| end_at(scene, step, it));
            let running: Vec<_> = steps.map(|step| scope.spawn(run(step))).collect();
            let ends = running.into_iter().map(|it| it.join().unwrap());
            ends.collect()
        });
        for (step, ends) in (start..).zip(ends) {
            for end in &ends {
                // What was saved at an earlier step is saved at every later one.
                assert!(end.is_saved || !was_saved, "{scene:?}, step {step}");
                was_saved = end.is_saved;
            }
            if ends.iter().all(|end| end.is_over) {
                assert!(was_saved && step >= 15, "{scene:?}: {step} steps");
                return;
            }
        }
    }
}

/// Looks at everything that the end of the program has left behind, and starts
/// it again. Returns whether the change of the user was saved.
fn check(
    scene: Scene,
    family: &Family,
    there: &[Vec<String>],
    is_locked: bool,
    what: &str,
) -> bool {
    let has = |titles: &[String], title: &str| titles.iter().any(|it| it == title);
    let first = family.working_copy("first");
    let titles = titles_in(&first);
    assert!(has(&titles, "before"), "{what}");
    let is_saved = has(&titles, "here");
    let targets = scene.targets().iter().map(|name| family.target(name));
    let targets: Vec<PathBuf> = targets.collect();
    let check_targets = || {
        for (target, there) in targets.iter().zip(there) {
            // Half of a file is possible only where the file is written directly,
            // and what was in it is in the working copy then.
            let is_whole = match scene {
                Scene::NewTarget => target.exists(),
                Scene::Overwriting => {
                    let file = fs::read(target).unwrap();
                    side::is_old_format(&file).is_ok() && opens(&file)
                }
                Scene::Damaged => target.exists() && fs::read(target).unwrap() != b"damaged",
                _ => true,
            };
            let titles = titles_in(if is_whole { target } else { &first });
            if is_whole || scene == Scene::Overwriting {
                assert!(there.iter().all(|it| has(&titles, it)), "{what}");
            }
        }
    };
    check_targets();

    let (mut device, mut store) = start(family.folder.path(), &family.clock);
    device.agreed = Agreed {
        // The answers that the user gives again if asked.
        create_again: scene == Scene::Damaged,
        replace_unreadable: matches!(scene, Scene::Damaged | Scene::Overwriting),
        ..Agreed::default()
    };
    if is_locked {
        let result = device.catch_up();
        assert_eq!(result.problem, None, "{what}");
        for code in codes(&result) {
            assert!(["synced", "locked"].contains(&code), "{what}: {code}");
        }
        check_targets();
    }
    device.unlock();
    device.sync_well();
    store.save_job(&device.config).run().unwrap();
    let mut expected = vec!["before"];
    expected.extend(there.iter().flatten().map(String::as_str));
    expected.extend(is_saved.then_some("here"));
    if scene == Scene::EverybodyChanged {
        expected.push("other program");
    }
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(device.titles(), expected, "{what}");
    for target in &targets {
        assert_eq!(sorted_titles_in(target), expected, "{what}");
    }
    let result = device.sync_well();
    assert!(!result.targets.iter().any(|target| target.has_written));

    // What was left behind at the targets goes away with time (SYNC-28).
    *family.clock.lock().unwrap() += Duration::from_secs(25 * 60 * 60);
    device.enter("a day later");
    device.agreed.other_clock = true;
    device.sync_well();
    let files = fs::read_dir(family.target("one").parent().unwrap()).unwrap();
    let is_temporary = |name: &str| name.contains(".keemesh-tmp-");
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let left: Vec<String> = names.filter(|name| is_temporary(name)).collect();
    assert!(left.is_empty(), "{what}: {left:?}");
    is_saved
}

/// Whether a file is a whole database.
fn opens(file: &[u8]) -> bool {
    let locked = LockedFile::read(file, &Limits::DESKTOP).unwrap();
    let key = credentials(PASSWORD).into_key(false).unwrap();
    let key = locked.derive_key(&key, &Confirmed::nothing(), &NoControl);
    file::open(&locked, &key.unwrap(), &Limits::DESKTOP).is_ok()
}

#[test]
fn an_end_while_both_sides_have_changed() {
    end_at_every_step(Scene::BothChanged);
}

#[test]
fn an_end_while_everybody_has_changed_something() {
    end_at_every_step(Scene::EverybodyChanged);
}

#[test]
fn an_end_with_a_new_target() {
    end_at_every_step(Scene::NewTarget);
}

#[test]
fn an_end_while_a_file_is_overwritten_directly() {
    end_at_every_step(Scene::Overwriting);
}

#[test]
fn an_end_while_a_damaged_file_is_replaced() {
    end_at_every_step(Scene::Damaged);
}

#[test]
fn an_end_while_a_locked_database_is_sent() {
    end_at_every_step(Scene::Locked);
}
