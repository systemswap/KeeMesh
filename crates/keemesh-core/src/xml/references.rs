//! Elements that name the content of an attachment by its number.
//!
//! The attachments of an entry have a place of their own in the model. A newer
//! version of the format can use the same element in content that this program
//! does not know. The number belongs to the list of contents of one file, and
//! every save makes a new list. Such an element is therefore kept with the
//! content itself, see [`Part::Reference`].

use super::names::{REFERENCE, VALUE};
use crate::model::Part;

/// The number of a content. Zeros in front do not change it.
pub(super) fn number(text: &str) -> Option<u64> {
    text.trim_ascii().parse().ok()
}

/// The number in the element that begins with the first of these pieces, if
/// it can be a reference to a content: an element with elements inside it is
/// something else.
pub(super) fn number_in(parts: &[Part]) -> Option<u64> {
    let (name, attributes) = match parts.split_first()? {
        (Part::Open { name, attributes }, [Part::Close, ..] | [Part::Text(_), Part::Close, ..])
        | (
            Part::Protected {
                name, attributes, ..
            },
            _,
        ) => (name, attributes),
        _ => return None,
    };
    if name.expose() != VALUE {
        return None;
    }
    number(attributes.get(REFERENCE)?.expose())
}
