//! Finding out what a server does with conditions, without any danger for the
//! database (NET-16, SYNC-26).

use std::sync::{Arc, Mutex};

use keemesh_sync::{
    target::{Condition, Place, Target, TargetError},
    webdav::Findings,
};

use crate::{
    disk::{Disk, Quirks, Versions, serve},
    server::Server,
    support::{control::User, http::Answer},
};

const DATABASE: &str = "a b.kdbx";

fn examine(quirks: Quirks) -> Result<Findings, TargetError> {
    let disk = Disk::new(quirks);
    disk.lock().unwrap().put(DATABASE, b"the database");
    let server = serve(&disk);
    let findings = server.target().examine(&User::new());
    // Nothing is left, and nothing has happened to the database.
    let disk = disk.lock().unwrap();
    assert_eq!(disk.names(), [DATABASE]);
    assert_eq!(disk.get(DATABASE), Some(b"the database".as_slice()));
    for request in server.requests() {
        assert!(request.path.contains("keemesh-tmp-"), "{request:?}");
        let destination = request.header("Destination");
        assert!(destination.is_none_or(|it| it.contains("keemesh-tmp-")));
    }
    findings
}

/// The test server keeps no halves. Where no versions are checked, nobody asks.
fn findings(checks_versions: bool, renames: bool, keeps_existing: bool) -> Findings {
    Findings {
        checks_versions,
        renames,
        keeps_existing,
        keeps_whole: checks_versions,
    }
}

#[test]
fn a_server_that_does_everything_right() {
    let all = findings(true, true, true);
    assert_eq!(examine(Quirks::default()), Ok(all));
    // Many servers mark a version as weak in the first second.
    let quirks = Quirks {
        versions: Versions::WeakAtFirst(2),
        ..Quirks::default()
    };
    assert_eq!(examine(quirks), Ok(all));
}

/// Each of these would silently overwrite what another device has written.
#[test]
fn a_server_that_does_not_check_versions() {
    let expected = findings(false, true, true);
    for change in [
        (|quirks| quirks.ignores_if_match = true) as fn(&mut Quirks),
        |quirks| quirks.ignores_if_none_match = true,
        |quirks| quirks.hates_if_match = true,
        |quirks| quirks.lies_about_conditions = true,
        |quirks| quirks.versions = Versions::Weak,
        |quirks| quirks.versions = Versions::None,
        |quirks| quirks.versions = Versions::Bare,
        // The version stays the same after a change of the same size.
        |quirks| quirks.versions = Versions::OfSize,
        |quirks| quirks.versions = Versions::WeakAtFirst(1000),
        // It refuses the wrong version, but only for the first moment.
        |quirks| {
            quirks.versions = Versions::WeakAtFirst(2);
            quirks.ignores_if_match = true;
        },
    ] {
        let mut quirks = Quirks::default();
        change(&mut quirks);
        assert_eq!(examine(quirks), Ok(expected), "{quirks:?}");
    }
}

#[test]
fn a_server_that_cannot_rename_as_it_should() {
    for change in [
        (|quirks| quirks.ignores_overwrite = true) as fn(&mut Quirks),
        |quirks| quirks.lies_about_overwrite = true,
    ] {
        let mut quirks = Quirks::default();
        change(&mut quirks);
        let result = examine(quirks);
        assert_eq!(result, Ok(findings(true, true, false)), "{quirks:?}");
    }
    for change in [
        (|quirks| quirks.has_no_move = true) as fn(&mut Quirks),
        |quirks| quirks.never_replaces = true,
    ] {
        let mut quirks = Quirks::default();
        change(&mut quirks);
        let result = examine(quirks);
        assert_eq!(result, Ok(findings(true, false, false)), "{quirks:?}");
    }
}

/// It checks versions and does everything else right, but a connection that breaks leaves
/// half a file. Nobody would notice without trying it (SYNC-26).
#[test]
fn a_server_that_keeps_halves() {
    let quirks = Quirks {
        keeps_halves: true,
        ..Quirks::default()
    };
    let expected = Findings {
        keeps_whole: false,
        ..findings(true, true, true)
    };
    assert_eq!(examine(quirks), Ok(expected));
    // The same if a file cannot take the place of another one.
    let quirks = Quirks {
        has_no_move: true,
        ..quirks
    };
    let expected = Findings {
        keeps_whole: false,
        ..findings(true, false, false)
    };
    assert_eq!(examine(quirks), Ok(expected));
}

#[test]
fn a_folder_that_cannot_be_written() {
    let quirks = Quirks {
        is_read_only: true,
        ..Quirks::default()
    };
    assert_eq!(examine(quirks), Err(TargetError::NotAllowed));
}

/// The connection ends at every place in the examination. There is an error or
/// a true result then, and never too good a one. What is left over has the name
/// of a temporary file, so that it goes with one of the next syncs.
#[test]
fn an_examination_that_is_interrupted() {
    let count = |cut: Option<usize>| {
        let disk = Disk::new(Quirks {
            ignores_if_match: true,
            ..Quirks::default()
        });
        disk.lock().unwrap().put(DATABASE, b"the database");
        let shared = Arc::clone(&disk);
        let server = Server::new(None, move |visit| {
            let request = visit.request().unwrap();
            let answer = shared.lock().unwrap().answer(&request);
            if cut != Some(visit.number) {
                answer.send(&mut *visit.stream);
            }
        });
        let result = server.target().examine(&User::new());
        let disk = disk.lock().unwrap();
        assert_eq!(disk.get(DATABASE), Some(b"the database".as_slice()));
        let names = disk.names();
        assert!(
            names
                .iter()
                .all(|name| *name == DATABASE || name.contains(".keemesh-tmp-"))
        );
        if cut.is_some_and(|cut| cut < server.connections() - 2) {
            assert!(result.is_err(), "{cut:?} {result:?}");
        } else {
            assert_eq!(result, Ok(findings(false, true, true)));
        }
        server.connections()
    };
    let all = count(None);
    assert!(all > 10);
    for cut in 0..all {
        count(Some(cut));
    }
}

/// While somebody else writes, an answer can be right by accident. It is asked
/// about files that nobody else has.
#[test]
fn every_examination_uses_new_names() {
    let names = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&names);
    let server = Server::answering(move |request| {
        seen.lock().unwrap().push(request.path.clone());
        Answer::new(403)
    });
    for _ in 0..2 {
        let result = server.target().examine(&User::new());
        assert_eq!(result, Err(TargetError::NotAllowed));
    }
    let names = names.lock().unwrap();
    // One write and two deletions each time.
    assert_eq!(names.len(), 6);
    assert_ne!(names[0], names[3]);
}

/// The result is what decides about the way of writing.
#[test]
fn a_server_counts_as_checked_only_with_the_result() {
    let server = serve(&Disk::new(Quirks::default()));
    let mut route = server.route(keemesh_sync::tls::Trust::Authorities);
    route.checks_versions = false;
    let mut target = crate::server::target(vec![route.clone()], None);
    let user = User::new();
    route.checks_versions = target.examine(&user).unwrap().checks_versions;
    assert!(!target.capabilities().checks_versions);
    let mut target = crate::server::target(vec![route], None);
    assert!(target.capabilities().checks_versions);
    target
        .write(Place::Database, b"1", Condition::IfMissing, &user)
        .unwrap();
}
