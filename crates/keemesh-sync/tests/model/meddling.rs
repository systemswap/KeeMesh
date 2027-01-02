//! Something else writes at the place: a sync service, another program, a user who puts
//! a backup back. It does so at every moment of a sync.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use keemesh_core::{
    crypto::NoControl,
    file,
    kdbx::Limits,
    model::{Database, Group, Uuid},
};
use keemesh_sync::{fingerprint::Checksum, status::Status};

use crate::{
    book::{Book, Content, facts_in, key_of, settings},
    device::{Device, EVERYTHING, NOTHING},
    findings::{Findings, empty_file, pass, put, rest},
    place::{Change, DATABASE, KINDS, Kind, OnlyIf, Place, World},
    way::Before,
};

const OWN: Uuid = Uuid::from_bytes([1; 16]);
const OTHER: Uuid = Uuid::from_bytes([2; 16]);

/// What happens at the place while the device syncs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meddling {
    /// An older file comes back.
    Older,
    /// The file of another device gets there without this program.
    OfOther,
    /// The same, in its place and slowly: first nothing is there, then half of it.
    OfOtherInPieces,
    /// The same, and the one from here is kept beside it, as sync services do it.
    WithConflictCopy,
    /// The file goes, and the same one comes back later.
    AwayAndBack,
    /// The same file is written once more, with another time.
    Touched,
}

const MEDDLING: [Meddling; 6] = [
    Meddling::Older,
    Meddling::OfOther,
    Meddling::OfOtherInPieces,
    Meddling::WithConflictCopy,
    Meddling::AwayAndBack,
    Meddling::Touched,
];

fn remove(world: &Mutex<World>, name: &str) {
    let mut world = world.lock().unwrap();
    let now = world.now;
    let change = Change::Delete {
        name: name.to_owned(),
    };
    world.places[0].change(change, usize::MAX, now).unwrap();
}

fn put_beside(world: &Mutex<World>, name: &str, content: &[u8]) {
    let mut world = world.lock().unwrap();
    let now = world.now;
    let change = Change::Write {
        name: name.to_owned(),
        content: Arc::new(content.to_vec()),
        only_if: OnlyIf::Nothing,
    };
    world.places[0].change(change, usize::MAX, now).unwrap();
}

fn there(world: &Mutex<World>) -> Option<Vec<u8>> {
    let world = world.lock().unwrap();
    world.places[0].database().map(|file| file.content.to_vec())
}

/// Says what has to happen before the call with this number.
fn meddle(
    what: Meddling,
    step: usize,
    world: &Mutex<World>,
    older: &[u8],
    other: &[u8],
    kept: &Mutex<Option<Vec<u8>>>,
) {
    match (what, step) {
        (Meddling::Older, 0) => put(world, 0, older.to_vec()),
        (Meddling::OfOther, 0) | (Meddling::OfOtherInPieces, 2) => put(world, 0, other.to_vec()),
        (Meddling::OfOtherInPieces, 0) => put(world, 0, Vec::new()),
        (Meddling::OfOtherInPieces, 1) => put(world, 0, other[..other.len() / 2].to_vec()),
        (Meddling::WithConflictCopy, 0) => {
            let present = there(world).unwrap_or_default();
            put_beside(world, "Family (conflict).kdbx", &present);
            put(world, 0, other.to_vec());
        }
        (Meddling::AwayAndBack, 0) => {
            *kept.lock().unwrap() = there(world);
            if kept.lock().unwrap().is_some() {
                remove(world, DATABASE);
            }
        }
        (Meddling::AwayAndBack, 1) => {
            if let (Some(content), None) = (kept.lock().unwrap().take(), there(world)) {
                put(world, 0, content);
            }
        }
        (Meddling::Touched, 0) => {
            if let Some(content) = there(world) {
                put(world, 0, content);
            }
        }
        _ => {}
    }
}

#[test]
fn something_else_writes_at_every_moment() {
    let mut all = Findings::default();
    for kind in KINDS {
        for what in MEDDLING {
            for is_locked in [false, true] {
                for at in 0..14 {
                    for apart in [1, 2] {
                        play(kind, what, is_locked, at, apart, &mut all);
                    }
                }
            }
        }
    }
    all.end("meddling", |_| false);
}

fn play(
    kind: Kind,
    what: Meddling,
    is_locked: bool,
    at: usize,
    apart: usize,
    findings: &mut Findings,
) {
    let world = World::new(vec![Place::new(kind)]);
    let file = empty_file();
    let [mut one, mut two] = [0, 1].map(|number| Device::new(number, &world, vec![0], &file));
    one.enter(OWN, "the first");
    for device in [&mut one, &mut two] {
        device.sync();
        pass(&world, 60_000);
    }
    let older = there(&world).unwrap();
    one.enter(OWN, "the second");
    one.sync();
    pass(&world, 60_000);
    one.enter(OWN, "the third");
    two.enter(OTHER, "from the other device");
    let other = two.disk.clone();
    let calls = Arc::new(Mutex::new((0, false)));
    let kept = Arc::new(Mutex::new(None));
    let before: Before = {
        let (calls, world) = (Arc::clone(&calls), Arc::clone(&world));
        Arc::new(move |_, _| {
            let mut calls = calls.lock().unwrap();
            if calls.0 >= at && (calls.0 - at).is_multiple_of(apart) {
                calls.1 = true;
                meddle(what, (calls.0 - at) / apart, &world, &older, &other, &kept);
            }
            calls.0 += 1;
        })
    };
    one.before_call = Some(before);
    if is_locked {
        one.sync_locked();
    } else {
        one.sync_with(NOTHING, None);
    }
    one.before_call = None;
    let (calls, has_happened) = *calls.lock().unwrap();
    if !has_happened || apart > 1 && at + 1 >= calls {
        return;
    }
    findings.runs += 1;
    if there(&world).is_none() || facts_in(&there(&world).unwrap()).is_none() {
        // The service ends its work.
        put(&world, 0, two.disk.clone());
    }
    let mut book = Book::default();
    let mut devices = [one, two];
    for device in &devices {
        book.join(&device.entered);
    }
    for found in rest(&world, &mut devices, &book) {
        let world = world.lock().unwrap();
        let class = format!("{kind:?}, {what:?}, locked {is_locked}: {found}");
        findings.add(
            class,
            &format!("call {at}, {apart}\n    {}", world.trace.join("\n    ")),
        );
    }
}

/// A file that is no state of this database, and what it is.
fn strangers() -> Vec<(&'static str, Vec<u8>)> {
    let root = Group::with_uuid(Uuid::from_bytes([77; 16]));
    let other = Content {
        database: Database::new(root),
        settings: settings(),
    };
    let mut with_key = other.clone();
    let key = key_of("another one").unwrap();
    let key = with_key.settings.renew_key(&key, &NoControl).unwrap();
    let with_key = file::save(
        &with_key.database,
        &with_key.settings,
        &key,
        &Limits::DESKTOP,
    );
    let same_family = Content::from_file(&empty_file()).unwrap();
    let mut same_settings = same_family.settings.clone();
    let key = key_of("a new one").unwrap();
    let key = same_settings.renew_key(&key, &NoControl).unwrap();
    let new_password = file::save(
        &same_family.database,
        &same_settings,
        &key,
        &Limits::DESKTOP,
    );
    vec![
        ("another database", other.to_file()),
        ("another database with another password", with_key.unwrap()),
        ("this database with a new password", new_password.unwrap()),
        ("a page", b"<html>Please sign in</html>".to_vec()),
        ("a text", b"Shopping list".to_vec()),
        ("a half from another device", {
            let mut file = same_family.to_file();
            file.truncate(file.len() / 2);
            file
        }),
        ("a later version of the format", {
            let mut file = empty_file();
            file[10] = 9;
            file
        }),
    ]
}

/// What is at the place and is not this database is never gone afterwards, whatever
/// the user agrees to and whatever was sent before.
#[test]
fn a_file_that_is_something_else_is_never_gone() {
    let mut runs = 0;
    for kind in KINDS {
        for (what, stranger) in strangers() {
            for before in ["nothing", "synced", "sent in vain"] {
                for has_change in [false, true] {
                    for way in ["open", "open and agreed", "locked", "agreed, then locked"] {
                        let world = World::new(vec![Place::new(kind)]);
                        let mut one = Device::new(0, &world, vec![0], &empty_file());
                        one.enter(OWN, "the first");
                        if before != "nothing" {
                            one.sync();
                            pass(&world, 60_000);
                        }
                        if before == "sent in vain" {
                            one.enter(OWN, "changed before");
                            one.send_in_vain();
                            pass(&world, 60_000);
                        }
                        put(&world, 0, stranger.clone());
                        pass(&world, 60_000);
                        if has_change {
                            one.enter(OWN, "changed");
                        }
                        let end = match way {
                            "open" => one.sync(),
                            "open and agreed" => one.sync_with(EVERYTHING, None),
                            "locked" => one.sync_locked(),
                            _ => {
                                one.sync_with(EVERYTHING, None);
                                one.sync_locked()
                            }
                        };
                        let case = format!("{kind:?}, {what}, {before}, {has_change}, {way}");
                        let world = world.lock().unwrap();
                        let sum = Checksum::of(&stranger);
                        let is_there = world.places[0]
                            .files
                            .values()
                            .any(|it| Checksum::of(&it.content) == sum);
                        assert!(is_there, "{case}");
                        let is_at_its_place =
                            Checksum::of(&world.places[0].database().unwrap().content) == sum;
                        let is_damaged =
                            ["a page", "a text", "a half from another device"].contains(&what);
                        let may_move = is_damaged && way.contains("agreed");
                        assert!(is_at_its_place || may_move, "{case}");
                        // Nobody looks there while nothing waits.
                        let has_looked =
                            has_change || before == "sent in vain" || !way.contains("locked");
                        if is_at_its_place && has_looked {
                            assert_ne!(end.status.unwrap(), [Status::Synced], "{case}");
                        }
                        runs += 1;
                    }
                }
            }
        }
    }
    println!("{runs} files of something else");
}

/// Files of others beside the database stay, whatever they are called, and the
/// temporary ones of this program go when they are old enough.
#[test]
fn only_own_files_are_removed() {
    const OF_OTHERS: [&str; 11] = [
        "Family (conflict).kdbx",
        "Family (unreadable 2027-01-01 00-00-00).kdbx",
        "Family.kdbx.bak",
        ".Family.kdbx",
        ".Family.kdbx.keemesh-tmp-",
        ".Family.kdbx.keemesh-tmp-0123456789ABCDEF",
        ".Family.kdbx.keemesh-tmp-0123456789abcde",
        ".Family.kdbx.keemesh-tmp-0123456789abcdef.kdbx",
        ".Familie.kdbx.keemesh-tmp-0123456789abcdef",
        "Family.kdbx.keemesh-tmp-0123456789abcdef",
        ".family.kdbx.keemesh-tmp-0123456789abcdef",
    ];
    const OWN_ONES: [&str; 2] = [
        ".Family.kdbx.keemesh-tmp-0123456789abcdef",
        ".Family-keemesh-tmp-0123456789abcdef.kdbx",
    ];
    for kind in KINDS {
        let world = World::new(vec![Place::new(kind)]);
        let mut one = Device::new(0, &world, vec![0], &empty_file());
        one.enter(OWN, "the first");
        one.sync();
        for name in OF_OTHERS.into_iter().chain(OWN_ONES) {
            put_beside(&world, name, b"something");
        }
        let names = || -> BTreeSet<String> {
            let world = world.lock().unwrap();
            world.places[0].files.keys().cloned().collect()
        };
        let all = names();
        pass(&world, 23 * 3_600_000);
        one.enter(OWN, "the second");
        one.sync();
        assert_eq!(names(), all, "{kind:?}");
        pass(&world, 2 * 3_600_000);
        one.enter(OWN, "the third");
        one.sync();
        let mut left = all;
        for name in OWN_ONES {
            assert!(left.remove(name));
        }
        assert_eq!(names(), left, "{kind:?}");
    }
}
