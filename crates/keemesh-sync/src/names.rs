//! What no name of a file may contain if every device has to be able to use it.

/// The characters that Windows allows in no name ([MS-FSCC], section 2.1.5), in the
/// order in which people know them. Control characters come on top.
///
/// Some of them separate folders, a colon would name another stream of the same
/// file, and the others stand for any characters in a search.
pub const FORBIDDEN: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Whether this is one of [`FORBIDDEN`] or a control character.
#[must_use]
pub fn is_forbidden(character: char) -> bool {
    character.is_control() || FORBIDDEN.contains(&character)
}
