//! The way through the folders of a server, and the choice of a file (9.4).

use super::*;
use crate::testing::smb::server::{
    FOLDER, NAME, PASSWORD as SMB_LOGIN, SHARE, Server, Settings as SmbSettings, USER as SMB_USER,
    path,
};

/// A setup up to the point where the server shows its folders. No path was typed.
fn begin(kind: ServerKind, address: String, user: &str) -> ServerSetup {
    let entry = ServerEntry {
        address,
        user: user.to_owned(),
        ..ServerEntry::default()
    };
    let mut setup = entry.read_server(kind).unwrap();
    for concern in setup.look(&JobControl::default()).unwrap() {
        setup.agree(&concern);
    }
    setup
}

fn at(dav: &Dav) -> ServerSetup {
    begin(ServerKind::WebDav, format!("{}/dav", dav.typed("")), USER)
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

/// The names in a folder, those of folders with a slash.
fn list(browser: &mut ServerBrowser, path: &[&str]) -> Result<Vec<String>, &'static str> {
    let folder = browser.list(&names(path), &JobControl::default());
    folder.map(|it| shown(&it)).map_err(|error| error.code())
}

fn shown(folder: &ServerFolder) -> Vec<String> {
    let items = folder.items.iter();
    items
        .map(|it| it.name.clone() + if it.is_folder { "/" } else { "" })
        .collect()
}

fn refusal<T: fmt::Debug>(result: Result<T, EntryProblem>) -> (EntryField, &'static str) {
    let problem = result.unwrap_err();
    (problem.field, problem.code)
}

/// Two folders, one in the other, and a database of somebody else.
fn fill(dav: &Dav) {
    let mut disk = dav.disk.lock().unwrap();
    for folder in ["Drive/", "Drive/Müsli & Co/"] {
        disk.folders.insert(folder.to_owned());
    }
    disk.put("Drive/readme.txt", b"x");
}

#[test]
fn a_new_file_in_a_folder_and_then_the_same_for_another_device() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    fill(&dav);
    let control = JobControl::default();
    let mut setup = at(&dav);
    let mut browser = setup.browse(&secret(LOGIN)).unwrap();
    // Nobody has signed in yet.
    assert_eq!(dav.logins(), 0);
    assert_eq!(list(&mut browser, &[]).unwrap(), ["Drive/"]);
    assert_eq!(list(&mut browser, &["Drive"]).unwrap(), ["Müsli & Co/"]);
    let place = names(&["Drive", "Müsli & Co"]);
    assert_eq!(
        list(&mut browser, &["Drive", "Müsli & Co"]).unwrap(),
        [""; 0]
    );
    assert_eq!(dav.logins(), 3);

    // A name that is not possible everywhere is refused before anything is sent.
    for (name, code) in [
        ("", "file-name-missing"),
        ("a/b", "file-name-characters"),
        ("con", "file-name-reserved"),
        ("..", "file-name-dot-at-end"),
    ] {
        let (field, found) = refusal(setup.choose(&browser, &place, name, Expected::Nothing));
        assert_eq!((field, found), (EntryField::Path, code), "{name}");
    }
    assert!(setup.finish().is_none());
    setup
        .choose(&browser, &place, "Our file", Expected::Nothing)
        .unwrap();
    assert_eq!(dav.logins(), 0);
    // The certificate that was confirmed counts for the file as well.
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    let mut one = home.device("first");
    use_place(&mut one, setup.finish().unwrap(), LOGIN);
    one.enter("from one");
    one.sync_well();
    let file = "Drive/Müsli & Co/Our file.kdbx";
    assert_eq!(titles_at(&dav, file), ["from one"]);

    // A new file never takes the place of one that is there.
    let mut setup = at(&dav);
    let mut browser = setup.browse(&secret(LOGIN)).unwrap();
    let items = list(&mut browser, &["Drive", "Müsli & Co"]).unwrap();
    assert_eq!(items, ["Our file.kdbx"]);
    setup
        .choose(&browser, &place, "Our file", Expected::Nothing)
        .unwrap();
    let error = setup.sign_in(&secret(LOGIN), &control).unwrap_err();
    assert_eq!(error.code(), "setup-exists");
    assert_eq!(titles_at(&dav, file), ["from one"]);
    // The same setup goes on with another choice.
    setup
        .choose(&browser, &place, "Our file.kdbx", Expected::Database)
        .unwrap();
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    assert!(setup.content().is_some());
    let place = setup.finish().unwrap();
    assert_eq!(place.expected, Expected::Database);
    let shown = setup.place().shown();
    assert!(
        shown.ends_with("/dav/Drive/Müsli & Co/Our file.kdbx"),
        "{shown}"
    );
}

/// A typed path keeps what the user has agreed to, too.
#[test]
fn a_path_can_still_be_typed() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    fill(&dav);
    let control = JobControl::default();
    let mut setup = at(&dav);
    // Without a file nobody signs in.
    let error = setup.sign_in(&secret(LOGIN), &control).unwrap_err();
    assert_eq!((error.code(), dav.logins()), ("setup-missing", 0));
    for (path, code) in [
        ("", "setup-path-missing"),
        ("Drive/", "setup-path-is-folder"),
        ("../a.kdbx", "setup-path"),
        ("Drive/a?.kdbx", "file-name-characters"),
    ] {
        let problem = refusal(setup.choose_typed(path, Expected::Nothing));
        assert_eq!(problem, (EntryField::Path, code), "{path}");
    }
    setup
        .choose_typed("/Drive/Typed", Expected::Nothing)
        .unwrap();
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    let shown = setup.place().shown();
    assert!(shown.ends_with("/dav/Drive/Typed.kdbx"), "{shown}");
}

/// The way begins in the folder of the typed path if that is there.
#[test]
fn where_the_way_begins() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    fill(&dav);
    let control = JobControl::default();
    let setup = begin(
        ServerKind::WebDav,
        format!("{}/dav", dav.typed("http://")),
        USER,
    );
    let mut browser = setup.browse(&secret(LOGIN)).unwrap();
    for (path, expected) in [
        (&["Drive"][..], &["Drive"][..]),
        (&["gone"], &[]),
        (&["Drive", "..", "x"], &[]),
        (&[], &[]),
    ] {
        let (path, folder) = browser.begin(names(path), &control).unwrap();
        assert_eq!(path, expected);
        assert!(folder.takes_files);
    }
    let folder = |kind, address: &str, path: &str| {
        let entry = entry(address, path);
        entry.folder(kind).join("|")
    };
    for (kind, address, path, expected) in [
        (
            ServerKind::WebDav,
            "https://nas/dav",
            "/a/b\\c/d.kdbx",
            "a|b\\c",
        ),
        (ServerKind::WebDav, "https://nas/dav", "d.kdbx", ""),
        (ServerKind::Nextcloud, "nas/cloud", "a//b/", "a|b"),
        (ServerKind::Smb, "nas", "Share\\a/b.kdbx", "Share|a"),
        (ServerKind::Smb, "\\\\nas\\Share\\", "", "Share"),
        (
            ServerKind::Smb,
            "smb://nas/Share/a",
            "b/c.kdbx",
            "Share|a|b",
        ),
        (ServerKind::Smb, "nas", "", ""),
    ] {
        assert_eq!(folder(kind, address, path), expected, "{address} {path}");
    }
}

/// Also after the first list. Another attempt needs the user.
#[test]
fn a_refused_login_ends_the_way() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let setup = begin(
        ServerKind::WebDav,
        format!("{}/dav", dav.typed("http://")),
        USER,
    );
    let mut browser = setup.browse(&secret("wrong")).unwrap();
    for _ in 0..3 {
        let error = browser.begin(names(&["a"]), &JobControl::default());
        let error = error.unwrap_err();
        assert_eq!(error.code(), "target-sign-in-refused");
        assert!(ends_the_way(&error));
    }
    assert_eq!(dav.logins(), 1);
    assert_eq!(format!("{browser:?}"), "ServerBrowser { .. }");
}

/// The password does not go out before the user has agreed.
#[test]
fn without_consent_there_is_no_way() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let entry = entry(&format!("{}/dav", dav.typed("http://")), "");
    let mut setup = entry.read_server(ServerKind::WebDav).unwrap();
    assert_eq!(setup.look(&JobControl::default()).unwrap().len(), 1);
    let error = setup.browse(&secret(LOGIN)).unwrap_err();
    assert_eq!(error.code(), "target-unprotected");
    assert_eq!(dav.logins(), 0);
}

/// Somebody who may not see the folders can still name the file.
#[test]
fn a_server_that_shows_no_folders() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let control = JobControl::default();
    let mut setup = begin(
        ServerKind::WebDav,
        format!("{}/dav", dav.typed("http://")),
        USER,
    );
    let mut browser = setup.browse(&secret(LOGIN)).unwrap();
    dav.door().says = Some(Answer::new(403));
    let error = browser.begin(Vec::new(), &control).unwrap_err();
    assert_eq!(error.code(), "target-not-allowed");
    assert!(!ends_the_way(&error));
    dav.door().says = None;
    setup.choose_typed("New.kdbx", Expected::Nothing).unwrap();
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
}

/// Nextcloud and ownCloud have a folder for the user, and older servers another
/// one (NET-18).
#[test]
fn the_folder_of_a_user_is_the_top() {
    let home = Home::new();
    let (new, old) = ("/remote.php/dav/files/maria/", "/remote.php/webdav/");
    for (kind, root, is_there) in [
        (ServerKind::Nextcloud, new, true),
        (ServerKind::Nextcloud, old, false),
        (ServerKind::OwnCloud, new, true),
        (ServerKind::OwnCloud, old, true),
        (ServerKind::OwnCloud, "/other/", false),
    ] {
        let dav = serve(&home.family, None);
        fill(&dav);
        dav.door().root = root;
        let mut setup = begin(kind, dav.typed("http://"), USER);
        let mut browser = setup.browse(&secret(LOGIN)).unwrap();
        let first = browser.begin(names(&["Drive"]), &JobControl::default());
        if !is_there {
            assert_eq!(first.unwrap_err().code(), "setup-no-user-folder");
            continue;
        }
        let (path, folder) = first.unwrap();
        assert_eq!(
            (path, shown(&folder)),
            (names(&["Drive"]), names(&["Müsli & Co/"]))
        );
        setup
            .choose(&browser, &names(&["Drive"]), "New", Expected::Nothing)
            .unwrap();
        let control = JobControl::default();
        assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
        let place = setup.place().shown();
        assert!(place.ends_with(&format!("{root}Drive/New.kdbx")), "{place}");
    }
}

/// From the shares to the file. The way needs one login, and the file another one.
#[test]
fn the_shares_are_the_top() {
    let server = Server::new(SmbSettings::default());
    server.state().disk.put(&path("old.txt"), b"x");
    let control = JobControl::default();
    let mut setup = begin(ServerKind::Smb, server.host(), SMB_USER);
    let mut browser = setup.browse(&secret(SMB_LOGIN)).unwrap();
    let top = browser.list(&[], &control).unwrap();
    assert_eq!(shown(&top), [format!("{SHARE}/")]);
    // A share is needed for a file.
    assert!(!top.takes_files);
    let problem = refusal(setup.choose(&browser, &[], NAME, Expected::Nothing));
    assert_eq!(problem, (EntryField::Path, "setup-path"));
    let share = browser.list(&names(&[SHARE]), &control).unwrap();
    assert!(share.takes_files && shown(&share) == [format!("{FOLDER}/")]);
    assert_eq!(list(&mut browser, &[SHARE, FOLDER]).unwrap(), [""; 0]);
    assert_eq!(
        list(&mut browser, &[SHARE, "gone"]),
        Err("target-no-folder")
    );
    assert_eq!(server.state().visits.len(), 1);
    setup
        .choose(&browser, &names(&[SHARE, FOLDER]), NAME, Expected::Nothing)
        .unwrap();
    assert_eq!(setup.sign_in(&secret(SMB_LOGIN), &control), Ok(None));
    assert_eq!(server.state().visits.len(), 2);
    let place = setup.place().shown();
    assert!(
        place.ends_with(&format!("\\{SHARE}\\{FOLDER}\\{NAME}")),
        "{place}"
    );
}

/// The way can be given up at any moment, also while the server says nothing.
#[test]
fn a_cancelled_list_ends_the_way() {
    let home = Home::new();
    let dav = serve(&home.family, None);
    let setup = begin(
        ServerKind::WebDav,
        format!("{}/dav", dav.typed("http://")),
        USER,
    );
    let mut browser = setup.browse(&secret(LOGIN)).unwrap();
    let control = JobControl::default();
    control.cancel();
    let error = browser.list(&[], &control).unwrap_err();
    assert_eq!(error, SetupError::Server(TargetError::Cancelled));
    assert!(ends_the_way(&error));
    // The same browser can be used again.
    assert!(browser.list(&[], &JobControl::default()).is_ok());
}
