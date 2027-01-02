//! Something else than usual is where the files of the configuration are (CFG-04, CFG-05).

use std::{os::unix::fs::PermissionsExt, process::Command};

use super::*;

fn pipe(path: &Path) {
    let done = Command::new("mkfifo").arg(path).status().unwrap();
    assert!(done.success());
}

fn written(config: &mut Config) {
    config.register(registered("/example/one.kdbx", "One"));
}

/// Nobody ever writes into it, so whoever reads it waits for ever.
#[test]
fn a_pipe_in_the_place_of_a_file_stops_nothing() {
    for name in ["config.json", "config.json.bak"] {
        let place = Place::new();
        fs::create_dir(&place.paths.config).unwrap();
        pipe(&place.file(name));
        let (mut store, mut config, notice) = place.open();
        assert!(
            matches!(notice, ConfigNotice::Unreadable(_)),
            "{name}: {notice:?}"
        );
        written(&mut config);
        let result = store.save_job(&config).run();
        assert!(matches!(result, Err(Error::Write(_))), "{name}: {result:?}");
        assert_eq!(place.names(), [name]);
    }
}

/// The lock protects what another program writes at the same moment. Without it the
/// changes of the user are written all the same.
#[test]
fn without_a_lock_the_configuration_is_written_as_well() {
    type Prepare = fn(&Path);
    let ways: [(&str, Prepare); 4] = [
        ("a folder", |path| fs::create_dir(path).unwrap()),
        ("a pipe", pipe),
        ("a file that cannot be written", |path| {
            fs::write(path, "").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o400)).unwrap();
        }),
        ("a link to nowhere", |path| {
            std::os::unix::fs::symlink("/nowhere/at/all", path).unwrap();
        }),
    ];
    for (name, prepare) in ways {
        let place = Place::new();
        fs::create_dir(&place.paths.config).unwrap();
        prepare(&place.file("config.lock"));
        let (mut store, mut config, _) = place.open();
        written(&mut config);
        store.save_job(&config).run().expect(name);
        assert_eq!(place.read().databases.len(), 1, "{name}");
    }
}

/// While the program runs, the file becomes something that nobody can use. What this one
/// knows is written, and the other file is kept.
#[test]
fn what_makes_no_sense_is_put_aside_while_the_program_runs() {
    let huge = vec![b' '; (16 << 20) + 10];
    let half = br#"{"schema": 1, "databases": [{"working_copy""#.to_vec();
    for content in [Vec::new(), half, huge, b"[]".to_vec(), b"{}".to_vec()] {
        let place = Place::new();
        let (mut store, mut config, _) = place.open();
        written(&mut config);
        store.save_job(&config).run().unwrap();
        fs::write(place.file("config.json"), &content).unwrap();
        config.settings.theme = Theme::Dark;
        store.save_job(&config).run().unwrap();
        let found = place.read();
        assert_eq!(
            (found.databases.len(), found.settings.theme),
            (1, Theme::Dark)
        );
        let mut names = place.names();
        names.retain(|name| name.contains("damaged"));
        let [kept] = &*names else {
            panic!("{:?}", place.names());
        };
        assert!(fs::read(place.file(kept)).unwrap() == content);
    }
}
