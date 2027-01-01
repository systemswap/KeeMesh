//! What every call does, and what it says if that is not possible.

use std::time::{Duration, SystemTime};

use keemesh_platform::files::{FileStamp, Medium};
use keemesh_sync::target::{Folder, Look, Moment, SETTLED_AFTER, TargetError, Version};

use super::*;

#[test]
fn a_new_file_appears_and_is_replaced() {
    let example = Example::empty();
    let control = &example.control;
    let mut target = example.target();
    assert_eq!(target.name(), NAME);
    assert!(target.look(Place::Database, control).unwrap().is_none());
    for (content, existing) in [(OLD, Existing::Keep), (NEW, Existing::Replace)] {
        example.send(&mut target, content, existing).unwrap();
        let look = target.look(Place::Database, control).unwrap().unwrap();
        assert_eq!(look.attributes.size, u64::try_from(content.len()).ok());
        let loaded = target.load(Place::Database, LIMIT, control).unwrap();
        assert_eq!(loaded, content);
        assert_eq!(example.names(), [NAME]);
    }
    assert!(!target.capabilities().checks_versions);
    assert!(target.capabilities().is_writable);
    assert!(!target.is_working_copy());
}

#[test]
fn a_write_never_replaces_a_file() {
    let example = Example::new();
    let control = &example.control;
    let mut target = example.target();
    let version = Version {
        value: "1".into(),
        is_weak: false,
    };
    for (place, condition, expected) in [
        (Place::Database, Condition::IfMissing, TargetError::Changed),
        (
            Place::Beside(NAME),
            Condition::IfMissing,
            TargetError::Changed,
        ),
        // A folder checks no versions, and nothing beside the database is ever
        // overwritten.
        (
            Place::Database,
            Condition::IfVersion(&version),
            TargetError::Refused,
        ),
        (
            Place::Beside(NAME),
            Condition::OverwriteUnseen,
            TargetError::Refused,
        ),
    ] {
        let result = target.write(place, NEW, condition, control);
        assert_eq!(result, Err(expected), "{condition:?}");
        assert_eq!(fs::read(example.path(NAME)).unwrap(), OLD);
        assert_eq!(example.names(), [NAME]);
    }
}

/// For a folder in which files cannot be renamed (SYNC-26b).
#[test]
fn a_file_is_overwritten_only_on_demand() {
    let example = Example::new();
    let control = &example.control;
    let mut target = example.target();
    let mut overwrite = |content: &[u8]| {
        target.write(
            Place::Database,
            content,
            Condition::OverwriteUnseen,
            control,
        )
    };
    // Longer, shorter and empty: nothing of the old content stays.
    for content in [NEW, b"short", b""] {
        overwrite(content).unwrap();
        assert_eq!(fs::read(example.path(NAME)).unwrap(), content);
    }
    fs::remove_file(example.path(NAME)).unwrap();
    assert_eq!(overwrite(NEW), Err(TargetError::Missing));
    assert_eq!(example.names(), [""; 0]);
}

#[test]
fn a_renaming_keeps_a_file_if_it_has_to() {
    let example = Example::new();
    let control = &example.control;
    let mut target = example.target();
    fs::write(example.path("new"), NEW).unwrap();
    let mut rename = |from, to, existing| {
        target.rename(Place::Beside(from), Place::Beside(to), existing, control)
    };
    assert_eq!(
        rename("new", NAME, Existing::Keep),
        Err(TargetError::Changed)
    );
    assert_eq!(fs::read(example.path(NAME)).unwrap(), OLD);
    assert_eq!(fs::read(example.path("new")).unwrap(), NEW);
    for existing in [Existing::Keep, Existing::Replace] {
        let result = rename("missing", NAME, existing);
        assert_eq!(result, Err(TargetError::Missing));
        assert_eq!(fs::read(example.path(NAME)).unwrap(), OLD);
    }
    rename("new", NAME, Existing::Replace).unwrap();
    assert_eq!(fs::read(example.path(NAME)).unwrap(), NEW);
    assert_eq!(example.names(), [NAME]);
}

#[test]
fn only_files_beside_the_database_are_deleted() {
    let example = Example::new();
    let control = &example.control;
    let mut target = example.target();
    fs::write(example.path("other"), NEW).unwrap();
    target.delete(Place::Beside("other"), control).unwrap();
    assert_eq!(example.names(), [NAME]);
    let missing = target.delete(Place::Beside("other"), control);
    assert_eq!(missing, Err(TargetError::Missing));
    let database = target.delete(Place::Database, control);
    assert_eq!(database, Err(TargetError::Refused));
    assert_eq!(example.names(), [NAME]);
}

/// A name that comes from a list or from anywhere else never leads out of the
/// folder.
#[test]
fn a_name_stays_in_the_folder() {
    let example = Example::new();
    let control = &example.control;
    let mut target = example.target();
    let outside = example.folder.path().join("outside");
    fs::write(&outside, OLD).unwrap();
    fs::create_dir(example.path("sub")).unwrap();
    let absolute = outside.to_str().unwrap();
    for name in [
        "../outside",
        absolute,
        "sub/new",
        "..",
        ".",
        "",
        "sub/",
        "sub/.",
    ] {
        let place = Place::Beside(name);
        let refused = Some(TargetError::Refused);
        assert_eq!(target.look(place, control).err(), refused, "{name}");
        assert_eq!(target.load(place, LIMIT, control).err(), refused);
        let written = target.write(place, NEW, Condition::IfMissing, control);
        assert_eq!(written.err(), refused);
        let renamed = target.rename(place, Place::Beside("a"), Existing::Replace, control);
        assert_eq!(renamed.err(), refused);
        assert_eq!(target.delete(place, control).err(), refused);
    }
    assert_eq!(fs::read(outside).unwrap(), OLD);
    assert_eq!(example.names(), [NAME, "sub"]);
}

#[test]
fn a_list_has_all_files_and_folders() {
    let example = Example::new();
    fs::create_dir(example.path("sub")).unwrap();
    fs::write(example.path("empty"), "").unwrap();
    let mut target = example.target();
    let mut listing = target.list(Folder::OfDatabase, &example.control).unwrap();
    assert!(listing.clock.is_some());
    listing
        .items
        .sort_by(|one, other| one.name.cmp(&other.name));
    let items = listing.items.iter();
    let items: Vec<_> = items.map(|item| (&*item.name, item.is_folder)).collect();
    assert_eq!(items, [(NAME, false), ("empty", false), ("sub", true)]);
    let first = &listing.items[0];
    let metadata = fs::metadata(example.path(NAME)).unwrap();
    assert_eq!(first.size, Some(metadata.len()));
    assert_eq!(first.modified, metadata.modified().ok().map(Moment::from));
}

/// Everything that tells one state of a file from another one is there.
#[test]
fn the_attributes_are_those_of_the_system() {
    let example = Example::new();
    let mut target = example.target();
    let before = Moment::from(SystemTime::now());
    let look = target.look(Place::Database, &example.control);
    let look = look.unwrap().unwrap();
    let after = Moment::from(SystemTime::now());
    let metadata = fs::metadata(example.path(NAME)).unwrap();
    let found = &look.attributes;
    assert_eq!(found.size, Some(metadata.len()));
    assert_eq!(found.modified, metadata.modified().ok().map(Moment::from));
    let stamp = FileStamp::at(&example.path(NAME)).unwrap();
    assert!(found.changed.is_some() && found.id.is_some());
    assert_eq!(found.changed, stamp.changed().map(Moment::from));
    assert_eq!(found.id, stamp.number());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let changed = found.changed.unwrap();
        assert_eq!(changed.seconds(), metadata.ctime());
        assert_eq!(i64::from(changed.nanoseconds()), metadata.ctime_nsec());
        assert_eq!(found.id, Some(metadata.ino().into()));
    }
    assert!(found.version.is_none());
    // The folder for tests lies on this device.
    let clock = look.clock.unwrap();
    assert!(before <= clock && clock <= after);
}

/// How a file looks if its folder belongs to this medium.
fn look_at(target: &mut LocalPath, medium: Medium, control: &JobControl) -> Look {
    let set = target.worker.call(control, false, move |direct, _| {
        direct.set_medium(medium);
        Ok(())
    });
    set.unwrap();
    target.look(Place::Database, control).unwrap().unwrap()
}

/// No call asks a server for its time, but a new file gets it.
#[test]
fn a_server_tells_its_time_with_a_new_file() {
    let example = Example::new();
    let mut target = example.target();
    let server = Medium::Server;
    let folder = || fs::metadata(example.path("")).unwrap().modified().unwrap();
    // The clock of a file system moves in steps, under Windows of up to 16 milliseconds.
    // What happens within one of them has the same time.
    let next_step = || std::thread::sleep(Duration::from_millis(50));
    let before = folder();
    next_step();
    let first = look_at(&mut target, server, &example.control);
    let asked = folder();
    assert_ne!(asked, before, "there was a file");
    assert_eq!(example.names(), [NAME]);
    let clock = first.clock.unwrap();
    assert!(clock.distance(Moment::from(SystemTime::now())) < Duration::from_secs(600));
    // The next one is reckoned.
    next_step();
    let second = look_at(&mut target, server, &example.control);
    assert_eq!(folder(), asked);
    assert!(second.clock.unwrap() >= clock);
    assert!(first.attributes.is_same(&second.attributes));
    assert!(first.attributes.id.is_some());
}

/// Nothing is proven then, and the file is loaded every time.
#[test]
fn an_unknown_medium_tells_no_time_and_no_number() {
    let example = Example::new();
    let look = look_at(&mut example.target(), Medium::Unknown, &example.control);
    assert!(look.clock.is_none());
    assert!(look.attributes.id.is_none());
    assert!(!look.is_proof());
}

#[test]
fn a_file_that_is_old_enough_proves_that_nothing_has_changed() {
    let example = Example::new();
    let mut target = example.target();
    let mut look = || target.look(Place::Database, &example.control);
    let first = look().unwrap().unwrap();
    assert!(!first.is_proof());
    std::thread::sleep(SETTLED_AFTER + Duration::from_millis(100));
    let second = look().unwrap().unwrap();
    assert!(second.is_proof());
    assert!(first.attributes.is_same(&second.attributes));
}

#[test]
fn a_file_above_the_limit_is_not_loaded() {
    let example = Example::new();
    let size = u64::try_from(OLD.len()).unwrap();
    let mut target = example.target();
    let mut load = |limit| target.load(Place::Database, limit, &example.control);
    assert_eq!(load(size), Ok(OLD.to_vec()));
    assert_eq!(load(size - 1), Err(TargetError::TooLarge));
    assert_eq!(load(0), Err(TargetError::TooLarge));
    // Whatever it says about its size, not more than that is read. Windows wants to have the
    // space for it, although nothing is written.
    fs::File::create(example.path(NAME))
        .unwrap()
        .set_len(1 << 30)
        .unwrap();
    assert_eq!(load(size), Err(TargetError::TooLarge));
}

/// A mixture of two versions is never taken for one.
#[test]
fn a_file_that_is_being_written_is_not_loaded() {
    for changes in [1, 100] {
        let example = Example::new();
        let path = example.path(NAME);
        let left = std::sync::Mutex::new(changes);
        let change = {
            let path = path.clone();
            move |step| {
                let mut left = left.lock().unwrap();
                if step == Step::Loaded && *left > 0 {
                    *left -= 1;
                    let mut content = fs::read(&path).unwrap();
                    content.push(b'!');
                    fs::write(&path, content).unwrap();
                }
                Ok(())
            }
        };
        let mut target = example.target_with(example.destination(&path), change);
        let result = target.load(Place::Database, LIMIT, &example.control);
        let expected = if changes == 1 {
            Ok([OLD, b"!"].concat())
        } else {
            Err(TargetError::Changed)
        };
        assert_eq!(result, expected);
    }
}

/// Nothing begins after a cancellation, and a call that has begun ends.
#[test]
fn a_cancelled_sync_changes_nothing() {
    let example = Example::new();
    fs::write(example.path("other"), NEW).unwrap();
    let mut target = example.target();
    example.control.cancel();
    let control = &example.control;
    let cancelled = Some(TargetError::Cancelled);
    let database = Place::Database;
    let other = Place::Beside("other");
    assert_eq!(target.look(database, control).err(), cancelled);
    assert_eq!(target.load(database, LIMIT, control).err(), cancelled);
    assert_eq!(target.list(Folder::OfDatabase, control).err(), cancelled);
    assert_eq!(target.delete(other, control).err(), cancelled);
    let write = target.write(Place::Beside("new"), NEW, Condition::IfMissing, control);
    assert_eq!(write.err(), cancelled);
    let write = target.write(database, NEW, Condition::OverwriteUnseen, control);
    assert_eq!(write.err(), cancelled);
    let rename = target.rename(other, database, Existing::Replace, control);
    assert_eq!(rename.err(), cancelled);
    assert_eq!(example.names(), [NAME, "other"]);
    assert_eq!(fs::read(example.path(NAME)).unwrap(), OLD);
}

/// Errors and messages can end up in a report (SEC-43).
#[test]
fn nothing_tells_a_name() {
    let example = Example::new();
    let text = format!("{:?}", example.target());
    assert_eq!(text, "LocalPath { .. }");
}
