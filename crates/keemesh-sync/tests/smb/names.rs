//! Names of servers, shares, folders and files (NET-23, NET-20a).

use keemesh_sync::{
    smb::{Address, Smb},
    target::{Condition, Existing, Folder, Place, Target, TargetError},
};
use smb2::types::Command;

use crate::{
    calls::{Call, LIMIT, NEW, OLD, make},
    server::{Act, SHARE, Server, Settings, login},
    support::control::User,
};

/// The same bytes of a name arrive at the server, whatever is in it.
#[test]
fn folders_and_files_with_unusual_names() {
    for (folder, name) in [
        ("", "a.kdbx"),
        ("Müsli & Söhne", "Paßwörter (alt) #1 100%.kdbx"),
        // Two letters and two marks instead of two letters.
        ("Mu\u{308}sli", "u\u{308}.kdbx"),
        ("a\\B\\c d\\é", "日本語 🔑.KDBX"),
        ("a'b\\$c", "~x!+=,;[]{}^`@.kdbx"),
    ] {
        let path = |name: &str| match folder {
            "" => name.to_owned(),
            folder => format!("{folder}\\{name}"),
        };
        let server = Server::with(Settings::default(), |disk| {
            let ends = folder.match_indices('\\').map(|(end, _)| end);
            let folders = ends.map(|end| folder[..end].to_owned());
            disk.folders.extend(folders.chain([folder.to_owned()]));
            disk.put(&path(name), OLD);
        });
        let host = server.host();
        let address = Address::of_file(&host, SHARE, &path(name)).unwrap();
        let mut target = Smb::new(vec![address], login()).unwrap();
        let user = User::new();
        assert_eq!(target.name(), name);
        assert_eq!(target.load(Place::Database, LIMIT, &user).unwrap(), OLD);
        let new = format!("{name}.neü");
        let new = Place::Beside(&new);
        target.write(new, NEW, Condition::IfMissing, &user).unwrap();
        let list = target.list(Folder::OfDatabase, &user).unwrap();
        let mut names: Vec<_> = list.items.iter().map(|item| item.name.as_str()).collect();
        names.retain(|other| other.starts_with(name));
        assert_eq!(names, [name, &format!("{name}.neü")]);
        let replace = target.rename(new, Place::Database, Existing::Replace, &user);
        replace.unwrap();
        assert_eq!(server.state().disk.get(&path(name)).unwrap(), NEW);
        assert_eq!(server.state().disk.files.len(), 1);
    }
}

/// Nothing is asked of the server then, not even a connection.
#[test]
fn places_that_are_no_names() {
    let server = Server::new(Settings::default());
    let mut target = server.target().with_direct_overwriting();
    let user = User::new();
    let long = "a".repeat(256);
    for name in [
        "", ".", "..", "a/b", "a\\b", "..\\a", "\\", "a:b", "a\0", "a*", "a?", "a\"", "a<", "a>",
        "a|", "a.", "a ", "a\n", &long,
    ] {
        let place = Place::Beside(name);
        let to = Place::Database;
        let new = Condition::IfMissing;
        for result in [
            target.look(place, &user).map(|_| ()),
            target.load(place, LIMIT, &user).map(|_| ()),
            target.write(place, NEW, new, &user),
            target.write(place, NEW, Condition::OverwriteUnseen, &user),
            target.rename(place, to, Existing::Replace, &user),
            target.rename(to, place, Existing::Keep, &user),
            target.delete(place, &user),
        ] {
            assert_eq!(result, Err(TargetError::Refused), "{name:?}");
        }
    }
    assert_eq!(server.state().connections, 0);
}

/// Whatever a server says, no name leads out of the folder.
#[test]
fn a_list_with_names_that_are_paths() {
    let server = Server::with(Settings::default(), |disk| {
        disk.put(&crate::server::path("good.kdbx"), OLD);
        disk.put(&crate::server::path("..b..c"), OLD);
        disk.put(&crate::server::path("§"), OLD);
    });
    server.once(Command::QueryDirectory, || {
        Act::Alter(Box::new(|answer| {
            // The names stay as long as they are.
            for (old, new) in [("..b..c", "..\\../"), ("§", "/")] {
                let units = |text: &str| -> Vec<u8> {
                    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
                };
                let (old, new) = (units(old), units(new));
                let mut parts = answer.body.windows(old.len());
                let at = parts.position(|part| part == old).unwrap();
                answer.body[at..at + new.len()].copy_from_slice(&new);
            }
        }))
    });
    let mut target = server.target();
    let list = target.list(Folder::OfDatabase, &User::new()).unwrap();
    let names: Vec<_> = list.items.iter().map(|item| item.name.as_str()).collect();
    assert!(
        !names.contains(&"§") && !names.contains(&"..b..c"),
        "{names:?}"
    );
    assert!(names.iter().all(|name| !name.contains(['/', '\\'])));
}

/// A server can answer that the file is somewhere else (NET-20a). Nobody goes
/// there, and nobody asks where it is.
#[test]
fn links_and_referrals_are_not_followed() {
    const STOPPED_ON_LINK: u32 = 0x8000_002D;
    const PATH_NOT_COVERED: u32 = 0xC000_0257;
    const IO_REPARSE_TAG_NOT_HANDLED: u32 = 0xC000_0279;
    for reason in [
        STOPPED_ON_LINK,
        PATH_NOT_COVERED,
        IO_REPARSE_TAG_NOT_HANDLED,
    ] {
        for call in [
            Call::Look,
            Call::Load,
            Call::List,
            Call::Replace,
            Call::Delete,
        ] {
            let server = Server::with(Settings::default(), crate::calls::prepare);
            server.once(Command::Create, move || Act::Refuse(reason));
            let result = make(call, &mut server.target(), &User::new());
            assert_eq!(result, Err(TargetError::Refused), "{call:?} {reason:X}");
            assert_eq!(server.count(Command::Create), 1);
            assert_eq!(server.count(Command::Ioctl), 0);
        }
    }
}
