//! Which icon a group or an entry has, and the icons in a database.

use std::collections::HashSet;

use keemesh_core::{
    model::{Database, EntryVersion, Group, Uuid},
    search::Query,
    secret::{SecretBytes, SharedText},
};

use super::sort_key;

/// The icon as the file names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IconRef {
    /// The number of the built-in icon.
    pub(crate) number: u32,
    /// A picture in the database that is shown instead.
    pub(crate) custom: Option<Uuid>,
}

impl IconRef {
    pub(crate) fn of_version(version: &EntryVersion) -> Self {
        Self {
            number: version.icon(),
            custom: version.custom_icon(),
        }
    }

    pub(crate) fn of_group(group: &Group) -> Self {
        Self {
            number: group.icon(),
            custom: group.custom_icon(),
        }
    }
}

/// An icon that is stored in the database (ICON-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnIcon {
    pub(crate) uuid: Uuid,
    /// Empty if it has no name.
    pub(crate) name: SharedText,
    /// The size of the picture in the file, in bytes.
    pub(crate) size: usize,
}

/// The icons of the database that groups and entries can refer to, sorted by
/// their names; those without a name come last.
///
/// If a file has several icons with the same identifier, the last one counts,
/// as in [`keemesh_core::model::Meta::custom_icon`].
pub(crate) fn own_icons(database: &Database) -> Vec<OwnIcon> {
    let icons = database.meta.custom_icons.iter();
    let icons = icons.flat_map(|all| all.icons.iter().rev());
    let mut seen = HashSet::new();
    let mut own: Vec<OwnIcon> = icons
        .filter_map(|icon| {
            let uuid = icon.uuid.filter(|uuid| seen.insert(*uuid))?;
            Some(OwnIcon {
                uuid,
                name: icon.name.clone().unwrap_or_default(),
                size: icon.data.known().map_or(0, |data| data.len()),
            })
        })
        .collect();
    own.sort_by_cached_key(|icon| place_of(icon.name.expose()));
    own
}

/// By what icons are sorted.
pub(crate) fn place_of(name: &str) -> (bool, SecretBytes) {
    (name.is_empty(), sort_key(name))
}

/// What the user looks for among the names of the icons (ICON-31), by the rules
/// of the search for entries. Without memory for it, all of them are shown.
pub(crate) struct NameSearch(Option<Query>);

impl NameSearch {
    pub(crate) fn new(text: &str) -> Self {
        Self(Query::parse(text).ok())
    }

    pub(crate) fn finds(&self, name: &str) -> bool {
        let query = self.0.as_ref();
        query.is_none_or(|query| query.fits(name).unwrap_or(true))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use keemesh_core::{
        edit,
        model::{CustomIcon, CustomIcons, Time},
        secret::SecretBytes,
    };

    use super::*;

    fn icon(number: u8, name: &str, size: usize) -> CustomIcon {
        CustomIcon {
            uuid: (number != 0).then(|| Uuid::from_bytes([number; 16])),
            data: Arc::new(SecretBytes::from(vec![0; size])).into(),
            name: (!name.is_empty()).then(|| name.into()),
            ..CustomIcon::default()
        }
    }

    #[test]
    fn icons_are_sorted_by_name_and_each_identifier_comes_once() {
        let mut database = edit::new_database("Example", "Example", Time::now()).unwrap();
        assert_eq!(own_icons(&database), []);
        database.meta.custom_icons = Some(CustomIcons {
            icons: vec![
                icon(1, "tax", 10),
                icon(2, "", 20),
                icon(3, "earlier", 30),
                icon(0, "nothing refers to it", 40),
                icon(3, "Bank", 50),
            ],
            ..CustomIcons::default()
        });
        let own = own_icons(&database);
        let own: Vec<_> = own
            .iter()
            .map(|icon| (icon.name.expose(), icon.size))
            .collect();
        assert_eq!(own, [("Bank", 50), ("tax", 10), ("", 20)]);
    }

    #[test]
    fn a_name_is_found_as_an_entry_is() {
        let finds = |text, name| NameSearch::new(text).finds(name);
        assert!(finds("", "") && finds("  ", "Bank"));
        assert!(finds("bank", "My Bank") && finds("BÜCH", "Bücherei"));
        assert!(finds("bank my", "My Bank") && !finds("bank your", "My Bank"));
        assert!(!finds("bank", ""));
        assert!(finds("strassen", "Straßenbahn") && finds("cafe", "Café"));
        assert!(!finds("bank -my", "My Bank"));
    }
}
