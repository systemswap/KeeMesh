//! Data that plugins and other programs keep in a database.

use super::{Time, Unknown, Value};
use crate::{error::Result, memory::copy_each, secret::SharedText};

/// The custom data of the database, a group or an entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CustomData {
    /// The items in the order of the file.
    pub items: Vec<CustomDataItem>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// An item of custom data.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CustomDataItem {
    /// The name. `None` if the file has an item without one, which means
    /// nothing to any program but is kept.
    pub key: Option<SharedText>,
    /// The value. `None` if the file has an item without one.
    pub value: Option<SharedText>,
    /// When the item was changed. The format knows this time only for the
    /// items of the database itself, but there are programs that write it for
    /// groups and entries as well.
    pub last_modified: Value<Time>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

impl CustomData {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        let Self { items, unknown } = self;
        Ok(Self {
            items: copy_each(items, CustomDataItem::copy)?,
            unknown: unknown.copy()?,
        })
    }

    /// The value of the item with this name. If there are several, the last
    /// one counts, as in the original (KDBX-12).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&SharedText> {
        self.items
            .iter()
            .rev()
            .find(|item| item.is_named(key))
            .and_then(|item| item.value.as_ref())
    }

    /// Sets the value of an item and removes further items with the same
    /// name. A new item is added at the end.
    pub fn set(&mut self, key: &SharedText, value: SharedText, last_modified: Value<Time>) {
        let last = keep_last(&mut self.items, |item| item.is_named(key.expose()));
        if let Some(item) = last {
            item.value = Some(value);
            item.last_modified = last_modified;
        } else {
            self.items.push(CustomDataItem {
                key: Some(key.clone()),
                value: Some(value),
                last_modified,
                unknown: Unknown::default(),
            });
        }
    }

    /// Removes all items with this name.
    pub fn remove(&mut self, key: &str) {
        self.items.retain(|item| !item.is_named(key));
    }
}

impl CustomDataItem {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            key: self.key.clone(),
            value: self.value.clone(),
            last_modified: self.last_modified.clone(),
            unknown: self.unknown.copy()?,
        })
    }

    fn is_named(&self, key: &str) -> bool {
        self.key.as_ref().is_some_and(|own| own.expose() == key)
    }
}

/// Removes all items that `matches` accepts except the last one, and returns
/// that one.
pub(super) fn keep_last<T>(items: &mut Vec<T>, matches: impl Fn(&T) -> bool) -> Option<&mut T> {
    let last = items.iter().rposition(&matches)?;
    let mut index = 0usize;
    let mut removed_before = 0usize;
    items.retain(|item| {
        let keep = index == last || !matches(item);
        if !keep && index < last {
            removed_before = removed_before.saturating_add(1);
        }
        index = index.saturating_add(1);
        keep
    });
    items.get_mut(last.checked_sub(removed_before)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(items: &[(&str, &str)]) -> CustomData {
        let items = items.iter().map(|(key, value)| CustomDataItem {
            key: Some(SharedText::from(*key)),
            value: Some(SharedText::from(*value)),
            ..CustomDataItem::default()
        });
        CustomData {
            items: items.collect(),
            unknown: Unknown::default(),
        }
    }

    #[test]
    fn the_last_item_with_a_name_counts() {
        let mut found = data(&[("a", "1"), ("b", "2"), ("a", "3"), ("c", "4")]);
        assert_eq!(found.get("a").unwrap().expose(), "3");
        assert!(found.get("x").is_none());

        let set = |found: &mut CustomData, key: &str, value: &str| {
            found.set(&key.into(), value.into(), Value::Absent);
        };
        set(&mut found, "a", "5");
        assert_eq!(found, data(&[("b", "2"), ("a", "5"), ("c", "4")]));
        set(&mut found, "d", "6");
        assert_eq!(
            found,
            data(&[("b", "2"), ("a", "5"), ("c", "4"), ("d", "6")])
        );
        found.remove("b");
        assert_eq!(found, data(&[("a", "5"), ("c", "4"), ("d", "6")]));
    }

    #[test]
    fn an_item_without_a_name_has_no_value() {
        let mut found = data(&[("", "1")]);
        found.items[0].key = None;
        assert!(found.get("").is_none());
    }
}
