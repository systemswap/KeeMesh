//! The names of elements and attributes that are used in more than one
//! place.

/// The attribute that says that a value is encrypted.
pub(super) const PROTECTED: &str = "Protected";
/// The attribute that takes its place in documents that are not part of a
/// KDBX file. The value is readable there.
pub(super) const PROTECT_IN_MEMORY: &str = "ProtectInMemory";
/// The attribute that says that an attachment is compressed.
pub(super) const COMPRESSED: &str = "Compressed";
/// The attribute with the number of an attachment.
pub(super) const REFERENCE: &str = "Ref";
/// The element with the value of a field, or with the content of an attachment
/// or its number.
pub(super) const VALUE: &str = "Value";
