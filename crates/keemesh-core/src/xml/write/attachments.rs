//! Collects the contents of attachments.

use std::collections::{HashMap, hash_map::Entry};

use crate::{
    error::Result,
    kdbx::Attachment,
    memory::{out_of_memory, push},
};

/// The contents in the order in which the document refers to them.
///
/// Every content is there once, also if many versions of an entry have it.
/// Contents with other flags count as different ones, because the flags belong
/// to the content in the file.
#[derive(Default)]
pub(super) struct Contents<'d> {
    list: Vec<Attachment>,
    by_content: HashMap<(u8, &'d [u8]), usize>,
    /// Contents that were seen before at the same place in memory. That is
    /// the usual case for the history of an entry, and it saves looking at the
    /// bytes again.
    by_address: HashMap<(u8, usize), usize>,
}

impl<'d> Contents<'d> {
    /// The number for a content.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn number(&mut self, attachment: &'d Attachment) -> Result<usize> {
        let flags = attachment.flags();
        let address = (flags, attachment.address());
        if let Some(number) = self.by_address.get(&address) {
            return Ok(*number);
        }
        self.by_address.try_reserve(1).map_err(out_of_memory)?;
        self.by_content.try_reserve(1).map_err(out_of_memory)?;
        let content = (flags, attachment.data().expose());
        let number = match self.by_content.entry(content) {
            Entry::Occupied(place) => *place.get(),
            Entry::Vacant(place) => {
                push(&mut self.list, attachment.clone())?;
                *place.insert(self.list.len().saturating_sub(1))
            }
        };
        self.by_address.insert(address, number);
        Ok(number)
    }

    /// How many contents there are.
    pub(super) fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn into_list(self) -> Vec<Attachment> {
        self.list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretBytes;

    #[test]
    fn equal_contents_with_equal_flags_have_one_number() {
        let new = |text: &str, protected| {
            Attachment::new(SecretBytes::from(text.as_bytes().to_vec()), protected)
        };
        let all = [
            new("a", false),
            new("b", false),
            new("a", false),
            new("a", true),
            new("", false),
        ];
        let shared = all[3].clone();
        let mut contents = Contents::default();
        let numbers = [0, 1, 2, 3, 4].map(|index| contents.number(&all[index]).unwrap());
        assert_eq!(numbers, [0, 1, 0, 2, 3]);
        assert_eq!(contents.number(&shared), Ok(2));
        let list = contents.into_list();
        assert_eq!(
            list,
            [
                new("a", false),
                new("b", false),
                new("a", true),
                new("", false)
            ]
        );
        assert!(list[2].shares_content_with(&shared));
    }
}
