//! Content that this program does not know.

use core::fmt;
use std::sync::Arc;

use crate::{
    error::Result,
    kdbx::Attachment,
    memory::{copy_each, out_of_memory, push},
    secret::{SecretBytes, SecretText, SharedText},
};

/// What a file contains at one place of the database that this program has no
/// name for: elements and attributes of a newer version of the format or of
/// another program.
///
/// It stays with the object at which it was found and is written back when
/// the database is saved (KDBX-04, KDBX-05). It may contain anything, also
/// secrets, so the debug output shows only how much there is.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unknown(Option<Box<Parts>>);

/// What an object without unknown content has.
pub(crate) static NOTHING: Unknown = Unknown(None);

#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Parts {
    /// Attributes of the object itself.
    attributes: Attributes,
    /// Attributes of single values of the object, with the name of the value,
    /// in the order of these names. An object has only a few values with
    /// different names, but a value can have any number of attributes.
    value_attributes: Vec<(SharedText, Attributes)>,
    /// Elements inside the object, one after the other.
    content: Vec<Part>,
}

/// An attribute with its value.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Attribute {
    pub(crate) name: SharedText,
    pub(crate) value: SharedText,
}

impl Attribute {
    fn name(&self) -> &str {
        self.name.expose()
    }
}

/// The attributes of one element: each name once, in the order of the names.
///
/// XML gives the order of attributes no meaning, and it forbids to repeat one.
/// With a fixed order two files that say the same are equal, and what is
/// written from the list is always XML.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Attributes(Vec<Attribute>);

impl Attributes {
    /// The attributes of a list in any order. If one occurs again, the last one
    /// counts, as with repeated elements.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn new(list: Vec<Attribute>) -> Result<Self> {
        let mut attributes = Self(list);
        attributes.settle()?;
        Ok(attributes)
    }

    /// A copy that reports a lack of memory.
    fn copy(&self) -> Result<Self> {
        let copy = |attribute: &Attribute| Ok(attribute.clone());
        copy_each(&self.0, copy).map(Self)
    }

    /// The attributes in the order of their names.
    pub(crate) fn as_slice(&self) -> &[Attribute] {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value of an attribute.
    pub(crate) fn get(&self, name: &str) -> Option<&SharedText> {
        let index = self.0.binary_search_by(|own| own.name().cmp(name)).ok()?;
        self.0.get(index).map(|attribute| &attribute.value)
    }

    /// Takes an attribute out of the list.
    pub(crate) fn remove(&mut self, name: &str) {
        self.0.retain(|attribute| attribute.name() != name);
    }

    /// Sorts the list and removes attributes that occur again behind the same
    /// name. Returns how many.
    fn settle(&mut self) -> Result<u64> {
        let list = &mut self.0;
        if list.is_sorted_by(|left, right| left.name() < right.name()) {
            return Ok(0);
        }
        // The last one of each name has to come first, and only the place in
        // the list says which one that is.
        let mut numbered: Vec<(usize, Attribute)> = Vec::new();
        numbered
            .try_reserve_exact(list.len())
            .map_err(out_of_memory)?;
        numbered.extend(list.drain(..).enumerate());
        numbered.sort_unstable_by(|(place, left), (other_place, right)| {
            let names = left.name().cmp(right.name());
            names.then(other_place.cmp(place))
        });
        let before = numbered.len();
        numbered.dedup_by(|(_, next), (_, kept)| next.name() == kept.name());
        let removed = before.saturating_sub(numbered.len());
        list.extend(numbered.into_iter().map(|(_, attribute)| attribute));
        Ok(u64::try_from(removed).unwrap_or(u64::MAX))
    }
}

/// A piece of unknown content.
///
/// The pieces of nested elements follow each other in one list. A tree would
/// need recursion to be copied, compared and released, and its depth comes
/// from the file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// An element begins. It ends at the [`Part::Close`] that belongs to it.
    Open {
        name: SharedText,
        attributes: Attributes,
    },
    /// An element begins that refers to the content of an attachment by its
    /// number. Every file has numbers of its own, so the content is kept in
    /// place of the number. The attributes are the other ones. Behind it are a
    /// text, if the element has one, and the [`Part::Close`].
    Reference {
        attributes: Attributes,
        content: Attachment,
    },
    Text(SharedText),
    /// A complete element with a protected value. If it also refers to the
    /// content of an attachment, the content is kept in place of the number, as
    /// in [`Part::Reference`].
    Protected {
        name: SharedText,
        attributes: Attributes,
        value: Arc<SecretBytes>,
        content: Option<Attachment>,
    },
    Close,
}

impl Part {
    /// A copy that reports a lack of memory.
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(match self {
            Self::Open { name, attributes } => Self::Open {
                name: name.clone(),
                attributes: attributes.copy()?,
            },
            Self::Reference {
                attributes,
                content,
            } => Self::Reference {
                attributes: attributes.copy()?,
                content: content.clone(),
            },
            Self::Text(text) => Self::Text(text.clone()),
            Self::Protected {
                name,
                attributes,
                value,
                content,
            } => Self::Protected {
                name: name.clone(),
                attributes: attributes.copy()?,
                value: value.clone(),
                content: content.clone(),
            },
            Self::Close => Self::Close,
        })
    }
}

impl Unknown {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        let Some(parts) = &self.0 else {
            return Ok(Self::default());
        };
        let copy = |(value, attributes): &(SharedText, Attributes)| {
            Ok((value.clone(), attributes.copy()?))
        };
        Ok(Self(Some(Box::new(Parts {
            attributes: parts.attributes.copy()?,
            value_attributes: copy_each(&parts.value_attributes, copy)?,
            content: copy_each(&parts.content, Part::copy)?,
        }))))
    }

    /// Whether there is nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) fn attributes(&self) -> &[Attribute] {
        self.0
            .as_ref()
            .map_or(&[], |parts| parts.attributes.as_slice())
    }

    /// The attributes of the value with this name.
    pub(crate) fn value_attributes(&self, name: &str) -> &[Attribute] {
        let all = self
            .0
            .as_ref()
            .map_or(&[][..], |parts| &parts.value_attributes);
        let mut all = all.iter();
        all.find(|(value, _)| value.expose() == name)
            .map_or(&[], |(_, attributes)| attributes.as_slice())
    }

    /// The attributes of all values that have any, in the order of the names
    /// of the values.
    pub(crate) fn all_value_attributes(
        &self,
    ) -> impl Iterator<Item = (&SharedText, &[Attribute])> + Clone {
        let all = self.0.iter().flat_map(|parts| &parts.value_attributes);
        all.map(|(value, attributes)| (value, attributes.as_slice()))
    }

    pub(crate) fn content(&self) -> &[Part] {
        self.0.as_ref().map_or(&[], |parts| &parts.content)
    }

    /// The pieces of the content, to be replaced by others.
    pub(crate) fn content_mut(&mut self) -> &mut [Part] {
        self.0.as_mut().map_or(&mut [], |parts| &mut parts.content)
    }

    /// Adds an attribute of the object itself. The object is only complete
    /// when [`Unknown::settle`] was called behind the last one.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn add_attribute(&mut self, attribute: Attribute) -> Result<()> {
        push(&mut self.parts().attributes.0, attribute)
    }

    /// Sets the attributes of the value with this name in place of those it
    /// had before.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn set_value_attributes(
        &mut self,
        value: SharedText,
        attributes: Attributes,
    ) -> Result<()> {
        if attributes.is_empty() {
            self.remove_value_attributes(value.expose());
            return Ok(());
        }
        let all = &mut self.parts().value_attributes;
        match all.binary_search_by(|(other, _)| other.expose().cmp(value.expose())) {
            Ok(index) => {
                if let Some((_, own)) = all.get_mut(index) {
                    *own = attributes;
                }
            }
            Err(index) => {
                all.try_reserve(1).map_err(out_of_memory)?;
                all.insert(index, (value, attributes));
            }
        }
        Ok(())
    }

    /// Removes the attribute with this name from every value that has it.
    pub(crate) fn remove_from_values(&mut self, attribute: &str) {
        let Some(parts) = &mut self.0 else { return };
        parts.value_attributes.retain_mut(|(_, attributes)| {
            attributes.remove(attribute);
            !attributes.is_empty()
        });
        if **parts == Parts::default() {
            self.0 = None;
        }
    }

    /// Removes the attributes of the value with this name.
    pub(crate) fn remove_value_attributes(&mut self, name: &str) {
        let Some(parts) = &mut self.0 else { return };
        parts
            .value_attributes
            .retain(|(value, _)| value.expose() != name);
        if **parts == Parts::default() {
            self.0 = None;
        }
    }

    /// Adds a piece of content at the end. As for
    /// [`Unknown::add_attribute`], the object is only complete behind
    /// [`Unknown::settle`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn add_content(&mut self, part: Part) -> Result<()> {
        push(&mut self.parts().content, part)
    }

    /// Removes the elements with this name that are directly in the object, with
    /// everything in them. References to attachments are never among them.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn remove_elements(&mut self, name: &str) -> Result<()> {
        let Some(parts) = &mut self.0 else {
            return Ok(());
        };
        // Number of open elements, and whether the outermost one goes.
        let (mut depth, mut is_gone) = (0u64, false);
        parts.content.retain(|part| {
            let own = match part {
                Part::Open { name, .. } | Part::Protected { name, .. } => name.expose(),
                Part::Reference { .. } | Part::Text(_) | Part::Close => "",
            };
            if depth == 0 {
                is_gone = own == name;
            }
            match part {
                Part::Open { .. } | Part::Reference { .. } => depth = depth.saturating_add(1),
                Part::Close => depth = depth.saturating_sub(1),
                Part::Text(_) | Part::Protected { .. } => {}
            }
            !is_gone
        });
        join_texts(&mut parts.content)?;
        if **parts == Parts::default() {
            self.0 = None;
        }
        Ok(())
    }

    /// Brings everything that was added into the form in which it is found
    /// again in the next file: every attribute of the object once, and one
    /// text in place of several beside each other. Returns how many attributes
    /// are gone because there was a later one with the same name.
    ///
    /// An object of which there can be only one can stand in a file several
    /// times and collects the attributes of all of them. They are put in order
    /// at the end and not one by one, because there can be millions.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn settle(&mut self) -> Result<u64> {
        let Some(parts) = &mut self.0 else {
            return Ok(0);
        };
        join_texts(&mut parts.content)?;
        parts.attributes.settle()
    }

    fn parts(&mut self) -> &mut Box<Parts> {
        self.0.get_or_insert_default()
    }
}

/// Makes one text of several beside each other.
fn join_texts(content: &mut Vec<Part>) -> Result<()> {
    let is_text = |part: &Part| matches!(part, Part::Text(_));
    let mut pairs = content.iter().zip(content.iter().skip(1));
    if !pairs.any(|(part, next)| is_text(part) && is_text(next)) {
        return Ok(());
    }
    let mut joined = Vec::new();
    joined
        .try_reserve_exact(content.len())
        .map_err(out_of_memory)?;
    let mut texts: Vec<SharedText> = Vec::new();
    for part in content.drain(..) {
        match part {
            Part::Text(text) => push(&mut texts, text)?,
            other => {
                joined.extend(join(&mut texts)?.map(Part::Text));
                joined.push(other);
            }
        }
    }
    joined.extend(join(&mut texts)?.map(Part::Text));
    joined.shrink_to_fit();
    *content = joined;
    Ok(())
}

/// One text of all in the list, which is empty afterwards.
fn join(texts: &mut Vec<SharedText>) -> Result<Option<SharedText>> {
    if texts.len() < 2 {
        return Ok(texts.pop());
    }
    let mut all = SecretBytes::new();
    for text in texts.drain(..) {
        all.extend(text.expose().as_bytes())?;
    }
    Ok(SecretText::from_utf8(all).map(SharedText::from))
}

impl fmt::Debug for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let elements = self
            .content()
            .iter()
            .filter(|part| !matches!(part, Part::Text(_) | Part::Close))
            .count();
        let attributes = self.0.as_ref().map_or(0, |parts| {
            let of_values = parts.value_attributes.iter();
            of_values.fold(parts.attributes.0.len(), |sum, (_, attributes)| {
                sum.saturating_add(attributes.0.len())
            })
        });
        write!(f, "Unknown({elements} elements, {attributes} attributes)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(name: &str, value: &str) -> Attribute {
        Attribute {
            name: SharedText::from(name),
            value: SharedText::from(value),
        }
    }

    fn attributes(all: &[(&str, &str)]) -> Attributes {
        let all = all.iter().map(|(name, value)| attribute(name, value));
        Attributes::new(all.collect()).unwrap()
    }

    fn unknown(all: &[(&str, &str)], content: &[Part]) -> Unknown {
        let mut unknown = Unknown::default();
        for (name, value) in all {
            unknown.add_attribute(attribute(name, value)).unwrap();
        }
        for part in content {
            unknown.add_content(part.clone()).unwrap();
        }
        unknown
    }

    fn open(name: &str) -> Part {
        Part::Open {
            name: name.into(),
            attributes: Attributes::default(),
        }
    }

    #[test]
    fn nothing_takes_no_memory_and_is_equal() {
        let mut unknown = Unknown::default();
        let mut set = |name: &str, all: &[(&str, &str)]| {
            let set = unknown.set_value_attributes(name.into(), attributes(all));
            set.unwrap();
            unknown.clone()
        };
        assert!(set("Name", &[]).is_empty());
        assert_eq!(size_of::<Unknown>(), size_of::<usize>());
        let some = set("Name", &[("a", "b")]);
        assert!(!some.is_empty());
        assert_eq!(some.value_attributes("Name").len(), 1);
        assert!(some.value_attributes("Notes").is_empty());
        assert_eq!(set("Name", &[("c", "d")]).value_attributes("Name").len(), 1);
        assert_eq!(set("Name", &[]), Unknown::default());
    }

    #[test]
    fn a_repeated_attribute_has_its_last_value() {
        let mut found = unknown(
            &[("b", "1"), ("a", "2"), ("b", "3"), ("c", "4"), ("b", "5")],
            &[],
        );
        assert_eq!(found.settle(), Ok(2));
        let expected = [("a", "2"), ("b", "5"), ("c", "4")];
        assert!(found.attributes() == expected.map(|(name, value)| attribute(name, value)));
        assert_eq!(found.settle(), Ok(0));

        let mut all = attributes(&expected);
        assert_eq!(all.get("b"), Some(&"5".into()));
        assert_eq!(all.get("d"), None);
        all.remove("b");
        assert!(all == attributes(&[("c", "4"), ("a", "2")]));
    }

    #[test]
    fn the_order_of_attributes_makes_no_difference() {
        let (one, other) = ([("a", "1"), ("b", "2")], [("b", "2"), ("a", "1")]);
        assert!(attributes(&one) == attributes(&other));
        let settled = |all: &[(&str, &str)]| {
            let mut unknown = unknown(all, &[]);
            unknown.settle().unwrap();
            for name in [all[0].0, all[1].0] {
                let attributes = attributes(all);
                unknown
                    .set_value_attributes(name.into(), attributes)
                    .unwrap();
            }
            unknown
        };
        assert_eq!(settled(&one), settled(&other));
        assert_ne!(settled(&one), settled(&[("a", "1"), ("b", "3")]));
    }

    #[test]
    fn texts_beside_each_other_are_one() {
        let text = |text: &str| Part::Text(text.into());
        let mut found = unknown(
            &[],
            &[
                text("a"),
                text(" b"),
                open("x"),
                text("c"),
                Part::Close,
                text("ä"),
                text("€"),
                text("d"),
            ],
        );
        assert_eq!(found.settle(), Ok(0));
        let expected = [text("a b"), open("x"), text("c"), Part::Close, text("ä€d")];
        assert!(found.content() == expected);
    }

    #[test]
    fn debug_output_shows_only_how_much_there_is() {
        let secret = || SharedText::from("secret");
        let attributes = || attributes(&[("secret", "secret")]);
        let unknown = unknown(
            &[("secret", "secret")],
            &[
                Part::Open {
                    name: secret(),
                    attributes: attributes(),
                },
                Part::Text(secret()),
                Part::Close,
                Part::Reference {
                    attributes: attributes(),
                    content: Attachment::new(SecretBytes::from(b"secret".to_vec()), false),
                },
                Part::Close,
                Part::Protected {
                    name: secret(),
                    attributes: attributes(),
                    value: Arc::new(SecretBytes::from(b"secret".to_vec())),
                    content: None,
                },
            ],
        );
        let shown = format!("{unknown:?} {unknown:#?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("3 elements, 1 attributes"), "{shown}");
    }
}
