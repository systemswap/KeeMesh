//! A value that may be absent or unreadable.

use crate::secret::SharedText;

/// A value of the database that is not a mere text, for example a number or a
/// time.
///
/// A file does not have to contain it, and what it contains does not have to
/// be readable. Both differ from the default value that the original assumes
/// in these cases: a database that is opened and saved again must not claim
/// something that nobody has entered (KDBX-05). An invented time of the last
/// modification, for example, would win the next merge against a real one.
///
/// The accessors of the model give the default. Setting a value replaces an
/// unreadable one for good.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value<T> {
    /// The database does not contain the value.
    #[default]
    Absent,
    /// The value.
    Known(T),
    /// The database contains a text here that is not such a value. It is
    /// written back unchanged.
    Unreadable(SharedText),
}

impl<T> Value<T> {
    /// The value, unless it is absent or unreadable.
    #[must_use]
    pub fn known(&self) -> Option<&T> {
        match self {
            Value::Known(value) => Some(value),
            Value::Absent | Value::Unreadable(_) => None,
        }
    }

    /// Whether the database contains nothing here, not even something
    /// unreadable.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        matches!(self, Value::Absent)
    }
}

impl<T: Copy> Value<T> {
    /// The value, unless it is absent or unreadable.
    #[must_use]
    pub fn get(&self) -> Option<T> {
        self.known().copied()
    }

    /// The value, or `default` if it is absent or unreadable.
    #[must_use]
    pub fn get_or(&self, default: T) -> T {
        self.get().unwrap_or(default)
    }
}

impl<T> From<T> for Value<T> {
    fn from(value: T) -> Self {
        Value::Known(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_value_is_given() {
        let known = Value::from(7);
        let unreadable = Value::<i32>::Unreadable(SharedText::from("seven"));
        let absent = Value::<i32>::default();
        assert_eq!(known.get(), Some(7));
        assert_eq!(known.get_or(1), 7);
        for value in [&unreadable, &absent] {
            assert_eq!(value.get(), None);
            assert_eq!(value.known(), None);
            assert_eq!(value.get_or(1), 1);
        }
        assert!(absent.is_absent());
        assert!(!unreadable.is_absent());
        assert!(!format!("{unreadable:?}").contains("seven"));
    }
}
