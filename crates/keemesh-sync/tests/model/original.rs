//! A member of the family uses the original, which reads and writes the file at the place
//! itself (TEST-03).
//!
//! The variable `KEEMESH_KPSCRIPT` names a program that takes the arguments of its
//! scripting tool, see the tests `original` of the core.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use keemesh_core::{
    edit,
    model::{Database, Group, Time, Uuid},
};
use keemesh_sync::status::Status;

use crate::{
    acts::{Dice, QUIET, act},
    book::{Content, PASSWORD, settings},
    device::Device,
    findings::{Findings, changes, put, seeds, share_out},
    place::{KINDS, Place, World},
    truth::{State, Truth},
};

const NUMBER: usize = 2;

/// The folder of the original on the disk, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new(seed: u64) -> Self {
        let name = format!("keemesh-original-{}-{seed}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Original {
    program: PathBuf,
    folder: Folder,
}

impl Original {
    fn file(&self) -> PathBuf {
        self.folder.path().join("own.kdbx")
    }

    fn call(&self, command: &str, arguments: &[String]) {
        let mut call = Command::new(&self.program);
        call.arg(format!("-c:{command}")).arg(self.file());
        call.arg(format!("-pw:{PASSWORD}")).args(arguments);
        let output = call.stdin(Stdio::null()).output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        let is_good = said.contains("OK: Operation completed successfully.");
        assert!(
            output.status.success() && is_good,
            "{command} {arguments:?}: {said}"
        );
    }

    fn content(&self) -> Content {
        Content::from_file(&fs::read(self.file()).unwrap()).unwrap()
    }
}

fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(time.as_millis()).unwrap()
}

fn at(seconds: i64) -> Time {
    Time::from_unix(seconds).unwrap()
}

/// The world has the real time, because the original has it.
fn catch_up(world: &Mutex<World>) -> i64 {
    loop {
        let missing = world.lock().unwrap().now - now();
        if missing < 0 {
            thread::sleep(Duration::from_millis(1_100));
            let now = now();
            world.lock().unwrap().now = now;
            return now;
        }
        thread::sleep(Duration::from_millis(u64::try_from(missing).unwrap() + 1));
    }
}

/// Something that the user of the original does.
fn act_there(
    dice: &mut Dice,
    original: &Original,
    number: usize,
) -> Option<(&'static str, Option<Uuid>)> {
    let database = original.content().database;
    let entries: Vec<(Uuid, String)> = database
        .entries()
        .map(|entry| (entry.uuid(), entry.current.title().to_owned()))
        .collect();
    let text = format!("text {number}");
    let hex = |uuid: Uuid| {
        uuid.as_bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    };
    let by_uuid = |uuid: Uuid| format!("-refx-UUID:{}", hex(uuid));
    Some(match dice.below(8) {
        0 | 1 => {
            original.call(
                "AddEntry",
                &[format!("-Title:{text}"), "-Password:there".to_owned()],
            );
            ("adds", None)
        }
        2..6 => {
            let (uuid, _) = dice.one_of(&entries)?;
            let field = dice.one_of(&["Title", "Password", "Notes", "Own"])?;
            original.call(
                "EditEntry",
                &[
                    by_uuid(uuid),
                    format!("-set-{field}:{text}"),
                    "-CreateBackup".to_owned(),
                ],
            );
            ("changes", Some(uuid))
        }
        6 => {
            let (uuid, _) = dice.one_of(&entries)?;
            original.call("DeleteEntry", &[by_uuid(uuid)]);
            ("deletes", None)
        }
        _ => {
            let (uuid, _) = dice.one_of(&entries)?;
            let group = dice.one_of(&["moved here", "moved there"])?;
            original.call("MoveEntry", &[by_uuid(uuid), format!("-GroupName:{group}")]);
            ("moves", None)
        }
    })
}

/// The original brings its file and the one at the place together, both on its disk.
fn sync_there(original: &Original, world: &Mutex<World>) {
    catch_up(world);
    let known = original.content().database;
    let place = original.folder.path().join("place.kdbx");
    let before = {
        let world = world.lock().unwrap();
        world.places[0].database().unwrap().content.to_vec()
    };
    fs::write(&place, &before).unwrap();
    original.call("Sync", &[format!("-File:{}", place.display())]);
    let after = fs::read(&place).unwrap();
    world.lock().unwrap().now = now();
    if after != before {
        put(world, 0, after);
    }
    note(
        world,
        "original syncs",
        &known,
        &original.content().database,
    );
}

/// A device with this program syncs. Nobody has to be asked.
fn sync_here(device: &mut Device, is_locked: bool, world: &Mutex<World>, found: &mut Vec<String>) {
    catch_up(world);
    let before = device.memory.database.clone();
    let end = if is_locked {
        device.sync_locked()
    } else {
        device.sync()
    };
    let what = format!("device {} has now", device.number);
    note(world, &what, &before, &device.memory.database);
    let status = end.status.unwrap();
    if !matches!(status[..], [Status::Synced | Status::Locked]) {
        found.push(format!("ends with {status:?}"));
    }
}

fn play(seed: u64, program: &Path, findings: &mut Findings) {
    let mut dice = Dice::new(seed);
    let kind = dice.one_of(&KINDS).unwrap();
    let world: Arc<Mutex<World>> = World::new(vec![Place::new(kind)]);
    world.lock().unwrap().now = now();
    let original = Original {
        program: program.to_owned(),
        folder: Folder::new(seed),
    };
    let database = edit::new_database("Family", "Everything", at(now() / 1000 - 7_200)).unwrap();
    let mut content = Content {
        database,
        settings: settings(),
    };
    edit::set_history_limits(&mut content.database, None, None, at(now() / 1000 - 7_200));
    // Long ago, because every change takes at least the next second.
    let start = now() / 1000 - 3_600;
    for number in 0..3 {
        let time = at(start + 60 * i64::try_from(number).unwrap());
        act(&mut dice, &mut content, time, 900 + number, QUIET);
    }
    let file = content.to_file();
    put(&world, 0, file.clone());
    fs::write(original.file(), &file).unwrap();
    let mut truth = Truth::default();
    let nothing = Database::new(Group::with_uuid(content.database.root.uuid));
    truth.note(&nothing, &content.database, None, 0);
    let mut devices = [0, 1].map(|number| Device::new(number, &world, vec![0], &file));
    let mut found = Vec::new();
    for number in 0..14 {
        let who = dice.below(3);
        if who == NUMBER {
            let time = catch_up(&world);
            let before = original.content().database;
            if let Some((what, entry)) = act_there(&mut dice, &original, number) {
                findings.count("steps with the original", 1);
                let after = original.content().database;
                truth.note(&before, &after, entry, time);
                note(&world, &format!("original {what}"), &before, &after);
            }
            if dice.once_in(2) {
                sync_there(&original, &world);
            }
            continue;
        }
        let device = &mut devices[who];
        let time = catch_up(&world);
        let before = device.memory.database.clone();
        let mut done = None;
        device.edit_if(|content, now| {
            done = act(&mut dice, content, now, number, QUIET);
            done.is_some()
        });
        if let Some((what, entry)) = done {
            findings.count("steps with this program", 1);
            truth.note(&before, &device.memory.database, entry, time);
            note(
                &world,
                &format!("device {who} {what}"),
                &before,
                &device.memory.database,
            );
        }
        if dice.once_in(2) {
            sync_here(device, dice.once_in(4), &world, &mut found);
        }
    }
    // Everybody once more, until all have everything.
    for _ in 0..2 {
        for device in &mut devices {
            sync_here(device, false, &world, &mut found);
        }
        sync_there(&original, &world);
    }
    let before = changes(&world);
    for device in &mut devices {
        sync_here(device, false, &world, &mut found);
    }
    if changes(&world) != before {
        found.push("the file is written although there is nothing new".to_owned());
    }
    let own = State::of(&devices[0].memory.database);
    for what in own.differences(&State::of(&devices[1].memory.database)) {
        found.push(format!("the devices are not the same: {what}"));
    }
    for what in own.differences(&State::of(&original.content().database)) {
        found.push(format!("the original has something else: {what}"));
    }
    // If somebody switches the recycle bin on or off who knows of no group for it yet, the
    // original keeps its own group.
    let is_known = |what: &String| what.starts_with("the setting bin") && what.ends_with(" None\"");
    found.extend(
        truth
            .check(&own, true)
            .into_iter()
            .filter(|what| !is_known(what)),
    );
    findings.runs += 1;
    let world = world.lock().unwrap();
    for what in found {
        let trace = world.trace.join("\n    ");
        findings.add(what, &format!("seed {seed}, {kind:?}\n    {trace}"));
    }
}

fn note(world: &Mutex<World>, what: &str, before: &Database, after: &Database) {
    let mut world = world.lock().unwrap();
    let line = format!("{}: {what}", world.now);
    world.trace.push(line);
    let differences = State::of(before).differences(&State::of(after));
    world
        .trace
        .extend(differences.into_iter().map(|it| format!("  * {it}")));
}

#[test]
#[ignore = "takes minutes and needs the original, named by KEEMESH_KPSCRIPT"]
fn a_member_with_the_original() {
    let program = std::env::var_os("KEEMESH_KPSCRIPT").expect("KEEMESH_KPSCRIPT is not set");
    let program = PathBuf::from(program);
    let all = share_out(seeds(4), |seed, findings| play(seed, &program, findings));
    all.end("original", |_| true);
}
