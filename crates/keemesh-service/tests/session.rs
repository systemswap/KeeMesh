//! Creating, changing, saving, locking and opening a database.

use keemesh_core::{crypto::NoControl, edit, kdbx::Confirmed, secret::SecretText};
use keemesh_service::{CreateJob, Credentials, SaveReport, Session};

fn credentials(password: &str) -> Credentials {
    Credentials {
        password: Some(SecretText::from(password.to_owned())),
        key_file: None,
    }
}

#[test]
fn a_new_database_keeps_an_entry() {
    let folder = std::env::temp_dir().join(format!("keemesh-session-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("example.kdbx");
    let job = CreateJob {
        path: path.clone(),
        name: "Example".into(),
        credentials: credentials("one two three"),
    };
    let mut session = Session::new(path);
    session.unlocked(job.run(&NoControl).unwrap());
    session
        .change(|database, now| {
            let mut version = edit::new_entry(database)?;
            version.set_field("Title", "Mail".into(), false);
            edit::add_entry(database, database.root.uuid, version, now)
        })
        .unwrap();
    assert!(session.lock().is_err());
    let saved = session.save_job().unwrap().unwrap().run().unwrap();
    assert_eq!(session.saved(saved), SaveReport::Done);
    session.lock().unwrap();
    assert!(session.database().is_none());

    let job = session.unlock_job(credentials("one two three"), Confirmed::nothing());
    session.unlocked(job.run(&NoControl).unwrap());
    let entries = &session.database().unwrap().root.entries;
    assert_eq!(entries[0].current.title(), "Mail");
    std::fs::remove_dir_all(folder).unwrap();
}
