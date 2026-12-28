//! The same change, made by both programs in the same file at the same time,
//! gives the same file: fields, history, times, records of deleted objects,
//! recycle bin (KDBX-07, KDBX-12).

use std::collections::BTreeSet;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    edit::{
        Deletion, add_entry, change_entry, delete, delete_permanently, move_to, new_entry,
        set_recycle_bin,
    },
    model::{Database, Entry, EntryVersion, Time, Uuid},
};

use crate::{
    example::{at, database, file, uuid},
    judge::{As, Judge, document, time},
    maker::Maker,
    random::{after_changes, without_limits},
    support::default_key,
    tool::{Original, Span, each},
    xml::Node,
};

/// A change made by this program: the database, the time at which the original
/// has made it, and what the original has made.
type Ours = Box<dyn Fn(&mut Database, Time, &Node) + Sync>;

/// A change that both programs know.
struct Change {
    name: &'static str,
    /// The command of the original and its arguments.
    theirs: Vec<String>,
    /// The same change in this program. It takes the identifiers that are
    /// chosen at random from what the original has made.
    ours: Ours,
}

fn change(
    name: &'static str,
    theirs: &[&str],
    ours: impl Fn(&mut Database, Time, &Node) + Sync + 'static,
) -> Change {
    Change {
        name,
        theirs: theirs.iter().map(|&text| text.into()).collect(),
        ours: Box::new(ours),
    }
}

/// Changes the entry 10.
fn edit(
    name: &'static str,
    theirs: &[&str],
    ours: impl Fn(&mut EntryVersion) + Sync + 'static,
) -> Change {
    let theirs = [
        &[
            "EditEntry",
            "-refx-UUID:0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A",
            "-CreateBackup",
        ],
        theirs,
    ];
    change(name, &theirs.concat(), move |database, now, _| {
        let mut wanted = database.entry(uuid(10)).unwrap().current.clone();
        ours(&mut wanted);
        assert_eq!(change_entry(database, uuid(10), wanted, now), Ok(true));
    })
}

/// Moves an entry. The tool does not note the group from which it came. The
/// windows of the original do, like this program.
fn without_previous_parent(
    database: &mut Database,
    entry: Uuid,
    move_it: impl FnOnce(&mut Database),
) {
    let previous = database
        .entry(entry)
        .unwrap()
        .current
        .previous_parent
        .clone();
    move_it(database);
    let entry = database.entry_mut(entry).unwrap();
    assert!(entry.current.previous_parent.get().is_some());
    entry.current.previous_parent = previous;
}

fn changes() -> Vec<Change> {
    vec![
        edit("password", &["-set-Password:new, invented"], |entry| {
            entry.set_field("Password", "new, invented".into(), true);
        }),
        edit(
            "several fields",
            &[
                "-set-Title:Other ä€😀",
                "-set-Own:value",
                "-set-Notes:a & <b>",
            ],
            |entry| {
                entry.set_field("Title", "Other ä€😀".into(), false);
                entry.set_field("Own", "value".into(), false);
                entry.set_field("Notes", "a & <b>".into(), false);
            },
        ),
        edit("icon", &["-setx-Icon:12"], |entry| entry.icon = 12.into()),
        change(
            "move",
            &[
                "MoveEntry",
                "-refx-UUID:0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A",
                "-GroupName:Group 3",
            ],
            |database, now, _| {
                without_previous_parent(database, uuid(10), |database| {
                    assert_eq!(move_to(database, uuid(10), uuid(3), None, now), Ok(true));
                });
            },
        ),
        change(
            "delete",
            &["DeleteEntry", "-refx-UUID:0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A"],
            |database, now, _| delete_permanently(database, uuid(10), now).unwrap(),
        ),
        change(
            "delete all entries",
            &["DeleteAllEntries"],
            |database, now, _| {
                let entries: Vec<Uuid> = database.entries().map(Entry::uuid).collect();
                for entry in entries {
                    delete_permanently(database, entry, now).unwrap();
                }
            },
        ),
        change(
            "add",
            &[
                "AddEntry",
                "-Title:Added",
                "-UserName:somebody",
                "-Password:invented",
                "-URL:https://example.org",
                "-Notes:a note",
                "-GroupName:Group 3",
            ],
            |database, now, theirs| {
                let mut entry = new_entry(database).unwrap();
                entry.uuid = identifier_of("Added", theirs);
                for (name, value) in [
                    ("Title", "Added"),
                    ("UserName", "somebody"),
                    ("Password", "invented"),
                    ("URL", "https://example.org"),
                    ("Notes", "a note"),
                ] {
                    entry.set_field(name, value.into(), name == "Password");
                }
                add_entry(database, uuid(3), entry, now).unwrap();
            },
        ),
        change(
            "delete to the recycle bin",
            &[
                "MoveEntry",
                "-refx-UUID:0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A0A",
                "-GroupName:Group 5",
            ],
            |database, now, _| {
                without_previous_parent(database, uuid(10), |database| {
                    let deleted = delete(database, uuid(10), "unused", now).unwrap();
                    assert_eq!(deleted, Deletion::Recycled);
                });
            },
        ),
    ]
}

/// The identifier of the entry with this title.
fn identifier_of(title: &str, tree: &Node) -> Uuid {
    let mut entries = Vec::new();
    tree.all("Entry", &mut entries);
    let entry = entries
        .iter()
        .find(|entry| {
            let mut fields = entry.children.iter();
            fields.any(|field| field.name == "String" && field.child_text("Value") == title)
        })
        .unwrap();
    let bytes = STANDARD.decode(entry.child_text("UUID")).unwrap();
    Uuid::from_bytes(bytes.try_into().unwrap())
}

/// The times at which the original can have made its change. It also writes the
/// time of its start, where a time is missing in the file.
fn moments(tree: &Node, span: Span) -> BTreeSet<Time> {
    let mut found = BTreeSet::new();
    tree.clone()
        .visit_mut(&mut |node| found.extend(time(&node.text)));
    found.retain(|time| span.contains(*time));
    found
}

/// Lets both programs change a file, and compares the results.
fn compare(original: &Original, what: &str, before: &Database, change: &Change) {
    let (data, key) = (file(before), default_key());
    let (command, arguments) = change.theirs.split_first().unwrap();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mut differences = Vec::new();
    // Sometimes a second ends while the original works, and one change has two
    // times.
    for _ in 0..5 {
        let made = original.change(&data, &key, command, &arguments);
        let made = made.unwrap_or_else(|error| panic!("{what}: {error}"));
        let theirs = document(&made.data, &key);
        for now in moments(&theirs, made.span) {
            let mut database = before.clone();
            (change.ours)(&mut database, now, &theirs);
            let ours = document(&file(&database), &key);
            let theirs = (As::File, &theirs);
            match Judge::default().difference(&ours, theirs, made.span) {
                None => return,
                Some(difference) => differences.push(difference),
            }
        }
    }
    panic!("{what}: {differences:#?}");
}

#[test]
fn the_same_change_gives_the_same_file() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut before = database();
    set_recycle_bin(&mut before, Some(uuid(5)), at(0)).unwrap();
    // KDBX 4.0 would not hold where an entry was before.
    before.group_mut(uuid(2)).unwrap().tags = Some("tag".into());
    each(&changes(), |change| {
        compare(&original, change.name, &before, change);
    });
}

/// A change of an entry of a random database. `None` if it has none, or no
/// other group for it.
fn random_change(seed: u64) -> Option<(String, Database, Change)> {
    let (name, database) = after_changes(seed);
    let mut database = without_limits(database);
    let mut maker = Maker::new(seed, false);
    let entries: Vec<Uuid> = database.entries().map(Entry::uuid).collect();
    // The tool does not find the topmost group by its name.
    let groups = database.groups().skip(1).map(|group| group.uuid);
    let groups: Vec<Uuid> = groups.collect();
    if entries.is_empty() || groups.is_empty() {
        return None;
    }
    let (entry, group) = (maker.one_of(&entries), maker.one_of(&groups));
    let is_there = |entries: &[Entry]| entries.iter().any(|other| other.uuid() == entry);
    if is_there(&database.group(group)?.entries) {
        // The tool notes a move even if the entry stays where it is. This
        // program has nothing to do then.
        return None;
    }
    database.group_mut(group).unwrap().name = Some("The target".into());
    let which: String = entry
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    let which = format!("-refx-UUID:{which}");
    let change = match seed % 3 {
        0 => change(
            "edit",
            &[
                "EditEntry",
                &which,
                "-CreateBackup",
                "-set-URL:changed",
                "-set-Own 0:new",
            ],
            move |database, now, _| {
                let mut wanted = database.entry(entry).unwrap().current.clone();
                wanted.set_field("URL", "changed".into(), false);
                wanted.set_field("Own 0", "new".into(), false);
                // The tool takes the mark away from a further field that it
                // sets. This program keeps it.
                let own = wanted
                    .fields
                    .iter_mut()
                    .rfind(|field| field.name.expose() == "Own 0");
                own.unwrap().protected = false;
                assert_eq!(change_entry(database, entry, wanted, now), Ok(true));
            },
        ),
        1 => change(
            "move",
            &["MoveEntry", &which, "-GroupName:The target"],
            move |database, now, _| {
                without_previous_parent(database, entry, |database| {
                    assert_eq!(move_to(database, entry, group, None, now), Ok(true));
                });
            },
        ),
        _ => change(
            "delete",
            &["DeleteEntry", &which],
            move |database, now, _| {
                delete_permanently(database, entry, now).unwrap();
            },
        ),
    };
    Some((format!("{name}, {}", change.name), database, change))
}

#[test]
fn the_same_change_in_random_databases_gives_the_same_file() {
    let Some(original) = Original::find() else {
        return;
    };
    let changes: Vec<_> = (6000..).filter_map(random_change).take(48).collect();
    each(&changes, |(what, database, change)| {
        compare(&original, what, database, change)
    });
}
