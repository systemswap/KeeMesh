//! Names of fields that the original takes for the same (KDBX-05).

use keemesh_core::{
    model::{Database, Field, Time, Unknown, field_name},
    secret::SharedText,
};

use super::{
    bench::{Bench, open_filled_on_shelf},
    sample,
};
use crate::{
    generated::{Command, EntryEditor, Page},
    presenter::shortened::{LINE, REST},
};
use slint::ComponentHandle;

const WARNING: &str = "too similar to one that is there already";
const NOTICE: &str = "have names that other KeePass programs may take for the same";

/// Whether a text is on the screen that contains this one.
fn says(bench: &Bench, text: &str) -> bool {
    bench.names().iter().any(|name| name.contains(text))
}

/// An entry with two such names, as only another program writes it.
fn fill(database: &mut Database, now: Time) -> keemesh_core::Result<()> {
    let root = database.root.uuid;
    let usual = sample::usual("Mail", "somebody", "", 0);
    let entry = sample::entry(database, root, &usual, now, |_| Ok(()))?;
    let version = &mut database.entry_mut(entry).expect("just added").current;
    for name in ["Straße", "Strasse"] {
        version.fields.push(Field {
            name: SharedText::copy_of(name)?,
            value: SharedText::copy_of("1")?,
            protected: false,
            unknown: Unknown::default(),
        });
    }
    Ok(())
}

#[test]
fn a_file_with_similar_names_is_pointed_out_once() {
    let (bench, path) = open_filled_on_shelf(Vec::new(), fill);
    assert!(says(&bench, NOTICE));
    // It is about the content, so nobody sees it while the content is locked.
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!says(&bench, NOTICE));
    bench.unlock();
    assert!(says(&bench, NOTICE) && says(&bench, "Entries: Mail"));
    bench.press("Close message");
    assert!(!says(&bench, NOTICE));
    // The entry can be changed all the same, and keeps both.
    bench.select("Mail");
    bench.run(Command::EditEntry);
    bench.enter("Title", "Post");
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    sample::read(&path, |database| {
        let version = &database.root.entries[0].current;
        assert_eq!(version.title(), "Post");
        assert!(version.field("Straße").is_some() && version.field("Strasse").is_some());
    });
}

/// A title can be as long as a file allows. The message has its beginning (KDBX-07).
#[test]
fn the_message_has_only_the_beginning_of_a_long_title() {
    fn fill_long(database: &mut Database, now: Time) -> keemesh_core::Result<()> {
        fill(database, now)?;
        let title = SharedText::copy_of(&"m".repeat(3 * LINE))?;
        let version = &mut database.root.entries[0].current;
        version.set_field(field_name::TITLE, title, false);
        Ok(())
    }
    let (bench, _) = open_filled_on_shelf(Vec::new(), fill_long);
    assert!(says(&bench, NOTICE));
    let shown = format!("Entries: {}{REST}", "m".repeat(LINE));
    let names = bench.names();
    let mut entries = names.iter().filter(|name| name.contains("Entries: "));
    assert!(entries.clone().count() > 0);
    let too_much = "m".repeat(LINE + 1);
    assert!(entries.all(|name| name.contains(&shown) && !name.contains(&too_much)));
}

#[test]
fn nothing_is_said_any_more_when_the_names_differ() {
    let (bench, path) = open_filled_on_shelf(Vec::new(), fill);
    bench.select("Mail");
    bench.run(Command::EditEntry);
    bench.select_tab("Fields and files");
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_rename_field(1, "Street".into());
    bench.settle();
    assert!(says(&bench, NOTICE));
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    assert!(!says(&bench, NOTICE));
    // The earlier version has both names still, and nobody can rename them.
    sample::read(&path, |database| {
        assert_eq!(database.root.entries[0].versions().count(), 2);
    });
    bench.run(Command::Lock);
    bench.unlock();
    assert!(!says(&bench, NOTICE));
}

#[test]
fn a_similar_name_is_pointed_out_while_it_is_typed() {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.add_entry("Mail");
    bench.run(Command::EditEntry);
    bench.select_tab("Fields and files");
    let editor = bench.window.global::<EntryEditor>();
    for (index, name) in ["Straße", "Strasse"].into_iter().enumerate() {
        bench.press("Add field");
        editor.invoke_rename_field(i32::try_from(index).unwrap(), name.into());
        bench.settle();
    }
    assert!(says(&bench, WARNING));
    bench.press("Save");
    assert_eq!(bench.page(), Page::EntryEditor);
    editor.invoke_rename_field(1, "Street".into());
    bench.settle();
    assert!(!says(&bench, WARNING));
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
}
