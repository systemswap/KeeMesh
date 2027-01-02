//! A file of a few kilobytes can hold texts of hundreds of megabytes and very many parts.
//! The window gets only as much of them as it can draw (KDBX-07, TEST-31).

use std::sync::Arc;

use i_slint_backend_testing::ElementHandle;
use keemesh_core::{
    edit,
    kdbx::Attachment,
    model::{Database, Time, field_name},
    secret::SharedText,
};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model};

use super::{
    bench::{Bench, LIST, Setup, TREE},
    sample,
};
use crate::{
    generated::{Browser, Command, Details, History},
    presenter::shortened::{LINE, REST, ROWS, TEXT},
};

/// Characters of every text that is long.
const LONG: usize = 3 * TEXT;

/// More parts of an entry than the window draws.
const MANY: usize = ROWS + 5;

/// An entry in which everything is long or many, in a group with a long name.
fn fill(database: &mut Database, now: Time) -> keemesh_core::Result<()> {
    let text = |text: &str| SharedText::copy_of(text).unwrap();
    // Every line costs the window more than a hundred letters.
    let (line, lines) = ("x".repeat(LONG), "\n".repeat(LONG));
    // Nine of each kind have a long name, too.
    let name = |number: usize| match number {
        0..9 => format!("{number}{line}"),
        _ => number.to_string(),
    };
    let root = database.root.uuid;
    let group = sample::group(database, root, &line, 0, now)?;
    let usual = sample::usual(&line, &line, &line, 0);
    let entry = sample::entry(database, group, &usual, now, |version| {
        version.set_field(field_name::NOTES, text(&lines), false);
        for number in 0..MANY {
            let value = if number < 9 { lines.as_str() } else { "short" };
            version.set_field(&name(number), text(value), false);
            version.set_attachment(&name(number), Attachment::new(vec![1].into(), false));
        }
        let tags: Vec<String> = (0..MANY).map(name).collect();
        version.set_tags(&tags.iter().map(String::as_str).collect::<Vec<_>>())
    })?;
    let mut version = database.entry(entry).unwrap().current.copy()?;
    for number in 0..MANY {
        version.set_field(&name(number), text("other"), false);
    }
    edit::change_entry(database, entry, version, now)?;
    Ok(())
}

fn opened() -> Bench {
    let folder = Arc::new(TestFolder::new());
    let path = folder.path().join("Example.kdbx");
    sample::create(&path, "Example", fill);
    let bench = Bench::with(folder, Setup::default());
    bench.desk.borrow_mut().open_at_start(path);
    bench.settle();
    bench.unlock();
    bench
}

/// Clicks a row. No name of one is short enough to search for it.
fn click(bench: &Bench, list: &str, row: usize) {
    let row = ElementHandle::find_by_element_type_name(&bench.window, list).nth(row);
    bench.click_at(&row.unwrap(), 1);
}

/// Whether a text has as many characters as it may have and a sign that there are more.
fn is_shortened(text: &str, most: usize) -> bool {
    text.ends_with(REST) && text.chars().count() == most + 1
}

#[test]
fn the_window_gets_only_the_beginning_of_long_texts() {
    let bench = opened();
    let browser = bench.window.global::<Browser>();
    bench.run(Command::Search);
    bench.type_text("x");
    let entries = browser.get_entries();
    assert_eq!(entries.row_count(), 1);
    let entry = entries.row_data(0).unwrap();
    for text in [&entry.title, &entry.user_name, &entry.address, &entry.path] {
        assert!(
            is_shortened(text, LINE),
            "{} characters",
            text.chars().count()
        );
    }
    let group = browser.get_tree().row_data(1).unwrap();
    assert!(is_shortened(&group.title, LINE));

    click(&bench, LIST, 0);
    let details = bench.window.global::<Details>();
    assert!(is_shortened(&details.get_title(), LINE));
    assert!(is_shortened(&details.get_path(), LINE));
    let fields: Vec<_> = details.get_fields().iter().collect();
    assert_eq!(fields.len(), ROWS + 1);
    assert_eq!(fields[ROWS].name, REST);
    assert!(
        fields[..ROWS]
            .iter()
            .all(|field| field.name.chars().count() <= LINE + 1)
    );
    // The length is the whole one.
    assert_eq!(usize::try_from(fields[0].length).unwrap(), LONG);
    let shown: usize = fields.iter().map(|field| field.value.chars().count()).sum();
    let shown = shown + details.get_notes().chars().count();
    assert!(shown <= 5 * TEXT + ROWS * (LINE + 1), "{shown}");
    for (name, count) in [
        ("tags", details.get_tags().row_count()),
        ("attachments", details.get_attachments().row_count()),
    ] {
        assert_eq!(count, ROWS + 1, "{name}");
    }

    // What is copied is the whole text.
    bench.run(Command::CopyUserName);
    assert_eq!(bench.clipboard.text().unwrap().len(), LONG);
}

#[test]
fn the_history_gets_only_the_beginning_of_long_texts() {
    let bench = opened();
    click(&bench, TREE, 1);
    click(&bench, LIST, 0);
    bench.run(Command::History);
    let history = bench.window.global::<History>();
    assert!(is_shortened(&history.get_title(), LINE));
    let versions: Vec<_> = history.get_versions().iter().collect();
    assert_eq!(versions.len(), 2);
    let changes = versions.iter().map(|row| row.changes.chars().count());
    let changes: usize = changes.sum();
    assert!((9 * LINE..=2 * TEXT).contains(&changes), "{changes}");
    let parts: Vec<_> = history.get_parts().iter().collect();
    assert_eq!(parts.len(), ROWS + 1);
    let of = |part: &crate::generated::ComparedPart| {
        part.earlier.chars().count() + part.current.chars().count()
    };
    let shown: usize = parts.iter().map(of).sum();
    assert!(shown <= 5 * TEXT + 2 * ROWS * (LINE + 1), "{shown}");
}
