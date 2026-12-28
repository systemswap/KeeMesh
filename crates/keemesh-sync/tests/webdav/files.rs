//! What works if everything is as it should be.

use keemesh_sync::target::{
    Condition, Existing, Folder, Moment, Place, Target, TargetError, Version,
};

use crate::{
    disk::{Disk, NOW, Quirks, Versions, serve},
    server::{FILE, FOLDER, PATH, Server},
    support::control::User,
};

const DATABASE: &str = "a b.kdbx";
const LIMIT: u64 = 1 << 20;

#[test]
fn a_look_shows_what_the_server_says() {
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().put(DATABASE, b"12345");
    let server = serve(&disk);
    let mut target = server.target();
    assert_eq!(target.name(), DATABASE);

    let look = target.look(Place::Database, &User::new()).unwrap().unwrap();
    assert_eq!(look.attributes.size, Some(5));
    assert_eq!(look.attributes.modified, Some(Moment::from_seconds(NOW)));
    assert_eq!(look.clock, Some(Moment::from_seconds(NOW)));
    let version = look.attributes.version.unwrap();
    assert_eq!(
        (version.value.as_str(), version.is_weak),
        ("\"5-1\"", false)
    );
    // The server does not tell these.
    assert!(look.attributes.changed.is_none() && look.attributes.id.is_none());

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, FILE);
    let host = format!("127.0.0.1:{}", server.port());
    for (name, value) in [
        ("Host", host.as_str()),
        ("Depth", "0"),
        ("Connection", "close"),
        ("Cache-Control", "no-cache"),
        ("Accept-Encoding", "identity"),
        ("User-Agent", "KeeMesh"),
    ] {
        assert_eq!(requests[0].header(name), Some(value));
    }
    assert_eq!(requests[0].header("Authorization"), None);
}

#[test]
fn a_missing_file_is_not_a_missing_folder() {
    let server = serve(&Disk::new(Quirks::default()));
    let user = User::new();
    let look = server.target().look(Place::Database, &user);
    assert!(look.unwrap().is_none());
    let paths: Vec<String> = server.requests().into_iter().map(|it| it.path).collect();
    assert_eq!(paths, [FILE, FOLDER]);

    let elsewhere = server.address("/other/a.kdbx");
    let mut route = server.route(keemesh_sync::tls::Trust::Authorities);
    route.address = elsewhere;
    let mut target = crate::server::target(vec![route], None);
    let error = target.look(Place::Database, &user).unwrap_err();
    assert_eq!(error, TargetError::NoFolder);
    assert_eq!(
        target.list(Folder::OfDatabase, &user).unwrap_err(),
        TargetError::NoFolder
    );
    let write = target.write(Place::Database, b"1", Condition::IfMissing, &user);
    assert_eq!(write, Err(TargetError::NoFolder));
}

/// The way of a new version to the target, as the procedure goes it.
#[test]
fn a_file_is_written_and_takes_its_place() {
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().put(DATABASE, b"old");
    let server = serve(&disk);
    let mut target = server.target();
    let user = User::new();
    let new = Place::Beside(".50% & \"new\"?.tmp");

    target
        .write(new, b"new content", Condition::IfMissing, &user)
        .unwrap();
    assert_eq!(target.load(new, LIMIT, &user).unwrap(), b"new content");
    let again = target.write(new, b"other", Condition::IfMissing, &user);
    assert_eq!(again, Err(TargetError::Changed));

    let kept = target.rename(new, Place::Database, Existing::Keep, &user);
    assert_eq!(kept, Err(TargetError::Changed));
    assert_eq!(target.load(Place::Database, LIMIT, &user).unwrap(), b"old");
    target
        .rename(new, Place::Database, Existing::Replace, &user)
        .unwrap();
    let content = target.load(Place::Database, LIMIT, &user).unwrap();
    assert_eq!(content, b"new content");
    assert_eq!(disk.lock().unwrap().names(), [DATABASE]);

    // Now nothing is there with the other name.
    let missing = Err(TargetError::Missing);
    assert_eq!(target.delete(new, &user), missing);
    assert_eq!(
        target.rename(new, Place::Database, Existing::Replace, &user),
        missing
    );
    assert_eq!(target.load(new, LIMIT, &user), Err(TargetError::Missing));
    target.delete(Place::Database, &user).unwrap();
    assert!(disk.lock().unwrap().names().is_empty());
}

/// The new name in a renaming is written in the same way as the address of a
/// request for the file. A server that finds something else there gives the file a
/// name under which nobody finds it.
#[test]
fn both_names_of_a_renaming_are_written_in_the_same_way() {
    let disk = Disk::new(Quirks::default());
    let server = serve(&disk);
    let user = User::new();
    let origin = format!("http://127.0.0.1:{}", server.port());
    for name in ["Über uns #1 50%25 a+b.kdbx", "a&b;c=d,e@f:g'h(i)!$*~.kdbx"] {
        let mut route = server.route(keemesh_sync::tls::Trust::Authorities);
        route.address = server.address(&format!("/my folder/{name}"));
        let mut target = crate::server::target(vec![route], None);
        let beside = format!(".{name}");
        let (new, database) = (Place::Beside(&beside), Place::Database);
        target
            .write(new, b"1", Condition::IfMissing, &user)
            .unwrap();
        for (from, to) in [(new, database), (database, new), (new, database)] {
            target.rename(from, to, Existing::Keep, &user).unwrap();
            assert_eq!(target.load(to, LIMIT, &user).unwrap(), b"1");
            let requests = server.requests();
            let [.., rename, load] = &requests[..] else {
                panic!("two requests");
            };
            assert_eq!(
                (rename.method.as_str(), load.method.as_str()),
                ("MOVE", "GET")
            );
            let expected = format!("{origin}{}", load.path);
            assert_eq!(rename.header("Destination"), Some(expected.as_str()));
        }
        assert_eq!(disk.lock().unwrap().names(), [name]);
        target.delete(database, &user).unwrap();
    }
}

#[test]
fn a_write_with_a_version() {
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().put(DATABASE, b"1");
    let server = serve(&disk);
    let mut target = server.target();
    let user = User::new();
    let look = target.look(Place::Database, &user).unwrap().unwrap();
    let version = look.attributes.version.unwrap();
    let condition = Condition::IfVersion(&version);
    target
        .write(Place::Database, b"2", condition, &user)
        .unwrap();
    // The version is another one now.
    let late = target.write(Place::Database, b"3", condition, &user);
    assert_eq!(late, Err(TargetError::Changed));
    assert_eq!(disk.lock().unwrap().get(DATABASE), Some(b"2".as_slice()));
    let last = server.requests().pop().unwrap();
    assert_eq!(last.header("If-Match"), Some(version.value.as_str()));
    assert_eq!(last.header("If-None-Match"), None);
}

/// A version that the server would not accept as a condition, or one that it was
/// never seen to check (NET-16). Nothing is sent.
#[test]
fn a_condition_that_nobody_would_check_is_not_sent() {
    for (versions, checks_versions) in [
        (Versions::Weak, true),
        (Versions::Bare, true),
        (Versions::Strong, false),
    ] {
        let disk = Disk::new(Quirks {
            versions,
            ..Quirks::default()
        });
        disk.lock().unwrap().put(DATABASE, b"1");
        let server = serve(&disk);
        let mut route = server.route(keemesh_sync::tls::Trust::Authorities);
        route.checks_versions = checks_versions;
        let mut target = crate::server::target(vec![route], None);
        assert_eq!(target.capabilities().checks_versions, checks_versions);
        let user = User::new();
        let look = target.look(Place::Database, &user).unwrap().unwrap();
        let version: Version = look.attributes.version.unwrap();
        assert_eq!(version.is_weak, versions != Versions::Strong);
        let condition = Condition::IfVersion(&version);
        let result = target.write(Place::Database, b"2", condition, &user);
        assert_eq!(result, Err(TargetError::Refused));
        assert_eq!(server.methods(), ["PROPFIND"]);
    }
}

/// The user has allowed to overwrite whatever is there (SYNC-26b).
#[test]
fn a_write_without_a_condition_says_nothing_of_one() {
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().put(DATABASE, b"1");
    let server = serve(&disk);
    let write = server.target().write(
        Place::Database,
        b"2",
        Condition::OverwriteUnseen,
        &User::new(),
    );
    assert_eq!(write, Ok(()));
    let request = server.requests().pop().unwrap();
    assert_eq!(request.header("If-Match"), None);
    assert_eq!(request.header("If-None-Match"), None);
    assert_eq!(request.content, b"2");
}

/// An empty name would be the folder with everything in it.
#[test]
fn a_name_that_is_not_one_of_a_file_is_never_sent() {
    let server = Server::answering(|_| panic!("something was sent"));
    let mut target = server.target();
    let user = User::new();
    for name in ["", ".", "..", "/", "a/b", "../a", "a/", "a\0b"] {
        let place = Place::Beside(name);
        let refused = Err(TargetError::Refused);
        assert_eq!(target.delete(place, &user), refused, "{name:?}");
        let rename = target.rename(Place::Database, place, Existing::Replace, &user);
        assert_eq!(rename, refused, "{name:?}");
        let rename = target.rename(place, Place::Database, Existing::Replace, &user);
        assert_eq!(rename, refused, "{name:?}");
        let write = target.write(place, b"1", Condition::IfMissing, &user);
        assert_eq!(write, refused, "{name:?}");
    }
    assert!(server.requests().is_empty());
}

/// Larger than everything that is handed over at once, in both directions, and
/// also an empty one.
#[test]
fn large_and_empty_files() {
    let disk = Disk::new(Quirks::default());
    let server = serve(&disk);
    let mut target = server.target();
    let user = User::new();
    let large: Vec<u8> = (0..5_000_000_u32).map(|it| it.to_le_bytes()[1]).collect();
    for content in [large.as_slice(), b""] {
        let limit = u64::try_from(content.len()).unwrap();
        target
            .write(Place::Database, content, Condition::OverwriteUnseen, &user)
            .unwrap();
        assert_eq!(disk.lock().unwrap().get(DATABASE), Some(content));
        let loaded = target.load(Place::Database, limit, &user).unwrap();
        assert!(loaded == content);
    }
    disk.lock().unwrap().put(DATABASE, &large);
    let limit = u64::try_from(large.len()).unwrap() - 1;
    let loaded = target.load(Place::Database, limit, &user);
    assert_eq!(loaded, Err(TargetError::TooLarge));
}

#[test]
fn a_list_of_the_folder() {
    let disk = Disk::new(Quirks::default());
    let names = ["50% & <b>?#.kdbx", "Müsli \"x\".kdbx", "a b.kdbx"];
    for name in names {
        disk.lock().unwrap().put(name, name.as_bytes());
    }
    let server = serve(&disk);
    let listing = server
        .target()
        .list(Folder::OfDatabase, &User::new())
        .unwrap();
    let found: Vec<&str> = listing.items.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(found, names);
    for item in &listing.items {
        assert!(!item.is_folder);
        assert_eq!(item.size, Some(u64::try_from(item.name.len()).unwrap()));
        assert_eq!(item.modified, Some(Moment::from_seconds(NOW)));
    }
    assert_eq!(listing.clock, Some(Moment::from_seconds(NOW)));
    let request = server.requests().pop().unwrap();
    assert_eq!(request.path, FOLDER);
    assert_eq!(request.header("Depth"), Some("1"));
}

/// A call from within an asynchronous runtime would end the program.
#[test]
fn a_call_from_a_runtime_is_refused() {
    let server = serve(&Disk::new(Quirks::default()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let result = runtime.block_on(async { server.target().look(Place::Database, &User::new()) });
    assert_eq!(result.unwrap_err(), TargetError::Refused);
    assert_eq!(server.connections(), 0);
    assert!(PATH.ends_with(DATABASE));
}
