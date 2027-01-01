//! The setup, step by step.

use super::*;
use crate::load::{Central, LoadJob, suggested_copy};

fn begin(dav: &Dav, scheme: &str, expected: Expected) -> ServerSetup {
    let entry = entry(&format!("{}/dav", dav.typed(scheme)), "Shared.kdbx");
    entry.read(ServerKind::WebDav, expected).unwrap()
}

fn code<T: fmt::Debug>(result: Result<T, SetupError>) -> &'static str {
    result.unwrap_err().code()
}

#[test]
fn a_new_file_and_then_the_same_for_another_device() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    let control = JobControl::default();
    let mut one = home.device("first");
    // Without a scheme the connection is encrypted.
    let mut setup = begin(&dav, "", Expected::Nothing);
    let concerns = setup.look(&control).unwrap();
    let [Concern::Certificate { certificate, .. }] = &*concerns else {
        panic!("{concerns:?}");
    };
    assert_eq!(certificate.fingerprint, identity.fingerprint());
    // Nobody has agreed yet, so nobody learns the login.
    assert_eq!(
        code(setup.sign_in(&secret(LOGIN), &control)),
        "target-certificate"
    );
    assert_eq!(dav.logins(), 0);
    setup.agree(&concerns[0]);
    assert!(setup.finish().is_none());
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    assert!(
        dav.disk.lock().unwrap().names().is_empty(),
        "nothing is left"
    );
    let id = use_place(&mut one, setup.finish().unwrap(), LOGIN);
    one.enter("from one");
    one.sync_well();
    assert_eq!(titles_at(&dav, "Shared.kdbx"), ["from one"]);

    let mut setup = begin(&dav, "https://", Expected::Nothing);
    setup.agree(&concerns[0]);
    setup.look(&control).unwrap();
    setup.agree(&concerns[0]);
    assert_eq!(
        code(setup.sign_in(&secret(LOGIN), &control)),
        "setup-exists"
    );
    assert!(setup.finish().is_none());

    let mut setup = begin(&dav, "https://", Expected::Database);
    let checked = set_up(&mut setup, LOGIN);
    let folder = home.family.folder.path();
    let copy = suggested_copy(&setup, folder);
    assert_eq!(copy, folder.join("Shared.kdbx"));
    let paths = keemesh_platform::AppPaths {
        config: folder.to_owned(),
        data: folder.to_owned(),
        documents: None,
    };
    let job = LoadJob {
        central: Central::Server(Arc::new(setup)),
        working_copy: copy.clone(),
    };
    let loaded = job.run_in(&paths).unwrap();
    assert_eq!(loaded.place(), checked.place());
    let mut two = Device::new(
        copy,
        Config::default(),
        Some(Arc::clone(&home.family.clock)),
    );
    two.sign_ins = home.sign_ins();
    use_place(&mut two, checked, LOGIN);
    two.unlock();
    two.enter("from two");
    two.sync_well();
    one.sync_well();
    assert_eq!(one.titles(), ["from one", "from two"]);
    assert_eq!(two.titles(), one.titles());

    // An entry of the store is deleted with its target.
    assert_eq!(home.store.secrets(), [LOGIN, LOGIN]);
    let place = one.config.targets(&one.path)[0].place().clone();
    one.config.remove_target(&one.path, id);
    one.sign_ins.forget(id);
    one.sign_ins
        .delete(place.server().unwrap().secret.unwrap())
        .unwrap();
    assert_eq!(home.store.secrets(), [LOGIN]);
}

#[test]
fn a_refused_login_is_sent_once() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    let folder = "/remote.php/dav/files/maria/";
    for (kind, root) in [
        (ServerKind::WebDav, "/dav/"),
        (ServerKind::Nextcloud, folder),
        // Its second path would be the right one here.
        (ServerKind::OwnCloud, "/remote.php/webdav/"),
    ] {
        dav.door().root = root;
        let address = dav.typed("http://");
        let mut entry = entry(&address, "Shared.kdbx");
        if kind == ServerKind::WebDav {
            entry.address += "/dav";
        }
        let mut setup = entry.read(kind, Expected::Nothing).unwrap();
        for concern in setup.look(&control).unwrap() {
            setup.agree(&concern);
        }
        assert_eq!(dav.logins(), 0);
        let refused = code(setup.sign_in(&secret("wrong"), &control));
        assert_eq!((refused, dav.logins()), ("target-sign-in-refused", 1));
        assert!(setup.finish().is_none());
        // The user has corrected it.
        assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
        assert!(setup.finish().is_some());
        // What was right before does not count after another attempt.
        assert!(setup.sign_in(&secret("wrong"), &control).is_err());
        assert!(setup.finish().is_none());
        dav.logins();
    }
}

#[test]
fn a_readable_connection_needs_the_consent_of_the_user() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    for (asks, reads_password) in [(Asks::Readable, true), (Asks::Checksum, false)] {
        dav.door().asks = asks;
        let mut setup = begin(&dav, "http://", Expected::Nothing);
        let concern = Concern::Unencrypted { reads_password };
        let found = setup.look(&control).unwrap();
        assert_eq!(found, core::slice::from_ref(&concern));
        assert_eq!(
            code(setup.sign_in(&secret(LOGIN), &control)),
            "target-unprotected"
        );
        assert_eq!(dav.logins(), 0);
        setup.agree(&concern);
        assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
        assert_eq!(setup.place().allows_readable_password, reads_password);
        dav.logins();
    }
    assert!(dav.readable.swap(0, Ordering::SeqCst) > 0);

    // Later the same server, or somebody on the way, wants the password itself.
    let mut one = home.device("first");
    let checked = set_up(&mut begin(&dav, "http://", Expected::Nothing), LOGIN);
    use_place(&mut one, checked, LOGIN);
    one.sync_well();
    dav.door().asks = Asks::Readable;
    dav.logins();
    one.enter("late");
    assert_eq!(codes(&one.sync()), ["target-unprotected"]);
    assert_eq!(dav.readable.load(Ordering::SeqCst), 0);
}

#[test]
fn the_folder_of_the_user_is_found() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    let begin = |kind, path| {
        let entry = entry(&dav.typed("http://"), path);
        let mut setup = entry.read(kind, Expected::Nothing).unwrap();
        for concern in setup.look(&control).unwrap() {
            setup.agree(&concern);
        }
        setup
    };
    let (new, old) = ("/remote.php/dav/files/maria/", "/remote.php/webdav/");
    for (kind, root, result) in [
        (ServerKind::Nextcloud, new, None),
        (ServerKind::Nextcloud, old, Some("setup-no-user-folder")),
        (ServerKind::OwnCloud, new, None),
        (ServerKind::OwnCloud, old, None),
        (
            ServerKind::OwnCloud,
            "/other/",
            Some("setup-no-user-folder"),
        ),
    ] {
        dav.door().root = root;
        let mut setup = begin(kind, "Shared.kdbx");
        let done = setup.sign_in(&secret(LOGIN), &control);
        assert_eq!(
            done.err().map(|error| error.code()),
            result,
            "{kind:?} {root}"
        );
        if result.is_none() {
            let shown = setup.finish().unwrap().place().shown();
            assert!(shown.ends_with(&format!("{root}Shared.kdbx")), "{shown}");
        }
        // The user is right, only the folder in the path is missing.
        let mut setup = begin(kind, "Missing/Shared.kdbx");
        let done = code(setup.sign_in(&secret(LOGIN), &control));
        assert_eq!(
            done,
            result.unwrap_or("target-no-folder"),
            "{kind:?} {root}"
        );
    }
}

#[test]
fn a_busy_server_is_left_alone() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    let mut setup = begin(&dav, "http://", Expected::Nothing);
    for concern in setup.look(&control).unwrap() {
        setup.agree(&concern);
    }
    let mut one = home.device("first");
    for status in [423, 429] {
        dav.door().says = Some(Answer::new(status).with("Retry-After", "600"));
        let before = dav.server.requests().len();
        let wait = Duration::from_secs(600);
        let busy = SetupError::Server(TargetError::Busy(wait));
        assert_eq!(setup.sign_in(&secret(LOGIN), &control), Err(busy));
        assert_eq!(dav.server.requests().len(), before + 1);
    }
    dav.door().says = None;
    let checked = set_up(&mut setup, LOGIN);
    use_place(&mut one, checked, LOGIN);
    dav.door().says = Some(Answer::new(429).with("Retry-After", "600"));
    let result = one.sync();
    assert_eq!(codes(&result), ["target-busy"]);
    assert_eq!(result.wait(), Some(Duration::from_secs(600)));
}

#[test]
fn every_step_can_be_cancelled() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    dav.door().root = "/remote.php/webdav/";
    let entry = entry(&dav.typed("https://"), "Shared.kdbx");
    let mut setup = entry.read(ServerKind::OwnCloud, Expected::Nothing).unwrap();
    let control = JobControl::default();
    control.cancel();
    assert_eq!(code(setup.look(&control)), "cancelled");
    let concerns = setup.look(&JobControl::default()).unwrap();
    setup.agree(&concerns[0]);

    let mut count = 0;
    loop {
        let control = Arc::new(JobControl::default());
        let user = Arc::clone(&control);
        let mut left: usize = count;
        dav.door().watch = Box::new(move |_| {
            if left == 0 {
                user.cancel();
            }
            left = left.wrapping_sub(1);
        });
        let done = setup.sign_in(&secret(LOGIN), &control);
        dav.door().watch = Box::new(|_| {});
        if done.is_ok() {
            break;
        }
        assert_eq!(code(done), "cancelled", "at request {count}");
        assert!(setup.finish().is_none());
        count += 1;
    }
    assert!(count > 8, "only {count} requests");
    assert!(setup.finish().is_some());
}

#[test]
fn a_server_that_cannot_replace_is_told_apart() {
    let home = Home::new();
    let quirks = Quirks {
        ignores_if_match: true,
        ignores_if_none_match: true,
        has_no_move: true,
        ..Quirks::default()
    };
    let dav = serve_with(&home.family, None, quirks);
    let control = JobControl::default();
    let mut setup = begin(&dav, "http://", Expected::Nothing);
    for concern in setup.look(&control).unwrap() {
        setup.agree(&concern);
    }
    let concern = setup.sign_in(&secret(LOGIN), &control).unwrap();
    assert_eq!(concern, Some(Concern::OverwritesDirectly));
    assert!(!setup.finish().unwrap().overwrites_directly);
    setup.agree(&Concern::OverwritesDirectly);
    assert!(setup.finish().unwrap().overwrites_directly);
}

/// How the database will be written there, by the only address.
fn way_of(setup: &ServerSetup) -> (bool, bool) {
    let Addresses::WebDav(routes) = &setup.place().addresses else {
        panic!("no WebDAV");
    };
    (routes[0].checks_versions, routes[0].writes_in_place)
}

/// A server that checks versions and keeps the half of a file is not written in place,
/// except if it keeps more about a file than the file itself. If nothing else is
/// possible, the user is asked (SYNC-26, SYNC-26b).
#[test]
fn a_server_that_keeps_halves_is_told_apart() {
    use ServerKind::{Nextcloud, OwnCloud, WebDav};
    let home = Home::new();
    let control = JobControl::default();
    for (kind, keeps_halves, has_no_move, in_place, is_asked) in [
        (WebDav, false, false, true, false),
        (WebDav, false, true, true, false),
        (WebDav, true, false, false, false),
        (WebDav, true, true, false, true),
        (Nextcloud, true, false, true, false),
        (OwnCloud, true, false, true, false),
    ] {
        let quirks = Quirks {
            keeps_halves,
            has_no_move,
            ..Quirks::default()
        };
        let dav = serve_with(&home.family, None, quirks);
        let (root, path) = match kind {
            WebDav => ("/dav/", "/dav/Shared.kdbx"),
            _ => ("/remote.php/dav/files/maria/", "Shared.kdbx"),
        };
        dav.door().root = root;
        let entry = entry(&dav.typed("http://"), path);
        let mut setup = entry.read(kind, Expected::Nothing).unwrap();
        for concern in setup.look(&control).unwrap() {
            setup.agree(&concern);
        }
        let concern = setup.sign_in(&secret(LOGIN), &control).unwrap();
        let what = format!("{kind:?} {keeps_halves} {has_no_move}");
        assert_eq!(way_of(&setup), (true, in_place), "{what}");
        let expected = is_asked.then_some(Concern::OverwritesDirectly);
        assert_eq!(concern, expected, "{what}");
        // Nothing of the examination is left.
        assert!(dav.disk.lock().unwrap().names().is_empty(), "{what}");
    }
}

#[test]
fn what_is_no_database_is_not_taken() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    let mut setup = begin(&dav, "http://", Expected::Database);
    for concern in setup.look(&control).unwrap() {
        setup.agree(&concern);
    }
    assert_eq!(
        code(setup.sign_in(&secret(LOGIN), &control)),
        "setup-missing"
    );
    dav.disk
        .lock()
        .unwrap()
        .put("Shared.kdbx", b"something else");
    let result = setup.sign_in(&secret(LOGIN), &control);
    assert!(matches!(result, Err(SetupError::Database(_))), "{result:?}");
    assert!(setup.finish().is_none());
}

#[test]
fn nothing_about_the_login_is_in_a_text() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let mut one = home.device("first");
    let mut setup = begin(&dav, "http://", Expected::Nothing);
    let checked = set_up(&mut setup, LOGIN);
    let mut texts = vec![format!("{setup:?}"), format!("{checked:?}")];
    use_place(&mut one, checked, LOGIN);
    texts.push(format!("{:?}", one.config));
    texts.push(format!("{:?}", one.sign_ins));
    texts.push(format!("{:?}", one.request().targets));
    dav.door().password = "another one";
    texts.push(format!("{:?}", one.sync()));
    home.restart(&mut one);
    texts.push(home.configuration());
    for text in texts {
        assert!(!text.contains(LOGIN), "{text}");
    }
}
