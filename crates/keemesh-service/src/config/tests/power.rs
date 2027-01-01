//! A loss of power at any moment (CFG-05).

use super::*;
use crate::storage::{Step, tests::power::Medium};

/// Three versions of the configuration that can be told apart.
fn versions() -> [Config; 3] {
    let with = |name| {
        let mut config = full();
        config.register(registered("/home/user/Other.kdbx", name));
        config
    };
    ["one", "two", "three"].map(with)
}

#[test]
fn a_loss_of_power_leaves_a_configuration() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    let versions = versions();
    store.save_job(&versions[0]).run().unwrap();
    let medium = Medium::new(&place.paths.config);
    for version in &versions[1..] {
        let job = store.save_job(version);
        job.run_with(&|step| medium.watch(step)).unwrap();
        medium.is_done();
    }
    let remains = medium.remains();
    assert!(remains.len() > 20, "{}", remains.len());
    for state in remains {
        state.put(&place.paths.config);
        let (_, found, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        let found = versions.iter().position(|version| *version == found);
        // What was written is there, and at most the next one before its time.
        let found = found.unwrap();
        assert!(found == state.done || found == state.done + 1, "{state:?}");
    }
}

/// The new file has its name already if only the last step has failed. That is no
/// reason to take it for safe the next time.
#[test]
fn a_second_try_makes_up_for_the_last_step() {
    let place = Place::new();
    let (mut store, _, _) = place.open();
    let [old, new, _] = versions();
    store.save_job(&old).run().unwrap();
    let medium = Medium::new(&place.paths.config);
    let seen = Cell::new(0);
    let fail = |step| {
        // The first one belongs to the backup.
        seen.set(seen.get() + usize::from(step == Step::FlushFolder));
        if seen.get() == 2 {
            medium.watch(Step::Look)?;
            return Err(io::ErrorKind::Other.into());
        }
        medium.watch(step)
    };
    store.save_job(&new).run_with(&fail).unwrap_err();
    assert_eq!(place.read(), new);
    let job = store.save_job(&new);
    job.run_with(&|step| medium.watch(step)).unwrap();
    medium.is_done();
    for state in medium.remains() {
        state.put(&place.paths.config);
        let (_, found, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        assert!(found == new || found == old && state.done == 0);
    }
}
