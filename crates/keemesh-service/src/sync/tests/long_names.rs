//! The longest names that a new database can have (DB-11). Every file that is
//! written beside one for a moment has to fit into the same limit.

use super::*;
use crate::{
    LoadJob, LookAtCentralJob, SaveReport,
    config::{ConfigStore, Registered},
    file_name,
};

fn longest(letter: &str) -> String {
    let count = 250 / letter.len();
    let rest = "x".repeat(250 - count * letter.len());
    let name = format!("{}{rest}.kdbx", letter.repeat(count));
    assert_eq!(name.len(), 255);
    assert_eq!(file_name::check(Path::new(&name)), Ok(()));
    name
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.collect()
}

#[test]
fn everything_works_with_the_longest_names() {
    for letter in ["a", "\u{E4}", "\u{1F511}"] {
        let family = Family::new();
        let name = longest(letter);
        let folder = |name: &str| {
            let folder = family.folder.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        };
        let (here, shared, new) = (folder("here"), folder("shared"), folder("new"));
        let paths = keemesh_platform::AppPaths {
            config: folder("config"),
            data: folder("data"),
            documents: None,
        };
        let path = here.join(&name);
        create(&path);
        let (mut store, mut config, _) = ConfigStore::open(&paths);
        config.register(Registered {
            name: "Example".to_owned(),
            path: path.clone(),
            key_file: None,
        });
        let mut device = Device::new(path.clone(), config, Some(Arc::clone(&family.clock)));
        let central = shared.join(&name);
        device.add_target(&central);
        device.unlock();

        // The working copy and the central file are written, and written again.
        for title in ["one", "two"] {
            device.enter(title);
            device.sync_well();
        }
        assert_eq!(sorted_titles_in(&central), ["one", "two"]);
        assert_eq!(names_in(&here), [&*name]);
        assert_eq!(names_in(&shared), [&*name]);

        // A damaged central file is kept under another name.
        fs::write(&central, b"nothing that anybody could read as a database").unwrap();
        device.agreed.replace_unreadable = true;
        device.sync_well();
        assert_eq!(sorted_titles_in(&central), ["one", "two"]);
        assert_eq!(names_in(&shared).len(), 2);

        let other = folder("other").join(&name);
        device
            .session
            .copy_job(other.clone())
            .unwrap()
            .run()
            .unwrap();
        assert_eq!(sorted_titles_in(&other), ["one", "two"]);
        let rescued = device.session.rescue_job(&paths).unwrap().run().unwrap();
        assert_eq!(sorted_titles_in(rescued.path()), ["one", "two"]);

        // Another device loads the central file, also with a name that is taken.
        for count in 1..=2 {
            let data = folder("loaded");
            let look = LookAtCentralJob {
                central: central.clone(),
                folder: data.clone(),
            };
            let load = LoadJob {
                central: crate::Central::File(central.clone()),
                working_copy: look.run().unwrap(),
            };
            load.run_in(&paths).unwrap();
            let names = names_in(&data);
            assert_eq!(names.len(), count);
            for name in names {
                assert_eq!(file_name::check(Path::new(&name)), Ok(()));
            }
        }

        // The database moves.
        let to = new.join(&name);
        let job = device.session.relocate_job(to.clone(), &device.config);
        let done = job.unwrap().unwrap().run_in(&paths).unwrap();
        let former = device.session.relocated(done).unwrap();
        device.config.relocated(&former);
        store.save_job(&device.config).run().unwrap();
        assert_eq!(names_in(&new), [&*name]);

        // Another program locks the file with another key, and the changes go beside it.
        device.path.clone_from(&to);
        let other = "another one";
        save_with_other_settings(&to, PASSWORD, other, |_| {}, adding("other"));
        add(&mut device.session, "three");
        let saved = device.session.save_job().unwrap().unwrap().run().unwrap();
        let SaveReport::SavedBeside(beside) = device.session.saved(saved) else {
            panic!("the other state is not overwritten");
        };
        assert_eq!(sorted_titles_in(&beside), ["one", "three", "two"]);
        let mut foreign = Session::new(to.clone());
        assert!(foreign.unlocked(unlock_with(&foreign, other)));
        assert_eq!(titles(foreign.database().unwrap()).len(), 3);
    }
}

/// The limit is not lower than it has to be.
#[test]
fn a_longer_name_is_refused_by_the_file_system_as_well() {
    let folder = TestFolder::new();
    let name = format!("a{}", longest("a"));
    let path = folder.path().join(&name);
    assert_eq!(
        file_name::check(&path),
        Err(file_name::NameProblem::TooLong)
    );
    assert!(fs::write(&path, "").is_err());
}
