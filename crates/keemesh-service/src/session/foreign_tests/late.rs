//! The result of a job comes when the file has gone on already.

use super::*;

/// A save has merged and replaced the file since the look has read it. What is on the medium
/// stays the known file: it does not count as one of another program.
#[test]
fn a_look_that_ends_late_does_not_bring_back_the_file_it_has_read() {
    let (folder, path, mut session) = example();
    add(&mut session, "Own");
    add_outside(&path, "Foreign");
    let late = session.take_in_job().unwrap().run().unwrap().unwrap();
    assert_eq!(save_all(&mut session), [NEWS, SaveReport::Done]);
    assert_eq!(session.saved(late), NO_NEWS);
    let look = session.look_job().unwrap();
    assert_eq!(look.run().unwrap(), FileState::Unchanged);
    // It is known that the file which was read lacks something. At most one more save
    // follows, and it finds nothing to merge.
    assert!(
        save_all(&mut session)
            .iter()
            .all(|it| *it == SaveReport::Done)
    );
    assert_eq!(sorted_titles_in(&path), ["Foreign", "Own"]);
    assert_eq!(folder.names(), ["example.kdbx"]);
}
