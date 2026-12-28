//! The prefixes of names (Namespaces in XML 1.0, third edition).
//!
//! The format itself uses none. Content of other programs can, and a prefix
//! that nobody declares makes the whole document unreadable for the original
//! and for every other program that knows namespaces. The declaration can stand
//! at an element far outside: moved into another group, the content would lose
//! it. The reader therefore gives everything that it keeps the declarations it
//! needs, and a document in which one is missing is refused like any other that
//! is no XML. As every file is read once more before it counts as saved, this
//! program cannot write such a document either.
//!
//! Names without a prefix stay as they are. The original looks at names only,
//! whatever the default namespace is.

use std::{borrow::Cow, collections::HashMap};

use super::{
    chars::is_name,
    tokens::{RawAttribute, Tag, Text, demand},
};
use crate::{
    error::Result,
    memory::{out_of_memory, push},
};

/// The prefix that every document has without a declaration.
const XML: &str = "xml";
const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
/// The prefix of declarations. Alone it declares the namespace of names without
/// a prefix.
const DECLARATION: &str = "xmlns";
const DECLARATION_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

/// The declaration of a prefix.
#[derive(Clone, Copy)]
pub(super) struct Declaration<'a> {
    /// The depth of the element at which it stands.
    pub(super) depth: u64,
    pub(super) attribute: RawAttribute<'a>,
    /// Two declarations have the same number if they name the same namespace.
    namespace: usize,
}

/// The declarations that hold at one place of the document.
///
/// Every step takes the same time however many there are: a document can have
/// millions of them.
#[derive(Default)]
pub(super) struct Namespaces<'a> {
    /// The declarations of each prefix, the innermost one last.
    valid: HashMap<&'a str, Vec<Declaration<'a>>>,
    /// The prefixes with the depth of their declarations, in the order of the
    /// document.
    declared: Vec<(u64, &'a str)>,
    /// The numbers of the namespaces. Comparing long names again and again
    /// would take hours.
    numbers: HashMap<Cow<'a, str>, usize>,
}

/// Takes a name apart into prefix and local part [7].
fn split(name: &str) -> Result<(Option<&str>, &str)> {
    let Some((prefix, local)) = name.split_once(':') else {
        return Ok((None, name));
    };
    demand(is_name(prefix) && is_name(local) && !local.contains(':'))?;
    Ok((Some(prefix), local))
}

impl<'a> Namespaces<'a> {
    /// Checks the names of a start tag and adds the declarations that it needs
    /// from outside. The tags have to come in the order of the document, each
    /// with its depth.
    ///
    /// # Errors
    ///
    /// [`crate::error::Damage::Xml`] if a prefix is not declared, a declaration
    /// is not allowed or two attributes are the same.
    pub(super) fn enter(&mut self, tag: &mut Tag<'a>) -> Result<()> {
        let is_plain = |name: &str| !name.contains(':') && name != DECLARATION;
        let mut names = tag.attributes.iter().map(|attribute| attribute.name);
        if is_plain(tag.name) && names.all(is_plain) {
            return Ok(());
        }
        for attribute in &tag.attributes {
            match split(attribute.name)? {
                (Some(DECLARATION), prefix) => self.declare(prefix, *attribute, tag.depth)?,
                (None, DECLARATION) => {
                    let namespace = attribute.value()?;
                    demand(!is_reserved(namespace.as_str()))?;
                }
                (Some(XML), "space") => {
                    let value = attribute.value()?;
                    demand(matches!(value.as_str(), "default" | "preserve"))?;
                }
                _ => {}
            }
        }
        let mut outside = Vec::new();
        self.look_up(tag.name, tag.depth, &mut outside)?;
        let mut attributes = Vec::new();
        for attribute in &tag.attributes {
            let (_, local) = split(attribute.name)?;
            if let Some(namespace) = self.look_up(attribute.name, tag.depth, &mut outside)? {
                push(&mut attributes, (local, namespace))?;
            }
        }
        // The same name in the same namespace is the same attribute, whatever
        // the prefixes are.
        attributes.sort_unstable();
        demand(attributes.is_sorted_by(|left, right| left < right))?;

        outside.sort_unstable_by_key(|declaration| declaration.attribute.name);
        outside.dedup_by_key(|declaration| declaration.attribute.name);
        tag.outside = outside;
        Ok(())
    }

    /// Forgets the declarations of the element at this depth, which ends here.
    pub(super) fn leave(&mut self, depth: u64) {
        while let Some((_, prefix)) = self.declared.pop_if(|(own, _)| *own == depth) {
            if let Some(declarations) = self.valid.get_mut(prefix) {
                declarations.pop();
            }
        }
    }

    fn declare(&mut self, prefix: &'a str, attribute: RawAttribute<'a>, depth: u64) -> Result<()> {
        let value = attribute.value()?;
        if prefix == XML {
            return demand(value.as_str() == XML_NAMESPACE);
        }
        demand(prefix != DECLARATION && !value.as_str().is_empty())?;
        demand(!is_reserved(value.as_str()))?;
        let value = match value {
            Text::Borrowed(value) => Cow::Borrowed(value),
            Text::Built(value) => {
                let mut copy = String::new();
                let value = value.expose();
                copy.try_reserve_exact(value.len()).map_err(out_of_memory)?;
                copy.push_str(value);
                Cow::Owned(copy)
            }
        };
        self.numbers.try_reserve(1).map_err(out_of_memory)?;
        let next = self.numbers.len();
        let namespace = *self.numbers.entry(value).or_insert(next);
        self.valid.try_reserve(1).map_err(out_of_memory)?;
        let declaration = Declaration {
            depth,
            attribute,
            namespace,
        };
        push(self.valid.entry(prefix).or_default(), declaration)?;
        push(&mut self.declared, (depth, prefix))
    }

    /// The number of the namespace of a name with a prefix that has to be
    /// declared. Notes the declaration if it stands outside.
    fn look_up(
        &self,
        name: &str,
        depth: u64,
        outside: &mut Vec<Declaration<'a>>,
    ) -> Result<Option<usize>> {
        let (Some(prefix), _) = split(name)? else {
            return Ok(None);
        };
        if matches!(prefix, XML | DECLARATION) {
            return Ok(None);
        }
        let declarations = self.valid.get(prefix);
        let declaration = declarations.and_then(|declarations| declarations.last());
        let Some(declaration) = declaration else {
            return demand(false).map(|()| None);
        };
        if declaration.depth < depth {
            push(outside, *declaration)?;
        }
        Ok(Some(declaration.namespace))
    }
}

/// Whether a namespace can only belong to a prefix with a fixed meaning.
fn is_reserved(namespace: &str) -> bool {
    matches!(namespace, XML_NAMESPACE | DECLARATION_NAMESPACE)
}

#[cfg(test)]
mod tests {
    use super::{super::tokens::*, *};
    use crate::error::{Damage, Error};

    /// Reads a document to its end and shows for every start tag the
    /// declarations that it needs from outside.
    fn outside(document: &str) -> Result<Vec<String>> {
        let mut tokens = Tokens::new(document.as_bytes(), u64::MAX)?;
        let mut shown = Vec::new();
        loop {
            match tokens.next()? {
                Token::Open(tag) => {
                    for Declaration { attribute, .. } in &tag.outside {
                        let value = attribute.value()?;
                        shown.push(format!(
                            "{} {}={}",
                            tag.name,
                            attribute.name,
                            value.as_str()
                        ));
                    }
                }
                Token::End => return Ok(shown),
                _ => {}
            }
        }
    }

    #[test]
    fn finds_the_declarations_outside() {
        for (document, expected) in [
            ("<a xmlns='u'><b/></a>", &[][..]),
            ("<x:a xmlns:x='u' x:b='1'/>", &[]),
            ("<a x:b='1' xmlns:x='u'/>", &[]),
            ("<a xmlns:x='u'><x:b/></a>", &["x:b xmlns:x=u"]),
            ("<a xmlns:x='u'><b x:c='1' x:d='1'/></a>", &["b xmlns:x=u"]),
            (
                "<a xmlns:y='&amp;' xmlns:x='u'><c><b x:c='1' y:c='1'/></c></a>",
                &["b xmlns:x=u", "b xmlns:y=&"],
            ),
            // The innermost one counts, and only up to the end of its element.
            (
                "<a xmlns:x='1'><b xmlns:x='2'><x:c/></b><x:d/></a>",
                &["x:c xmlns:x=2", "x:d xmlns:x=1"],
            ),
            ("<a xmlns:x='1'><x:b xmlns:x='2'/></a>", &[]),
            ("<a xml:lang='de' xml:space='preserve'><xml:b/></a>", &[]),
            ("<a xmlns:xml='http://www.w3.org/XML/1998/namespace'/>", &[]),
            ("<a xmlns:xmlx='u' xmlx:b='1' xmlx='2'/>", &[]),
            ("<a xmlns:x='u' xmlns:y='u' x:b='1' y:c='1' b='1'/>", &[]),
        ] {
            let expected = expected.iter().map(|&text| text.to_owned()).collect();
            assert_eq!(outside(document), Ok(expected), "{document}");
        }
    }

    /// The original refuses each of these documents.
    #[test]
    fn refuses_wrong_prefixes() {
        for document in [
            "<x:a/>",
            "<a x:b='1'/>",
            "<a><b xmlns:x='u'/><x:c/></a>",
            "<a><b xmlns:x='u'></b><c x:d='1'/></a>",
            "<x:a:b xmlns:x='u'/>",
            "<:a/>",
            "<a: xmlns:a='u'/>",
            "<x:1 xmlns:x='u'/>",
            "<a :b='1'/>",
            "<a xmlns:='u'/>",
            "<a xmlns:x=''/>",
            "<a xmlns:xml='u'/>",
            "<a xmlns:xmlns='u'/>",
            "<a xmlns:x='http://www.w3.org/XML/1998/namespace'/>",
            "<a xmlns='http://www.w3.org/2000/xmlns/'/>",
            "<a xml:space='x'/>",
            "<a xmlns:x='u' xmlns:y='&#117;' x:b='1' y:b='2'/>",
        ] {
            assert_eq!(
                outside(document),
                Err(Error::Damaged(Damage::Xml)),
                "{document}"
            );
        }
    }

    /// Many declarations and many names that need them must not multiply.
    #[test]
    fn many_prefixes_take_no_time() {
        let numbers = 0..50_000;
        let declarations: String = numbers
            .clone()
            .map(|n| format!(" xmlns:x{n}='u'"))
            .collect();
        let uses: String = numbers.map(|n| format!(" x{n}:a{n}='1'")).collect();
        let document = format!("<a{declarations}><b{uses}/></a>");
        assert_eq!(outside(&document).unwrap().len(), 50_000);
    }
}
