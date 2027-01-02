//! What a sync does if another program has changed the working copy (DB-09).

use keemesh_sync::fingerprint::Checksum;

use super::*;
use crate::storage::OnMedium;

fn known(stored: &StoredFile) -> Option<Vec<u8>> {
    match stored.on_medium(LIMIT).unwrap() {
        OnMedium::Known(content) => Some(content),
        _ => None,
    }
}

fn replacements(stored: &StoredFile) -> Vec<(Checksum, Checksum)> {
    let noted = stored.journal().replacements();
    noted.iter().map(|it| (it.before, it.after)).collect()
}

#[test]
fn a_foreign_file_is_replaced_only_after_it_was_accepted() {
    let (folder, path, mut stored) = example();
    assert_eq!(known(&stored).unwrap(), OLD);
    fs::write(&path, FOREIGN).unwrap();
    let OnMedium::Foreign(content) = stored.on_medium(LIMIT).unwrap() else {
        panic!("it is not the known one");
    };
    assert_eq!(content, FOREIGN);
    assert_eq!(stored.write_if_known(b"new", &no_watch).unwrap(), None);
    assert_eq!(fs::read(&path).unwrap(), FOREIGN);
    assert_eq!(folder.names(), [NAME]);
    assert_eq!(replacements(&stored), []);

    let foreign = Checksum::of(FOREIGN);
    assert!(!stored.accept(&folder.path().join("other"), foreign, false));
    assert_eq!(known(&stored), None);
    assert!(stored.accept(&path, foreign, false));
    let written = stored.write_if_known(b"new", &no_watch).unwrap();
    assert_eq!(written, Some(Written::Replaced));
    assert_eq!(known(&stored).unwrap(), b"new");
    // The old content is not in this chain.
    assert_eq!(replacements(&stored), [(foreign, Checksum::of(b"new"))]);
}

#[test]
fn a_missing_file_is_not_a_foreign_one() {
    let (folder, path, mut stored) = example();
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        stored.on_medium(LIMIT).unwrap(),
        OnMedium::Missing
    ));
    let written = stored.write_if_known(b"new", &no_watch).unwrap();
    assert_eq!(written, Some(Written::Recreated));
    assert_eq!(replacements(&stored), []);
    assert_eq!(stored.journal().present(), Checksum::of(b"new"));
    fs::remove_dir_all(folder.path()).unwrap();
    let error = stored.on_medium(LIMIT).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    fs::create_dir(folder.path()).unwrap();
}

/// Some programs save in this way.
#[test]
fn a_file_that_comes_back_at_once_is_not_missing() {
    let (_folder, path, stored) = example();
    fs::remove_file(&path).unwrap();
    let complete = || fs::write(&path, FOREIGN).unwrap();
    let found = stored.on_medium_after(LIMIT, complete).unwrap();
    assert!(matches!(found, OnMedium::Foreign(_)));
}

/// The checksum of the working copy is what the next sync sends or finds. Every
/// way to write it has to end in the journal.
#[test]
fn every_write_ends_in_the_journal() {
    let (folder, path, mut stored) = example();
    let [old, one, two, three] = [OLD, b"1", b"2", b"3"].map(Checksum::of);
    stored.write(b"1", &no_watch).unwrap();
    stored.write_if_known(b"2", &no_watch).unwrap();
    assert_eq!(replacements(&stored), [(old, one), (one, two)]);
    // Here the new content does not take the place of the other one.
    fs::write(&path, FOREIGN).unwrap();
    let written = stored.write(b"3", &no_watch).unwrap();
    assert_eq!(written, Written::Beside(folder.path().join(BESIDE)));
    assert_eq!(replacements(&stored).len(), 2);
    assert_eq!(stored.journal().present(), three);
}

/// The file has the new name then, whatever the last step says.
#[test]
fn a_replacement_counts_from_the_renaming_on() {
    for (number, step) in STEPS.into_iter().enumerate() {
        let (_folder, path, mut stored) = example();
        let watch = at(number, || Err(io::ErrorKind::Other.into()));
        stored.write(&new_content(), &watch).unwrap_err();
        let on_medium = Checksum::of(&fs::read(&path).unwrap());
        assert_eq!(stored.journal().present(), on_medium, "{step:?}");
        let expected = usize::from(step == Step::FlushFolder);
        assert_eq!(replacements(&stored).len(), expected, "{step:?}");
    }
}
