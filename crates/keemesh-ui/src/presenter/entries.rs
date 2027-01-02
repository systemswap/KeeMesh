//! The rows of the entry list (UI-10, UI-16).

use std::{cmp::Ordering, collections::BTreeSet};

use keemesh_core::{
    Result,
    model::{Database, Entry, Group, Time, Uuid, field_name},
    refs::References,
    search::{self, Found, Object, Query},
};

use super::{icon::IconRef, path_text, shortened::LINE, shown_text, sort_key};

/// An entry in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryRow {
    pub(crate) uuid: Uuid,
    pub(crate) title: String,
    pub(crate) user_name: String,
    pub(crate) address: String,
    /// The groups around the entry. Empty in the list of a group.
    pub(crate) path: String,
    pub(crate) modified: Option<Time>,
    pub(crate) icon: IconRef,
    pub(crate) is_expired: bool,
    pub(crate) has_attachments: bool,
    /// The entry was changed on two devices at the same time and merged
    /// (SYNC-21a). No merge exists yet that could say so.
    pub(crate) is_merged: bool,
}

/// What the list can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Column {
    Title,
    /// The address, or the path in lists with entries of several groups.
    Address,
    Modified,
}

/// The order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Order {
    /// That of the file, which the user can change in the list of a group.
    #[default]
    Own,
    By {
        column: Column,
        is_descending: bool,
    },
}

impl Order {
    /// The order after a click on the title of a column: by this column, then the
    /// other way round, then the own order again.
    pub(crate) fn after_click(self, column: Column) -> Self {
        // The newest first is what is looked for in a list by date.
        let first = column == Column::Modified;
        let is_descending = match self {
            Self::By {
                column: current,
                is_descending,
            } if current == column => {
                if is_descending != first {
                    return Self::Own;
                }
                !first
            }
            Self::Own | Self::By { .. } => first,
        };
        Self::By {
            column,
            is_descending,
        }
    }
}

/// The entries of a group. Which entries have expired is known already, see
/// [`expired`].
pub(crate) fn of_group(
    database: &Database,
    group: &Group,
    expired: &BTreeSet<Uuid>,
    order: Order,
) -> Result<Vec<EntryRow>> {
    let mut references = References::new(database);
    let rows = group.entries.iter();
    let rows = rows.map(|entry| row(&mut references, entry, String::new(), expired));
    let mut rows = rows.collect::<Result<Vec<_>>>()?;
    sort(&mut rows, order);
    Ok(rows)
}

/// All entries that have expired.
pub(crate) fn of_expired(database: &Database, now: Time, order: Order) -> Result<Vec<EntryRow>> {
    let found = search::expired(database, now)?;
    of_found(database, &found, &entries_in(&found), order)
}

/// All entries with attachments.
pub(crate) fn of_attached(
    database: &Database,
    expired: &BTreeSet<Uuid>,
    order: Order,
) -> Result<Vec<EntryRow>> {
    of_found(
        database,
        &search::with_attachments(database)?,
        expired,
        order,
    )
}

/// How many entries have attachments.
pub(crate) fn attached_count(database: &Database) -> Result<usize> {
    Ok(search::with_attachments(database)?.matches().len())
}

/// The entries that have expired.
pub(crate) fn expired(database: &Database, now: Time) -> Result<BTreeSet<Uuid>> {
    Ok(entries_in(&search::expired(database, now)?))
}

/// All entries that match a search. A group whose name matches stands for the
/// entries in it only if they match as well. `None` if the search is empty.
pub(crate) fn of_search(
    database: &Database,
    text: &str,
    icon_names: &[&str],
    expired: &BTreeSet<Uuid>,
    order: Order,
) -> Result<Option<Vec<EntryRow>>> {
    let query = Query::parse(text)?;
    if query.is_empty() {
        return Ok(None);
    }
    let found = search::search(database, &query, icon_names)?;
    of_found(database, &found, expired, order).map(Some)
}

fn of_found(
    database: &Database,
    found: &Found<'_>,
    expired: &BTreeSet<Uuid>,
    order: Order,
) -> Result<Vec<EntryRow>> {
    let mut references = References::new(database);
    let mut rows = Vec::new();
    for found_here in found.matches() {
        if let Object::Entry(entry) = found_here.object {
            let path = path_text(&found.path(found_here));
            rows.push(row(&mut references, entry, path, expired)?);
        }
    }
    sort(&mut rows, order);
    Ok(rows)
}

fn entries_in(found: &Found<'_>) -> BTreeSet<Uuid> {
    let objects = found.matches().iter();
    let entries = objects.filter_map(|found| match found.object {
        Object::Entry(entry) => Some(entry.uuid()),
        Object::Group(_) => None,
    });
    entries.collect()
}

fn row<'a>(
    references: &mut References<'a>,
    entry: &'a Entry,
    path: String,
    expired: &BTreeSet<Uuid>,
) -> Result<EntryRow> {
    let version = &entry.current;
    Ok(EntryRow {
        uuid: entry.uuid(),
        title: shown_text(references, entry, field_name::TITLE, LINE)?,
        user_name: shown_text(references, entry, field_name::USER_NAME, LINE)?,
        address: shown_text(references, entry, field_name::URL, LINE)?,
        path,
        modified: version
            .times
            .as_ref()
            .and_then(|times| times.last_modified.get()),
        icon: IconRef::of_version(version),
        is_expired: expired.contains(&entry.uuid()),
        has_attachments: !version.attachments.is_empty(),
        is_merged: false,
    })
}

fn sort(rows: &mut [EntryRow], order: Order) {
    let Order::By {
        column,
        is_descending,
    } = order
    else {
        return;
    };
    let by_title = |row: &EntryRow| sort_key(&row.title);
    match column {
        Column::Title => rows.sort_by_cached_key(by_title),
        Column::Address => {
            rows.sort_by_cached_key(|row| {
                (sort_key(&row.path), sort_key(&row.address), by_title(row))
            });
        }
        Column::Modified => rows.sort_by(compare_times),
    }
    if is_descending {
        rows.reverse();
    }
}

fn compare_times(left: &EntryRow, right: &EntryRow) -> Ordering {
    let seconds = |row: &EntryRow| row.modified.map(Time::seconds);
    seconds(left).cmp(&seconds(right))
}

#[cfg(test)]
mod tests {
    use keemesh_core::{edit, secret::SharedText};

    use super::*;

    fn text(text: &str) -> SharedText {
        SharedText::copy_of(text).unwrap()
    }

    fn database(titles: &[&str]) -> Database {
        let now = Time::from_seconds(1_000);
        let mut database = edit::new_database("Example", "Example", now).unwrap();
        let root = database.root.uuid;
        for (index, title) in titles.iter().enumerate() {
            let mut version = edit::new_entry(&database).unwrap();
            version.set_field(field_name::TITLE, text(title), false);
            version.set_field(
                field_name::URL,
                text(&format!("https://{title}.example")),
                false,
            );
            let time = Time::from_seconds(2_000 - i64::try_from(index).unwrap());
            edit::add_entry(&mut database, root, version, time).unwrap();
        }
        database
    }

    fn titles(rows: &[EntryRow]) -> Vec<&str> {
        rows.iter().map(|row| row.title.as_str()).collect()
    }

    #[test]
    fn case_and_accents_do_not_matter_for_the_order() {
        let database = database(&["pear", "Äpple", "melon", "Quince", "bread"]);
        let none = BTreeSet::new();
        let rows = |order| of_group(&database, &database.root, &none, order).unwrap();
        let order = Order::default().after_click(Column::Title);
        assert_eq!(
            titles(&rows(order)),
            ["Äpple", "bread", "melon", "pear", "Quince"]
        );
        let order = order.after_click(Column::Title);
        assert_eq!(
            titles(&rows(order)),
            ["Quince", "pear", "melon", "bread", "Äpple"]
        );
        // Added one after the other, each with an earlier time.
        let order = order.after_click(Column::Modified);
        assert_eq!(
            titles(&rows(order)),
            ["pear", "Äpple", "melon", "Quince", "bread"]
        );
    }

    /// After both directions of a column the order is that of the file again.
    #[test]
    fn a_third_click_leads_back_to_the_own_order() {
        let database = database(&["pear", "Äpple", "melon"]);
        let none = BTreeSet::new();
        for (column, first, second) in [
            (Column::Title, "Äpple", "pear"),
            (Column::Address, "Äpple", "pear"),
            // Added one after the other, each with an earlier time.
            (Column::Modified, "pear", "melon"),
        ] {
            let mut order = Order::Own;
            for expected in [first, second, "pear"] {
                order = order.after_click(column);
                let rows = of_group(&database, &database.root, &none, order).unwrap();
                assert_eq!(rows[0].title, expected, "{order:?}");
            }
            assert_eq!(order, Order::Own);
        }
        // Another column begins with its first direction.
        let order = Order::Own.after_click(Column::Title);
        let other = order.after_click(Column::Modified);
        assert_eq!(other, Order::Own.after_click(Column::Modified));
        let rows = of_group(&database, &database.root, &none, Order::Own).unwrap();
        assert_eq!(titles(&rows), ["pear", "Äpple", "melon"]);
    }

    #[test]
    fn a_search_finds_entries_with_their_path() {
        let database = database(&["pear", "Apple"]);
        let none = BTreeSet::new();
        let find = |text| of_search(&database, text, &[], &none, Order::default()).unwrap();
        let rows = find("PEAR").unwrap();
        assert_eq!(titles(&rows), ["pear"]);
        assert_eq!(rows[0].path, "Example");
        assert_eq!(find("nothing").unwrap(), []);
        assert_eq!(find("  "), None);
    }

    #[test]
    fn a_reference_is_shown_as_what_it_refers_to() {
        let mut database = database(&["pear"]);
        let pear = database.root.entries[0].uuid();
        let hex: String = pear
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        let mut version = edit::new_entry(&database).unwrap();
        version.set_field(
            field_name::TITLE,
            text(&format!("{{REF:T@I:{hex}}}")),
            false,
        );
        let root = database.root.uuid;
        edit::add_entry(&mut database, root, version, Time::now()).unwrap();
        let none = BTreeSet::new();
        let rows = of_group(&database, &database.root, &none, Order::default()).unwrap();
        assert_eq!(titles(&rows), ["pear", "pear"]);
    }
}
