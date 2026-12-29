//! What a sync does with the login and the certificate of a server.

use super::*;

/// A device with a database at a server, that was synced once.
fn synced(home: &Home, dav: &Dav, scheme: &str) -> (Device, TargetId) {
    let mut device = home.device("first");
    let entry = entry(&format!("{}/dav", dav.typed(scheme)), "Shared.kdbx");
    let mut setup = entry.read(ServerKind::WebDav, Expected::Nothing).unwrap();
    let id = use_place(&mut device, set_up(&mut setup, LOGIN), LOGIN);
    device.enter("first");
    device.sync_well();
    dav.logins();
    (device, id)
}

#[test]
fn a_refused_login_stops_a_target_until_the_user_acts() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let (mut one, id) = synced(&home, &dav, "http://");
    dav.door().password = "another one";
    one.enter("second");
    assert_eq!(codes(&one.sync()), ["target-sign-in-refused"]);
    assert_eq!(dav.logins(), 1);
    for _ in 0..3 {
        assert_eq!(codes(&one.sync()), ["target-sign-in-refused"]);
    }
    home.restart(&mut one);
    assert_eq!(codes(&one.sync()), ["target-sign-in-refused"]);
    one.session.lock().unwrap();
    assert_eq!(codes(&one.catch_up()), ["target-sign-in-refused"]);
    one.unlock();
    assert_eq!(dav.logins(), 0);
    // The user wants to try it again.
    one.is_by_hand = true;
    assert_eq!(codes(&one.sync()), ["target-sign-in-refused"]);
    assert_eq!(dav.logins(), 1);
    one.is_by_hand = false;
    one.sign_ins.enter(id, secret("another one"));
    one.config.note_new_password(&one.path, id);
    one.sync_well();
    assert_eq!(titles_at(&dav, "Shared.kdbx"), ["first", "second"]);
}

#[test]
fn the_password_comes_from_the_store_of_the_system() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let (mut one, id) = synced(&home, &dav, "http://");
    home.restart(&mut one);
    one.enter("second");
    one.sync_well();

    // Nothing is shown to somebody who is not there. It goes on when the database
    // is open again.
    home.store.set(StoreState::Locked);
    one.enter("third");
    one.session.lock().unwrap();
    let before = home.store.questions();
    assert_eq!(codes(&one.catch_up()), ["locked"]);
    assert_eq!(home.store.questions(), before);
    one.unlock();

    // The user is asked once, not at every sync.
    home.store.set(StoreState::Dismissed);
    for _ in 0..3 {
        assert_eq!(codes(&one.sync()), ["target-no-password"]);
    }
    assert_eq!(home.store.questions(), before + 1);
    home.store.set(StoreState::Missing);
    assert_eq!(codes(&one.sync()), ["target-no-password"]);
    assert_eq!(one.sync().targets[0].state.follow_up(), FollowUp::User);
    assert_eq!(titles_at(&dav, "Shared.kdbx"), ["first", "second"]);

    // It works without the store as well.
    one.sign_ins.enter(id, secret(LOGIN));
    one.sync_well();
    assert_eq!(titles_at(&dav, "Shared.kdbx"), ["first", "second", "third"]);
}

#[test]
fn another_certificate_stops_a_target_until_the_user_has_seen_it() {
    let home = Home::new();
    let (old, new) = (
        Identity::alone(&Text::default()),
        Identity::alone(&Text::default()),
    );
    let dav = serve(&home.family, Some(&old));
    let (mut one, id) = synced(&home, &dav, "https://");
    let place = |device: &Device| {
        let target = &device.config.targets(&device.path)[0];
        target.place().server().unwrap().clone()
    };
    let seen = look_at_certificate(&place(&one), &JobControl::default()).unwrap();
    assert!(seen.is_accepted);

    // The same files at a server with another certificate.
    let other = serve(&home.family, Some(&new));
    *other.disk.lock().unwrap() = core::mem::take(&mut *dav.disk.lock().unwrap());
    let address = format!("{}/dav/Shared.kdbx", other.typed("https://"));
    one.config.change_server(&one.path, id, |server| {
        let Addresses::WebDav(routes) = &mut server.addresses else {
            panic!("no address");
        };
        routes[0].address = keemesh_sync::webdav::Address::parse(&address).unwrap();
    });
    one.enter("second");
    assert_eq!(codes(&one.sync()), ["target-certificate"]);
    assert_eq!(other.logins(), 0);
    let seen = look_at_certificate(&place(&one), &JobControl::default()).unwrap();
    assert_eq!(seen.before, Some(old.fingerprint()));
    assert_eq!(seen.certificate.fingerprint, new.fingerprint());
    assert!(!seen.is_accepted);
    // The one with the problem is shown, also behind another address.
    let mut both = place(&one);
    let Addresses::WebDav(routes) = &mut both.addresses else {
        panic!("no address");
    };
    let mut first = routes[0].clone();
    let address = format!("{}/dav/Shared.kdbx", dav.typed("https://"));
    first.address = keemesh_sync::webdav::Address::parse(&address).unwrap();
    routes.insert(0, first);
    let seen_of_both = look_at_certificate(&both, &JobControl::default()).unwrap();
    assert_eq!((seen_of_both.address, seen_of_both.is_accepted), (1, false));
    one.config.change_server(&one.path, id, |server| {
        server.trust(seen.address, seen.certificate.fingerprint);
    });
    one.sync_well();
    assert_eq!(titles_at(&other, "Shared.kdbx"), ["first", "second"]);
}

#[test]
fn the_configuration_keeps_what_it_does_not_know() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    let (mut one, _) = synced(&home, &dav, "https://");
    let place = one.config.targets(&one.path)[0].place().clone();
    home.restart(&mut one);
    assert_eq!(one.config.targets(&one.path)[0].place(), &place);
    let text = home.configuration();
    let file = home.family.folder.path().join("config/config.json");

    // Another version has written more.
    let more = text
        .replace("\"kind\": \"webdav\"", "\"kind\": \"webdav\", \"later\": 1")
        .replace("\"checks_versions\"", "\"later\": 2, \"checks_versions\"");
    assert_ne!(more, text);
    fs::write(&file, &more).unwrap();
    let reopen = |device: &mut Device| {
        let folder = home.family.folder.path();
        let paths = keemesh_platform::AppPaths {
            config: folder.join("config"),
            data: folder.join("data"),
            documents: None,
        };
        let (mut store, config, _) = crate::config::ConfigStore::open(&paths);
        device.config = config;
        store.save_job(&device.config).run().unwrap();
    };
    reopen(&mut one);
    assert_eq!(one.config.targets(&one.path)[0].place(), &place);
    assert_eq!(home.configuration().matches("\"later\"").count(), 2);

    // A certificate or an address that is damaged is never read as none. The
    // target is not used then, and stays in the file.
    let print = identity.fingerprint().to_string();
    for (part, broken) in [
        (&*print, "12:34"),
        ("https://127", "strange://127"),
        ("\"webdav\"", "\"carrier pigeon\""),
    ] {
        let damaged = text.replace(part, broken);
        assert_ne!(damaged, text, "{part}");
        fs::write(&file, &damaged).unwrap();
        reopen(&mut one);
        assert!(one.config.targets(&one.path).is_empty(), "{part}");
        assert!(home.configuration().contains(broken), "{part}");
    }
}
