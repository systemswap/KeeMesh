//! What the results of this module name.

/// The kinds of objects with an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    /// A group.
    Group,
    /// An entry.
    Entry,
    /// A custom icon.
    Icon,
}
