//! A loss of power at any moment until the former file is gone (DB-07).

use keemesh_platform::testing::FolderTrash;

use super::*;
use crate::{Removal, storage::tests::power::Medium};

#[test]
fn a_loss_of_power_leaves_the_database_and_its_place() {
    let mut place = Place::new();
    let root = place.folder.path().to_owned();
    let medium = Medium::new(&root);
    let watch = |step| medium.watch(step);

    let done = place.job().run_with(&place.paths, &watch).unwrap();
    let former = place.session.relocated(done).unwrap();
    place.config.relocated(&former);
    let job = place.store.save_job(&place.config);
    job.run_with(&watch).unwrap();
    medium.is_done();

    add(&mut place.session, "Bank");
    let job = place.session.save_job().unwrap().unwrap();
    let saved = job.run_with(&watch).unwrap();
    place.session.saved(saved);
    medium.is_done();

    let Removal::File(file) = former.removal_job().run().unwrap() else {
        panic!("it is no link");
    };
    let trash = TestFolder::new();
    let bin = FolderTrash::new(trash.path().to_owned());
    let gone = former.trash_job(file).unwrap().run(&bin).unwrap();
    assert!(matches!(gone, crate::Removed::InTrash));
    medium.is_done();

    let remains = medium.remains();
    assert!(remains.len() > 20, "{}", remains.len());
    for state in remains {
        state.put(&root);
        let found = place.after_a_restart();
        let is_saved = found == ["Mail", "Bank"];
        assert!(is_saved || found == ["Mail"] && state.done < 2, "{found:?}");
    }
}
