//! Another program changes the entry that is open in the editor (DB-09, SYNC-25). What the
//! user has entered is on top, and what the other program has written is in the history.

use std::{collections::BTreeSet, path::Path, time::Duration};

use keemesh_core::{
    edit,
    model::{Database, Uuid, field_name},
};

use super::{
    bench::{Bench, LONG, open_on_shelf},
    sample,
};
use crate::generated::{Page, Question, Shell};
use slint::ComponentHandle;

fn identifier(database: &Database, title: &str) -> Uuid {
    let entries = database.root.entries.iter();
    let mut entries = entries.filter(|entry| entry.current.title() == title);
    entries.next().unwrap().uuid()
}

/// The user and the password in every version of an entry, the present one last.
fn versions(path: &Path, title: &str) -> Vec<(String, String)> {
    sample::read(path, |database| {
        let entry = database.entry(identifier(database, title)).unwrap();
        let versions = entry.earlier_versions().iter().chain([&entry.current]);
        let text = |name: &str, version: &keemesh_core::model::EntryVersion| {
            let field = version.field(name);
            field.map_or_else(String::new, |it| it.value.expose().to_owned())
        };
        let both = |version| {
            (
                text(field_name::USER_NAME, version),
                text(field_name::PASSWORD, version),
            )
        };
        versions.map(both).collect()
    })
}

fn begin_to_edit() -> (Bench, std::path::PathBuf) {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.add_entry("One");
    bench.press("Edit");
    bench.enter("Username", "entered");
    (bench, path)
}

fn set_password_outside(path: &Path) {
    sample::change_outside(path, |database, now| {
        let entry = identifier(database, "One");
        let mut version = database.entry(entry).unwrap().current.copy()?;
        version.set_field(field_name::PASSWORD, "from outside".into(), true);
        edit::change_entry(database, entry, version, now).map(drop)
    });
}

/// Lets the clock of the computer go on to another second.
///
/// A version never has the time of the one before it: a change in the same second gets the
/// next one. Two changes right after the entry was made would so both have that next
/// second, and of two versions of one second both are kept, but their content decides which
/// one is on top and not who was later (SYNC-16a).
fn let_a_second_pass() {
    std::thread::sleep(Duration::from_millis(1_100));
}

/// The user comes back to the window.
fn come_back(bench: &Bench) {
    bench.pass(10);
    bench.window.global::<Shell>().invoke_activity();
    bench.settle();
}

fn has_both(path: &Path) {
    let all = versions(path, "One");
    assert_eq!(all.last().unwrap().0, "entered", "{all:?}");
    let passwords: BTreeSet<&str> = all.iter().map(|(_, password)| password.as_str()).collect();
    assert!(passwords.contains("from outside"), "{all:?}");
}

/// The merge comes before the user saves, or with it. Slint knows one window for each
/// thread.
fn in_both_orders(run: fn(bool)) {
    for is_merged_before in [true, false] {
        if let Err(panic) = std::thread::spawn(move || run(is_merged_before)).join() {
            std::panic::resume_unwind(panic);
        }
    }
}

#[test]
fn the_version_of_another_program_goes_into_the_history() {
    in_both_orders(|is_merged_before| {
        let (bench, path) = begin_to_edit();
        let_a_second_pass();
        set_password_outside(&path);
        let_a_second_pass();
        if is_merged_before {
            come_back(&bench);
            assert_eq!(bench.page(), Page::EntryEditor);
        }
        bench.press("Save");
        bench.settle();
        has_both(&path);
    });
}

#[test]
fn a_lock_keeps_both_versions_as_well() {
    in_both_orders(|is_merged_before| {
        let (bench, path) = begin_to_edit();
        let_a_second_pass();
        set_password_outside(&path);
        let_a_second_pass();
        if is_merged_before {
            come_back(&bench);
        }
        bench.wait(LONG);
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::None, Page::Unlock)
        );
        has_both(&path);
    });
}

/// What was entered gets a new entry then.
#[test]
fn an_entry_that_another_program_has_deleted_comes_back_with_what_was_entered() {
    in_both_orders(|is_merged_before| {
        let (bench, path) = begin_to_edit();
        sample::change_outside(&path, |database, now| {
            let entry = identifier(database, "One");
            edit::delete_permanently(database, entry, now)
        });
        if is_merged_before {
            come_back(&bench);
            assert_eq!(bench.page(), Page::EntryEditor);
        }
        bench.press("Save");
        bench.settle();
        assert_eq!(versions(&path, "One").last().unwrap().0, "entered");
    });
}
