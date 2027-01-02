//! What cannot be merged gets a file of its own, and the user learns its name.

use super::*;

/// Only what cannot be merged gets a file of its own, and both files stay.
#[test]
fn what_cannot_be_merged_stays_beside() {
    type Replace = fn(&Path);
    let files: [(&str, Replace); 4] = [
        ("another key", |path| {
            save_with_other_settings(path, PASSWORD, "another one", |_| {}, |_, _| {});
        }),
        ("another database", |path| {
            fs::remove_file(path).unwrap();
            create(path);
            add_outside(path, "Foreign");
        }),
        ("no database", |path| fs::write(path, "a text").unwrap()),
        ("damaged", |path| {
            add_outside(path, "Foreign");
            let data = fs::read(path).unwrap();
            fs::write(path, &data[..data.len() - 1]).unwrap();
        }),
    ];
    for (name, replace) in files {
        let (folder, path, mut session) = example();
        add(&mut session, "Own");
        replace(&path);
        let foreign = fs::read(&path).unwrap();
        // The look at the file says the same, and does nothing.
        let looked = session.take_in_job().unwrap().run();
        assert_eq!(looked.unwrap_err(), Error::Changed, "{name}");
        assert_eq!(folder.names(), ["example.kdbx"], "{name}");

        let beside = folder.path().join("example (KeeMesh 1).kdbx");
        let report = SaveReport::SavedBeside(beside.clone());
        assert_eq!(save_all(&mut session), [report], "{name}");
        assert_eq!(fs::read(&path).unwrap(), foreign, "{name}");
        assert_eq!(titles_in(&beside), ["Own"], "{name}");
        // The session knows both, also when it is locked, and goes on with its own.
        add(&mut session, "More");
        assert_eq!(save_all(&mut session), [SaveReport::Done], "{name}");
        assert_eq!(titles_in(&beside), ["Own", "More"], "{name}");
        session.lock().unwrap();
        assert_eq!(session.path(), beside);
        assert_eq!(session.original_path(), Some(&*path));
        assert!(session.unlocked(unlock(&session)));
        assert_eq!(folder.names().len(), 2, "{name}");
    }
}

/// The job that has written beside fails at its last step. The next one has
/// nothing to do any more, but the user has to know of the second file.
#[test]
fn a_second_file_is_reported_after_an_error() {
    let (folder, path, mut session) = example();
    fs::write(&path, "a text").unwrap();
    add(&mut session, "Own");
    let fail = |step| match step {
        Step::FlushFolder => Err(io::Error::from(io::ErrorKind::Other)),
        _ => Ok(()),
    };
    job(&session).run_with(&fail).unwrap_err();
    let beside = folder.path().join("example (KeeMesh 1).kdbx");
    assert_eq!(save(&mut session), SaveReport::SavedBeside(beside.clone()));
    assert_eq!(session.path(), beside);
    assert_eq!(folder.names().len(), 2);
}

/// The result of an older job that comes late does not bring back an older
/// name.
#[test]
fn the_newest_job_names_the_file() {
    let (folder, path, mut session) = example();
    fs::write(&path, "a text").unwrap();
    add(&mut session, "First");
    let first = job(&session).run().unwrap();
    add(&mut session, "Second");
    let one = folder.path().join("example (KeeMesh 1).kdbx");
    fs::write(&one, "another text").unwrap();
    let second = job(&session).run().unwrap();
    let two = folder.path().join("example (KeeMesh 2).kdbx");
    assert_eq!(session.saved(second), SaveReport::SavedBeside(two.clone()));
    session.saved(first);
    assert_eq!(session.path(), two);
    assert_eq!(titles_in(&two), ["First", "Second"]);
}

/// Locking and closing come to an end, whatever another program does.
#[test]
fn a_program_that_never_stops_gets_a_file_beside_it() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    let number = Cell::new(0);
    let mut reports = Vec::new();
    while !session.is_saved() {
        number.set(number.get() + 1);
        add_outside(&path, &format!("Foreign {}", number.get()));
        // A look is no save, and does not bring the end closer.
        take_in(&mut session);
        add_outside(&path, &format!("Later {}", number.get()));
        reports.push(save(&mut session));
    }
    let times = usize::try_from(MERGES).unwrap();
    assert_eq!(reports.len(), times + 1);
    assert!(reports[..times].iter().all(|report| *report == NEWS));
    let beside = folder.path().join("example (KeeMesh 1).kdbx");
    assert_eq!(reports[times], SaveReport::SavedBeside(beside.clone()));
    // Each of them has everything that is its own.
    assert_eq!(titles_in(&path).len(), 2 * times + 2);
    assert!(titles_in(&beside).contains(&"Own".to_owned()));
    // The next one counts anew.
    add(&mut session, "More");
    add_outside(&beside, "Last");
    assert_eq!(save_all(&mut session), [NEWS, SaveReport::Done]);
}

/// Only saves that come to nothing one after the other count. Here the other program has
/// the changes of the user each time, so that nothing is left to save.
#[test]
fn a_file_that_has_everything_ends_the_row() {
    let (folder, path, mut session) = example();
    let other = TestFolder::new();
    for number in 0..MERGES + 3 {
        add(&mut session, &format!("Own {number}"));
        let copy = other.path().join(number.to_string());
        session.copy_job(copy.clone()).unwrap().run().unwrap();
        fs::copy(&copy, &path).unwrap();
        add_outside(&path, &format!("Foreign {number}"));
        assert_eq!(save_all(&mut session), [NEWS], "{number}");
    }
    assert_eq!(folder.names(), ["example.kdbx"]);
    assert_eq!(sorted_titles_in(&path), own_titles(&session));
}
