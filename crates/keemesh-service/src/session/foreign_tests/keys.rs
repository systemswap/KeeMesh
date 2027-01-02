//! The file of the other program has another way to its key, or none that is proven.

use keemesh_core::crypto::{AesKdf, Argon2, Argon2Variant, Argon2Version, KdfParams};

use super::*;

/// A file whose key derivation costs so much that the user was asked. For the file
/// of the other program they are not asked once more.
#[test]
fn costs_that_were_agreed_to_hold_for_the_other_file() {
    let (folder, path, session) = example();
    drop(session);
    let set = |settings: &mut FileSettings| {
        // Quick because of the little memory.
        settings.kdf = KdfParams::Argon2(Argon2 {
            variant: Argon2Variant::D,
            version: Argon2Version::V13,
            salt: vec![0; 32],
            memory: 8 << 10,
            iterations: 200,
            parallelism: 1,
            secret_key: None,
            associated_data: None,
        });
    };
    save_with_other_settings(&path, PASSWORD, PASSWORD, set, |_, _| {});
    let mut session = Session::new(path.clone());
    let costs = session.cost_job().run().unwrap();
    assert!(!costs.is_empty());
    let confirmed = Confirmed::values(costs);
    let job = session.unlock_job(credentials(PASSWORD), confirmed.clone());
    assert!(session.unlocked(job.run(&NoControl).unwrap()));
    add(&mut session, "Own");
    save_all(&mut session);

    // Another program saves it, and the salt is a new one.
    let mut other = Session::new(path.clone());
    let job = other.unlock_job(credentials(PASSWORD), confirmed.clone());
    assert!(other.unlocked(job.run(&NoControl).unwrap()));
    add(&mut other, "Foreign");
    let content = &mut other.open.as_mut().unwrap().content;
    let key = credentials(PASSWORD).into_key(true).unwrap();
    let settings = Arc::make_mut(&mut content.settings);
    content.key = Arc::new(settings.renew_key(&key, &NoControl).unwrap());
    save_all(&mut other);

    add(&mut session, "More");
    assert_eq!(save_all(&mut session), [NEWS, SaveReport::Done]);
    assert_eq!(own_titles(&session), ["Foreign", "More", "Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// A database that can only be looked at takes nothing in.
#[test]
fn a_database_without_a_proven_header_stays_as_it_is() {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, crate::testing::UNPROVEN).unwrap();
    let mut session = Session::new(path);
    let unlocked = session.unlock_job(credentials(PASSWORD), Confirmed::nothing());
    assert!(session.unlocked(unlocked.run(&NoControl).unwrap()));
    assert!(session.is_read_only() && session.take_in_job().is_none());
}

/// A file with another key derivation opens with the same master key.
#[test]
fn another_key_derivation_is_no_other_key() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Own");
    let set = |settings: &mut FileSettings| {
        settings.kdf = KdfParams::Aes(AesKdf {
            salt: [0; 32],
            rounds: 3,
        });
    };
    save_with_other_settings(&path, PASSWORD, PASSWORD, set, adding("Foreign"));
    save_all(&mut session);
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
}
