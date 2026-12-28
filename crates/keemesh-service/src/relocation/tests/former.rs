//! Whenever the program ends and whatever happens until the user is asked: only the
//! file that was copied is offered for deletion, and none is forgotten.

use keemesh_platform::testing::FolderTrash;

use super::*;
use crate::{Removal, Removed};

impl Place {
    /// The configuration that the next start of the program finds.
    fn found_again(&self) -> Config {
        ConfigStore::open(&self.paths).1
    }

    /// What there is to decide after the next start, for each former file.
    fn undecided(&self) -> Vec<(PathBuf, FormerState)> {
        let config = self.found_again();
        let formers = config.formers(self.session.path());
        let look = |former: Former| {
            let state = former.look_job(&config).run();
            (former.path, state)
        };
        formers.into_iter().map(look).collect()
    }

    /// The same for the only one.
    #[track_caller]
    fn only_undecided(&self) -> FormerState {
        let mut found = self.undecided();
        assert_eq!(found.len(), 1);
        let (path, state) = found.remove(0);
        assert_eq!(path, self.from);
        state
    }

    /// The database moves again.
    fn move_on(&mut self, to: &Path) -> Former {
        self.from.clone_from(&self.to);
        to.clone_into(&mut self.to);
        self.relocate()
    }
}

fn is_shared(state: FormerState) -> bool {
    match state {
        FormerState::Undecided {
            file: Some(_),
            is_shared,
        } => is_shared,
        state => panic!("{state:?}"),
    }
}

#[test]
fn the_former_file_goes_only_with_the_content_that_was_copied() {
    let mut place = Place::new();
    let trash = TestFolder::new();
    let bin = FolderTrash::new(trash.path().to_owned());
    let former = place.relocate();
    // The new file has changes already. They say nothing about the former one.
    add(&mut place.session, "Bank");
    save(&mut place.session);
    let Removal::File(file) = former.removal_job().run().unwrap() else {
        panic!("it is no link");
    };
    let mut other = open(&place.from);
    add(&mut other, "From outside");
    save(&mut other);
    let result = former.trash_job(file).unwrap().run(&bin);
    assert_eq!(result.unwrap_err(), Error::Changed);
    assert_eq!(former.removal_job().run().unwrap_err(), Error::Changed);
    assert_eq!(titles_in(&place.from), ["Mail", "From outside"]);
    assert_eq!(trash.names(), [""; 0]);

    let mut place = Place::new();
    let former = place.relocate();
    let Removal::File(file) = former.removal_job().run().unwrap() else {
        panic!("it is no link");
    };
    let result = former.trash_job(file).unwrap().run(&bin).unwrap();
    assert!(matches!(result, Removed::InTrash));
    assert_eq!(place.names("old"), [""; 0]);
    assert_eq!(place.after_a_restart(), ["Mail"]);
}

#[test]
fn a_file_that_others_may_use_is_noticed() {
    let mut place = Place::new();
    place.relocate();
    assert!(!is_shared(place.only_undecided()));
    // It is found out anew each time: the folder becomes one of a sync program.
    fs::write(place.folder.path().join("old").join(".stfolder"), b"").unwrap();
    assert!(is_shared(place.only_undecided()));
    fs::remove_file(place.folder.path().join("old").join(".stfolder")).unwrap();
    // It becomes the target of another database.
    let work = place.folder.path().join("Work.kdbx");
    let from = TargetPlace::LocalPath(place.from.clone());
    place.config.register(registered(&work));
    place.config.add_target(&work, from).unwrap();
    place.store.save_job(&place.config).run().unwrap();
    assert!(is_shared(place.only_undecided()));
}

#[test]
fn the_new_place_and_the_former_file_are_written_together() {
    let mut place = Place::new();
    let done = place.run().unwrap();
    let former = place.session.relocated(done).unwrap();
    assert!(place.found_again().formers(&place.from).is_empty());
    place.config.relocated(&former);
    // One job, and the program ends at once.
    place.store.save_job(&place.config).run().unwrap();
    drop(former);
    assert_eq!(place.found_again().databases[0].path, place.to);
    assert!(!is_shared(place.only_undecided()));
}

#[test]
fn a_file_that_is_gone_is_settled() {
    let mut place = Place::new();
    place.relocate();
    fs::remove_file(&place.from).unwrap();
    assert!(matches!(place.only_undecided(), FormerState::Settled));
}

#[test]
fn a_file_with_another_content_is_not_offered() {
    let mut place = Place::new();
    place.relocate();
    let mut other = open(&place.from);
    add(&mut other, "From outside");
    save(&mut other);
    assert!(matches!(place.only_undecided(), FormerState::Changed));
    fs::write(&place.from, b"something else").unwrap();
    assert!(matches!(place.only_undecided(), FormerState::Changed));
}

#[test]
fn a_file_that_another_database_uses_is_not_offered() {
    let mut place = Place::new();
    place.relocate();
    place.config.register(registered(&place.from));
    place.store.save_job(&place.config).run().unwrap();
    assert!(matches!(place.only_undecided(), FormerState::InUse));
}

#[cfg(unix)]
#[test]
fn a_link_is_not_to_be_deleted() {
    let mut place = Place::new();
    place.relocate();
    let real = place.folder.path().join("Real.kdbx");
    fs::rename(&place.from, &real).unwrap();
    std::os::unix::fs::symlink(&real, &place.from).unwrap();
    let state = place.only_undecided();
    assert!(matches!(state, FormerState::Undecided { file: None, .. }));
}

#[test]
fn no_former_file_is_forgotten_when_the_database_moves_again() {
    let mut place = Place::new();
    let first = place.from.clone();
    place.relocate();
    let second = place.to.clone();
    let third = place.folder.path().join("Family.kdbx");
    add(&mut place.session, "Bank");
    save(&mut place.session);
    let former = place.move_on(&third);
    let found = place.undecided();
    assert_eq!(found.len(), 2);
    for ((path, state), expected) in found.into_iter().zip([&first, &second]) {
        assert_eq!(path, *expected);
        // Each one with the content that it had.
        assert!(!is_shared(state));
    }
    // An answer is about one of them.
    place.config.forget_former(&former);
    place.store.save_job(&place.config).run().unwrap();
    let left = place.found_again().formers(&third);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path(), first);
}

#[test]
fn a_file_that_is_used_again_is_no_former_one() {
    let mut place = Place::new();
    let old = place.from.clone();
    place.relocate();
    // The user has put it away and moves the database back.
    fs::remove_file(&old).unwrap();
    place.move_on(&old);
    let found = place.undecided();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, place.folder.path().join("new/Family.kdbx"));
    assert_eq!(place.session.path(), old);
}

/// The content is the one that was copied, so only the place tells that it is the
/// file in use.
#[cfg(unix)]
#[test]
fn the_present_file_is_no_former_one_over_a_link_either() {
    let mut place = Place::new();
    place.relocate();
    // The old folder is a link to the new one now.
    let old = place.folder.path().join("old");
    fs::remove_dir_all(&old).unwrap();
    std::os::unix::fs::symlink(place.folder.path().join("new"), &old).unwrap();
    assert_eq!(fs::read(&place.from).unwrap(), fs::read(&place.to).unwrap());
    assert!(matches!(place.only_undecided(), FormerState::Settled));
}

#[test]
fn a_former_file_that_becomes_the_central_file_is_decided() {
    let mut place = Place::new();
    place.relocate();
    let from = TargetPlace::LocalPath(place.from.clone());
    place.config.add_target(&place.to, from).unwrap();
    assert!(place.config.formers(&place.to).is_empty());
}

#[test]
fn a_database_that_takes_the_place_of_another_does_not_ask_about_its_files() {
    // They can be all that is left of the other one.
    let mut place = Place::new();
    place.relocate();
    let third = place.folder.path().join("Work.kdbx");
    place.config.register(registered(&third));
    fs::remove_file(&place.to).unwrap();
    place.config.relocate(&third, &place.to);
    assert!(place.config.formers(&place.to).is_empty());
}
