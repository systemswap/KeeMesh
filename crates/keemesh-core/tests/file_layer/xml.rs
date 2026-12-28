//! A plain XML tree. It keeps every element, attribute and text, so nothing
//! can get lost unnoticed.

use quick_xml::{Reader, XmlVersion, events::Event};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) text: String,
    pub(crate) children: Vec<Node>,
}

impl Node {
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        let found = self.attrs.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    pub(crate) fn flag(&self, name: &str) -> bool {
        self.attr(name)
            .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    }

    pub(crate) fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    pub(crate) fn child_text(&self, name: &str) -> &str {
        self.child(name).map_or("", |child| child.text.as_str())
    }

    /// Calls `f` for every node in document order.
    pub(crate) fn visit_mut(&mut self, f: &mut dyn FnMut(&mut Node)) {
        f(self);
        for child in &mut self.children {
            child.visit_mut(f);
        }
    }

    /// All nodes with this name in document order.
    pub(crate) fn all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        if self.name == name {
            out.push(self);
        }
        for child in &self.children {
            child.all(name, out);
        }
    }

    /// The value of a field of an entry.
    pub(crate) fn field(&self, key: &str) -> &str {
        let strings = self.children.iter().filter(|child| child.name == "String");
        strings
            .filter(|child| child.child_text("Key") == key)
            .map(|child| child.child_text("Value"))
            .next()
            .unwrap_or_default()
    }
}

/// Parses a document. White space between elements is dropped.
pub(crate) fn parse(xml: &[u8]) -> Node {
    let mut reader = Reader::from_reader(xml);
    let mut stack = vec![Node::default()];
    loop {
        let event = reader.read_event().expect("well-formed XML");
        let top = stack.last_mut().expect("balanced");
        match event {
            Event::Eof => break,
            Event::Start(tag) => stack.push(open(&tag)),
            Event::Empty(tag) => top.children.push(open(&tag)),
            Event::End(_) => {
                let mut node = stack.pop().expect("balanced");
                if !node.children.is_empty() && node.text.trim().is_empty() {
                    node.text.clear();
                }
                stack.last_mut().expect("balanced").children.push(node);
            }
            Event::Text(text) => top
                .text
                .push_str(&text.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(text) => top
                .text
                .push_str(&text.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(name) => {
                let character = name.resolve_char_ref().expect("character reference");
                let name = name.xml_content(XmlVersion::Implicit1_0);
                top.text.push(match (character, &*name) {
                    (Some(character), _) => character,
                    (None, "amp") => '&',
                    (None, "lt") => '<',
                    (None, "gt") => '>',
                    (None, "quot") => '"',
                    (None, "apos") => '\'',
                    (None, other) => panic!("unknown entity {other}"),
                });
            }
            _ => {}
        }
    }
    assert_eq!(stack.len(), 1, "the document ends inside an element");
    stack.remove(0).children.pop().expect("a root element")
}

fn open(tag: &quick_xml::events::BytesStart<'_>) -> Node {
    let attrs = tag.attributes().map(|attr| {
        let attr = attr.expect("attribute");
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .expect("attribute");
        (attr.key.as_ref().to_string(), value.into_owned())
    });
    Node {
        name: tag.name().as_ref().to_string(),
        attrs: attrs.collect(),
        ..Node::default()
    }
}

/// Writes the tree without any layout. Carriage returns are written as
/// references, because a parser would turn a literal one into a line feed.
pub(crate) fn write(node: &Node) -> Vec<u8> {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>");
    write_node(node, &mut out);
    out.into_bytes()
}

fn write_node(node: &Node, out: &mut String) {
    out.push('<');
    out.push_str(&node.name);
    for (key, value) in &node.attrs {
        out.push_str(&format!(" {key}=\""));
        escape(value, out);
        out.push('"');
    }
    out.push('>');
    escape(&node.text, out);
    for child in &node.children {
        write_node(child, out);
    }
    out.push_str(&format!("</{}>", node.name));
}

fn escape(text: &str, out: &mut String) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#xD;"),
            other => out.push(other),
        }
    }
}
