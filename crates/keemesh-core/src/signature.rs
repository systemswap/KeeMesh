//! The signatures with which the database files of KeePass begin.

/// The first four bytes of every database.
pub(crate) const COMMON: [u8; 4] = 0x9AA2_D903_u32.to_le_bytes();
/// The next four bytes of a database of KeePass 2.x (KDBX).
pub(crate) const KDBX: [u8; 4] = 0xB54B_FB67_u32.to_le_bytes();
/// The next four bytes of a database of KeePass 1.x (KDB).
pub(crate) const KDB: [u8; 4] = 0xB54B_FB65_u32.to_le_bytes();

/// How many bytes of a file tell whether it is a database.
pub const SIGNATURE_LENGTH: usize = COMMON.len() + KDBX.len();

/// Whether the data begins like a database of KeePass 1.x or 2.x. The first
/// [`SIGNATURE_LENGTH`] bytes of a file are enough.
#[must_use]
pub fn is_database(data: &[u8]) -> bool {
    data.strip_prefix(&COMMON)
        .is_some_and(|rest| rest.starts_with(&KDBX) || rest.starts_with(&KDB))
}
