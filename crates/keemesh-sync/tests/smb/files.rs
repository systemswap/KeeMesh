//! What is done with files, and what happens if others use them as well (NET-23,
//! SYNC-26, SYNC-26b).

use std::time::Duration;

use keemesh_sync::{
    smb::Smb,
    target::{Condition, Existing, Folder, Look, Moment, Place, Target, TargetError},
};
use smb2::types::{Command, flags::FileAccessMask as Access};

use crate::{
    calls::{ALL, Call, LIMIT, NEW, OLD, make, prepare},
    disk::{Disk, SECOND, status},
    server::{Act, FOLDER, NAME, Server, Settings, path},
    support::control::User,
};

const NOW: Moment = Moment::from_seconds(1_801_404_359);
const MEGABYTE: usize = 1 << 20;
const TEMPORARY: Place<'_> = Place::Beside(".new");

fn with(settings: Settings, prepare: impl FnOnce(&mut Disk)) -> Server {
    Server::with(settings, prepare)
}

/// Content that repeats nowhere.
fn content(length: usize) -> Vec<u8> {
    let numbers = 0..u32::try_from(length.div_ceil(4)).unwrap();
    let mut content: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
    content.truncate(length);
    content
}

#[test]
fn a_file_is_written_read_renamed_and_deleted() {
    let server = Server::new(Settings::default());
    let mut target = server.target();
    let user = User::new();
    assert_eq!(target.name(), NAME);
    assert!(target.look(Place::Database, &user).unwrap().is_none());
    let write = target.write(TEMPORARY, b"content", Condition::IfMissing, &user);
    write.unwrap();
    assert_eq!(server.state().disk.get(&path(".new")).unwrap(), b"content");
    let rename = target.rename(TEMPORARY, Place::Database, Existing::Replace, &user);
    rename.unwrap();
    let load = target.load(Place::Database, 100, &user);
    assert_eq!(load.unwrap(), b"content");
    let look = target.look(Place::Database, &user).unwrap().unwrap();
    assert_eq!(look.attributes.size, Some(7));
    assert_eq!(look.clock, Some(NOW));
    let list = target.list(Folder::OfDatabase, &user).unwrap();
    assert_eq!(list.items.len(), 1);
    target.delete(Place::Database, &user).unwrap();
    let load = target.load(Place::Database, 100, &user);
    assert_eq!(load, Err(TargetError::Missing));
    let state = server.state();
    assert_eq!(state.visits.len(), 1);
    assert!(!state.disk.is_in_use());
}

/// The sizes are around the ends of the pieces. A server without large requests,
/// or with only a few credits, gets smaller ones.
#[test]
fn files_of_every_size() {
    for settings in [
        Settings::default(),
        Settings {
            encrypts: false,
            ..Settings::default()
        },
        Settings {
            is_large: false,
            ..Settings::default()
        },
        Settings {
            credits: 1,
            ..Settings::default()
        },
        Settings {
            credits: 3,
            ..Settings::default()
        },
    ] {
        let server = Server::new(settings);
        let mut target = server.target();
        let user = User::new();
        let piece = 256 * 1024;
        for length in [0, 1, 65_535, 65_536, 65_537, piece, piece + 1, MEGABYTE] {
            let content = content(length);
            let write = target.write(TEMPORARY, &content, Condition::IfMissing, &user);
            write.unwrap();
            assert!(server.state().disk.get(&path(".new")).unwrap() == content);
            let load = target.load(TEMPORARY, LIMIT, &user).unwrap();
            assert!(load == content, "{length} {settings:?}");
            target.delete(TEMPORARY, &user).unwrap();
        }
    }
}

/// Everything that tells whether a file has changed, and not the time of the last
/// access (NET-23).
#[test]
fn how_a_file_looks() {
    let server = with(Settings::default(), |disk| {
        prepare(disk);
        disk.now += 70 * SECOND + 5_000_000;
    });
    let mut target = server.target();
    let user = User::new();
    let look = |target: &mut keemesh_sync::smb::Smb| -> Look {
        let look = target.look(Place::Database, &user);
        look.unwrap().unwrap()
    };
    let one = look(&mut target);
    assert_eq!(one.attributes.size, Some(OLD.len().try_into().unwrap()));
    assert_eq!(one.attributes.modified, Some(NOW));
    assert_eq!(one.attributes.changed, Some(NOW));
    assert_eq!(one.attributes.id, Some(1001));
    assert!(one.attributes.version.is_none());
    assert_eq!(one.clock, Moment::new(1_801_404_429, 500_000_000));
    assert!(!target.capabilities().checks_versions);

    // Somebody reads it.
    let file = server.state().disk.files[&path(NAME)].clone();
    make(Call::Load, &mut target, &user).unwrap();
    assert_ne!(server.state().disk.files[&path(NAME)], file);
    assert!(look(&mut target).attributes.is_same(&one.attributes));

    // Each of these alone is a change.
    type Change = fn(&mut crate::disk::File);
    let changes: [Change; 4] = [
        |file| file.content.push(0),
        |file| file.modified += 1,
        |file| file.changed += 1,
        |file| file.number += 1,
    ];
    for change in changes {
        let mut state = server.state();
        *state.disk.files.get_mut(&path(NAME)).unwrap() = file.clone();
        change(state.disk.files.get_mut(&path(NAME)).unwrap());
        drop(state);
        assert!(!look(&mut target).attributes.is_same(&one.attributes));
    }

    server.state().disk.has_no_numbers = true;
    assert_eq!(look(&mut target).attributes.id, None);
    server.once(Command::QueryInfo, || Act::Refuse(status::NOT_SUPPORTED));
    assert_eq!(look(&mut target).attributes.id, None);
}

/// The clock of the server goes on by the one of the device. Nobody trusts that for
/// long: then a new session begins, and the server tells its time again (SYNC-10).
#[test]
fn the_clock_of_the_server() {
    type Ask = fn(&mut Smb, &User) -> Option<Moment>;
    let asks: [Ask; 2] = [
        |target, user| target.look(Place::Database, user).unwrap().unwrap().clock,
        |target, user| target.list(Folder::OfDatabase, user).unwrap().clock,
    ];
    for ask in asks {
        // How long the last look was ago, and how many logins there were.
        for (wait, visits) in [(0, 1), (4, 1), (600, 1), (601, 2), (100_000, 2)] {
            let server = with(Settings::default(), prepare);
            let mut target = server.target();
            let user = User::new();
            assert_eq!(ask(&mut target, &user), Some(NOW));
            user.wait(Duration::from_secs(wait));
            server.state().disk.now += wait * SECOND;
            let expected = NOW.seconds() + i64::try_from(wait).unwrap();
            let expected = Some(Moment::from_seconds(expected));
            assert_eq!(ask(&mut target, &user), expected, "{wait}");
            let state = server.state();
            assert_eq!(state.visits.len(), visits, "{wait}");
            // The server is told that the old session is over.
            assert_eq!(state.visits[visits - 1].previous > 0, visits > 1);
        }
    }
    let settings = Settings {
        tells_time: false,
        ..Settings::default()
    };
    let server = with(settings, prepare);
    let look = server.target().look(Place::Database, &User::new());
    assert_eq!(look.unwrap().unwrap().clock, None);
}

/// A drive that is not connected must not look like a file that somebody has
/// deleted.
#[test]
fn the_folder_is_not_there() {
    for is_vague in [false, true] {
        let server = with(Settings::default(), |disk| {
            disk.folders.clear();
            disk.is_vague = is_vague;
        });
        let mut target = server.target().with_direct_overwriting();
        for call in [Call::Look, Call::List, Call::Create, Call::Overwrite] {
            let result = make(call, &mut target, &User::new());
            assert_eq!(result, Err(TargetError::NoFolder), "{call:?} {is_vague}");
        }
        assert!(server.state().disk.files.is_empty());
    }
}

/// What the procedure relies on: which of the files was not there.
#[test]
fn files_that_are_missing_or_there_already() {
    let server = with(Settings::default(), |disk| {
        disk.put(&path(NAME), OLD);
        disk.put(&path("other.new"), OLD);
    });
    let mut target = server.target();
    let user = User::new();
    for (call, expected) in [
        (Call::Create, TargetError::Changed),
        (Call::Replace, TargetError::Missing),
        (Call::Rename, TargetError::Missing),
        (Call::Delete, TargetError::Missing),
    ] {
        let contents = server.state().disk.contents();
        assert_eq!(make(call, &mut target, &user), Err(expected), "{call:?}");
        assert_eq!(server.state().disk.contents(), contents);
    }
    server.state().disk.put(&path("prepared.new"), NEW);
    let result = make(Call::Rename, &mut target, &user);
    assert_eq!(result, Err(TargetError::Changed));
    assert_eq!(server.state().disk.get(&path("other.new")).unwrap(), OLD);
    // A server that cannot replace a file. To try again would not help.
    server.once(Command::SetInfo, || Act::Refuse(status::NAME_COLLISION));
    let result = make(Call::Replace, &mut target, &user);
    assert_eq!(result, Err(TargetError::Refused));
    assert_eq!(server.state().disk.get(&path(NAME)).unwrap(), OLD);
}

#[test]
fn a_file_that_is_too_large() {
    let server = with(Settings::default(), prepare);
    let mut target = server.target();
    let size = u64::try_from(OLD.len()).unwrap();
    let user = User::new();
    let load = target.load(Place::Database, size - 1, &user);
    assert_eq!(load, Err(TargetError::TooLarge));
    assert_eq!(server.count(Command::Read), 0);
    assert_eq!(target.load(Place::Database, size, &user).unwrap(), OLD);
}

/// Nobody has asked for that, so it can be anything.
#[test]
fn more_content_than_was_asked_for() {
    let server = with(Settings::default(), prepare);
    server.once(Command::Read, || {
        Act::Alter(Box::new(|answer| {
            let length = u32::try_from(OLD.len() + 1).unwrap();
            answer.body[4..8].copy_from_slice(&length.to_le_bytes());
            answer.body.push(b'x');
        }))
    });
    let mut target = server.target();
    let load = target.load(Place::Database, LIMIT, &User::new());
    assert_eq!(load, Err(TargetError::Refused));
    assert_eq!(
        target.load(Place::Database, LIMIT, &User::new()).unwrap(),
        OLD
    );
}

/// The new file is taken back, so that nothing half stays there.
#[test]
fn the_disk_is_full() {
    for space in [0, 10, 300_000, MEGABYTE - 1] {
        let server = with(Settings::default(), |disk| {
            prepare(disk);
            disk.space = Some(space);
        });
        let contents = server.state().disk.contents();
        let mut target = server.target();
        let user = User::new();
        let content = content(MEGABYTE);
        let write = target.write(TEMPORARY, &content, Condition::IfMissing, &user);
        assert_eq!(write, Err(TargetError::Full), "{space}");
        assert_eq!(server.state().disk.contents(), contents);
        assert_eq!(server.state().visits.len(), 1);
    }
    // If it cannot be taken back, nobody says that all is as before.
    let server = with(Settings::default(), |disk| disk.space = Some(10));
    server.once(Command::SetInfo, || Act::Refuse(status::ACCESS_DENIED));
    let mut target = server.target();
    let result = make(Call::Create, &mut target, &User::new());
    assert_eq!(result, Err(TargetError::Unknown));
}

/// Some servers find out that there is no room only when they really write.
#[test]
fn the_disk_is_full_at_the_end() {
    let server = with(Settings::default(), prepare);
    let contents = server.state().disk.contents();
    server.once(Command::Flush, || Act::Refuse(status::DISK_FULL));
    let result = make(Call::Create, &mut server.target(), &User::new());
    assert_eq!(result, Err(TargetError::Full));
    assert_eq!(server.state().disk.contents(), contents);
}

#[test]
fn a_server_that_writes_only_a_part_at_once() {
    let server = with(Settings::default(), |disk| disk.most_at_once = Some(1000));
    let mut target = server.target();
    let content = content(5500);
    let write = target.write(TEMPORARY, &content, Condition::IfMissing, &User::new());
    write.unwrap();
    assert!(server.state().disk.get(&path(".new")).unwrap() == content);
    assert_eq!(server.count(Command::Write), 6);
}

/// What the server says about the length of what it has written must be possible.
/// Otherwise nobody knows what is in the file.
#[test]
fn a_server_that_has_written_nothing_or_too_much() {
    for count in [0, u32::try_from(NEW.len()).unwrap() + 1, u32::MAX] {
        let server = with(Settings::default(), prepare);
        server.once(Command::Write, move || {
            Act::Alter(Box::new(move |answer| {
                answer.body[4..8].copy_from_slice(&count.to_le_bytes());
            }))
        });
        let result = make(Call::Create, &mut server.target(), &User::new());
        assert_eq!(result, Err(TargetError::Unknown), "{count}");
    }
}

/// Whatever the reason is, a refused renaming is no success, and both files are as
/// before.
#[test]
fn a_renaming_that_the_server_refuses() {
    for (status, expected) in [
        (status::ACCESS_DENIED, TargetError::NotAllowed),
        (status::NOT_SUPPORTED, TargetError::Refused),
        (status::DISK_FULL, TargetError::Full),
    ] {
        for call in [Call::Replace, Call::Rename] {
            let server = with(Settings::default(), prepare);
            let contents = server.state().disk.contents();
            server.once(Command::SetInfo, move || Act::Refuse(status));
            let result = make(call, &mut server.target(), &User::new());
            assert_eq!(result, Err(expected), "{call:?} {status:#x}");
            assert_eq!(server.state().disk.contents(), contents);
        }
    }
}

#[test]
fn a_share_that_may_only_be_read() {
    let server = with(Settings::default(), |disk| {
        prepare(disk);
        disk.is_read_only = true;
    });
    let mut target = server.target().with_direct_overwriting();
    let contents = server.state().disk.contents();
    for call in ALL {
        let result = make(call, &mut target, &User::new());
        match call {
            Call::Look | Call::Load | Call::List => assert!(result.is_ok()),
            _ => assert_eq!(result, Err(TargetError::NotAllowed), "{call:?}"),
        }
    }
    assert_eq!(server.state().disk.contents(), contents);
}

/// Another program has the database open. Nothing happens then, and it can be tried
/// again later.
#[test]
fn a_file_that_somebody_has_open() {
    const READS: u32 = Access::FILE_READ_DATA;
    const WRITES: u32 = Access::FILE_WRITE_DATA;
    for (call, name, access, sharing, expected) in [
        // It is being written, or nobody may read it.
        (Call::Load, NAME, WRITES, 7, Some(TargetError::Refused)),
        (Call::Load, NAME, READS, 0, Some(TargetError::Refused)),
        (Call::Load, NAME, READS, 1, None),
        (Call::Look, NAME, WRITES, 0, None),
        // Whoever reads it goes on reading the old one.
        (Call::Replace, NAME, READS, 7, None),
        (Call::Replace, NAME, READS, 3, Some(TargetError::NotAllowed)),
        (
            Call::Replace,
            "prepared.new",
            READS,
            3,
            Some(TargetError::Refused),
        ),
        // It would only be marked as deleted.
        (
            Call::Delete,
            "prepared.new",
            READS,
            7,
            Some(TargetError::Refused),
        ),
        (Call::Overwrite, NAME, READS, 7, Some(TargetError::Refused)),
    ] {
        let about = format!("{call:?} {access} {sharing}");
        let server = with(Settings::default(), prepare);
        let handle = server.state().disk.hold(&path(name), access, sharing);
        let contents = server.state().disk.contents();
        let mut target = server.target().with_direct_overwriting();
        let result = make(call, &mut target, &User::new());
        assert_eq!(result.as_ref().err(), expected.as_ref(), "{about}");
        server.state().disk.close(handle).unwrap();
        if expected.is_some() {
            assert_eq!(server.state().disk.contents(), contents, "{about}");
            make(call, &mut target, &User::new()).unwrap();
            assert_eq!(server.state().visits.len(), 1);
        }
    }
}

/// Only if the user has set it up like that (SYNC-26b).
#[test]
fn writing_in_place() {
    let user = User::new();
    let overwrite = Condition::OverwriteUnseen;
    let server = with(Settings::default(), prepare);
    let write = server
        .target()
        .write(Place::Database, NEW, overwrite, &user);
    assert_eq!(write, Err(TargetError::Refused));
    assert_eq!(server.state().connections, 0);

    let mut target = server.target().with_direct_overwriting();
    // A longer one, a shorter one of which nothing stays at the end, and a new one.
    for (place, name) in [(Place::Database, NAME), (Place::Beside("b"), "b")] {
        for content in [&content(300_000)[..], NEW, b"", OLD] {
            target.write(place, content, overwrite, &user).unwrap();
            assert!(server.state().disk.get(&path(name)).unwrap() == content);
        }
    }
    let write = target.write(Place::Beside("b"), NEW, Condition::IfMissing, &user);
    assert_eq!(write, Err(TargetError::Changed));
}

/// Nobody can say what is in the file then.
#[test]
fn writing_in_place_that_fails() {
    for (command, number) in [
        (Command::Write, 0),
        (Command::Write, 1),
        (Command::Flush, 0),
        (Command::Close, 0),
    ] {
        let server = with(Settings::default(), prepare);
        server.nth(command, number, || Act::Refuse(status::DISK_FULL));
        let mut target = server.target().with_direct_overwriting();
        let write = target.write(
            Place::Database,
            &content(300_000),
            Condition::OverwriteUnseen,
            &User::new(),
        );
        assert_eq!(write, Err(TargetError::Unknown), "{command:?}");
    }
}

/// More than one answer is needed for the list.
#[test]
fn a_folder_with_many_files() {
    let server = with(Settings::default(), |disk| {
        disk.folders.push(format!("{FOLDER}\\folder"));
        disk.folders.push(format!("{FOLDER}\\folder\\below"));
        for number in 0..3000 {
            disk.put(&path(&format!("file {number}")), &[0; 3]);
        }
        disk.put("beside", OLD);
    });
    let mut target = server.target();
    let list = target.list(Folder::OfDatabase, &User::new()).unwrap();
    assert!(server.count(Command::QueryDirectory) > 3);
    assert_eq!(list.items.len(), 3001);
    assert_eq!(list.clock, Some(NOW));
    let (folders, files): (Vec<_>, Vec<_>) = list.items.iter().partition(|item| item.is_folder);
    assert_eq!(folders[0].name, "folder");
    assert_eq!((folders.len(), folders[0].size), (1, None));
    let is_right = |number: usize| {
        let name = format!("file {number}");
        let mut files = files.iter();
        files.any(|file| file.name == name && file.size == Some(3) && file.modified == Some(NOW))
    };
    assert!((0..3000).all(is_right));
}

/// A server that goes on for ever is stopped.
#[test]
fn a_folder_without_an_end() {
    let server = with(Settings::default(), |disk| {
        for number in 0..1000 {
            disk.put(&path(&format!("file {number}")), b"");
        }
    });
    // The first answer comes again and again.
    server.script(|command, count| {
        if command == Command::QueryDirectory && count > 0 {
            Act::DoWith(|state| state.disk.list_again())
        } else {
            Act::Do
        }
    });
    let result = server.target().list(Folder::OfDatabase, &User::new());
    assert_eq!(result, Err(TargetError::TooLarge));
}
