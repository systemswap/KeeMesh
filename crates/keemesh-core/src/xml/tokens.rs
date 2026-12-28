//! Takes a document apart into tags and text, and refuses what is not XML.
//!
//! The parser underneath finds the borders between the parts and checks that
//! start and end tags match. It does not check everything that makes a
//! document well-formed: a control character, an ampersand in the wrong place
//! or a second root element pass it. Everything it passes is therefore checked
//! here. A document that other programs refuse must not be opened, changed
//! and saved by this one.

use quick_xml::{Reader, events::Event};

use super::{
    chars::{append_with_line_ends, are_allowed, is_blank, is_name, is_space, referenced},
    namespaces::{Declaration, Namespaces},
    weight::{self, Budget},
};
use crate::{
    error::{Damage, Error, Result},
    kdbx::{LimitKind, MAX_ELEMENT_DEPTH, check, check_tag_name},
    memory::{out_of_memory, push},
    secret::{SecretBytes, SharedText},
};

/// A part of a document.
pub(super) enum Token<'a> {
    /// The start of an element.
    Open(Tag<'a>),
    /// A piece of the text of the element that is open. Text between two tags
    /// can come in several pieces.
    Text(Piece<'a>),
    /// The end of the element that was opened last.
    Close,
    /// The end of the document.
    End,
}

/// The start tag of an element.
pub(super) struct Tag<'a> {
    pub(super) name: &'a str,
    pub(super) attributes: Vec<RawAttribute<'a>>,
    /// How many elements are open with this one.
    pub(super) depth: u64,
    /// The declarations of prefixes in the names of this tag that stand at
    /// elements around this one, each once.
    pub(super) outside: Vec<Declaration<'a>>,
}

impl<'a> Tag<'a> {
    /// The declarations that the names of this tag need and that stand outside
    /// of the element at this depth.
    pub(super) fn declarations_outside(
        &self,
        depth: u64,
    ) -> impl Iterator<Item = &RawAttribute<'a>> {
        let outside = self.outside.iter();
        let outside = outside.filter(move |declaration| declaration.depth < depth);
        outside.map(|declaration| &declaration.attribute)
    }
}

/// An attribute whose value is still written as in the document.
#[derive(Clone, Copy)]
pub(super) struct RawAttribute<'a> {
    pub(super) name: &'a str,
    value: &'a str,
}

/// A piece of text.
#[derive(Clone, Copy)]
pub(super) enum Piece<'a> {
    /// Text without references. Its line ends are still those of the file.
    Plain(&'a str),
    /// The character that a reference stands for.
    Character(char),
}

/// A text of the document, borrowed from there if it stands there as it is.
pub(super) enum Text<'a> {
    Borrowed(&'a str),
    Built(SharedText),
}

/// The document from its start to its end.
pub(super) struct Tokens<'a> {
    source: &'a str,
    reader: Reader<&'a [u8]>,
    depth: u64,
    place: Place,
    namespaces: Namespaces<'a>,
    /// Most memory for the content of the document. The attributes of an
    /// element are taken apart before the content is counted, and there can be
    /// millions of them in one element.
    maximum: u64,
}

/// Where the reader is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In front of the root element, and no document type was there.
    Start,
    /// In front of the root element, behind a document type.
    BehindDocumentType,
    /// In the root element.
    Root,
    /// Behind the root element.
    Finish,
}

fn malformed() -> Error {
    Error::Damaged(Damage::Xml)
}

/// Fails if the condition does not hold.
pub(super) fn demand(condition: bool) -> Result<()> {
    if condition { Ok(()) } else { Err(malformed()) }
}

impl<'a> Tokens<'a> {
    /// Prepares a document for reading. `maximum` is the largest weight of
    /// its content.
    ///
    /// # Errors
    ///
    /// [`Damage::Xml`] if it is not UTF-8 or contains characters that XML
    /// does not allow.
    pub(super) fn new(document: &'a [u8], maximum: u64) -> Result<Self> {
        let source = str::from_utf8(document).map_err(|_| malformed())?;
        let source = source.strip_prefix('\u{FEFF}').unwrap_or(source);
        demand(are_allowed(source))?;
        let mut reader = Reader::from_str(source);
        reader.config_mut().expand_empty_elements = true;
        Ok(Self {
            source,
            reader,
            depth: 0,
            place: Place::Start,
            namespaces: Namespaces::default(),
            maximum,
        })
    }

    /// The next part. Comments, processing instructions and a document type
    /// are passed over. A document type is never evaluated, so it can neither
    /// define an entity nor name another file.
    ///
    /// # Errors
    ///
    /// * [`Damage::Xml`] if the document is not well-formed or a name has a
    ///   prefix that is not declared,
    /// * [`Error::LimitExceeded`] if the elements are nested too deeply, have a
    ///   name that is too long or too many attributes.
    pub(super) fn next(&mut self) -> Result<Token<'a>> {
        loop {
            let start = self.position()?;
            check_tag_name(self.source.as_bytes().get(start..).unwrap_or_default())?;
            // The error of the parser can contain text of the document.
            let event = self.reader.read_event().map_err(|_| malformed())?;
            let raw = self.source.get(start..self.position()?);
            let raw = raw.ok_or_else(malformed)?;
            match event {
                Event::Start(_) | Event::Empty(_) => return self.open(raw).map(Token::Open),
                Event::End(_) => return self.close(raw),
                Event::Text(_) => {
                    // The end of a CDATA section is not allowed in a text.
                    demand(!raw.contains("]]>"))?;
                    if self.place == Place::Root {
                        return Ok(Token::Text(Piece::Plain(raw)));
                    }
                    demand(is_blank(raw))?;
                }
                Event::CData(_) => {
                    demand(self.place == Place::Root)?;
                    let text = raw
                        .strip_prefix("<![CDATA[")
                        .and_then(|raw| raw.strip_suffix("]]>"));
                    return Ok(Token::Text(Piece::Plain(text.ok_or_else(malformed)?)));
                }
                Event::GeneralRef(_) => {
                    demand(self.place == Place::Root)?;
                    let name = raw.strip_prefix('&').and_then(|raw| raw.strip_suffix(';'));
                    let character = name.and_then(referenced).ok_or_else(malformed)?;
                    return Ok(Token::Text(Piece::Character(character)));
                }
                Event::Comment(_) => {
                    let text = raw
                        .strip_prefix("<!--")
                        .and_then(|raw| raw.strip_suffix("-->"))
                        .ok_or_else(malformed)?;
                    demand(!text.contains("--") && !text.ends_with('-'))?;
                }
                Event::PI(_) => {
                    let text = raw
                        .strip_prefix("<?")
                        .and_then(|raw| raw.strip_suffix("?>"));
                    let text = text.ok_or_else(malformed)?;
                    let end = text.bytes().position(is_space).unwrap_or(text.len());
                    let name = text.get(..end).unwrap_or_default();
                    demand(is_name(name) && !name.eq_ignore_ascii_case("xml"))?;
                    // The names of instructions have no prefix (Namespaces in XML
                    // 1.0, section 7). The original refuses them like any other
                    // wrong name.
                    demand(!name.contains(':'))?;
                }
                Event::Decl(_) => {
                    demand(start == 0)?;
                    self.check_declaration(raw)?;
                }
                Event::DocType(_) => {
                    demand(self.place == Place::Start)?;
                    let text = raw.strip_prefix("<!DOCTYPE").ok_or_else(malformed)?;
                    demand(text.bytes().next().is_some_and(is_space))?;
                    self.place = Place::BehindDocumentType;
                }
                Event::Eof => {
                    demand(self.place == Place::Finish)?;
                    return Ok(Token::End);
                }
            }
        }
    }

    fn position(&self) -> Result<usize> {
        usize::try_from(self.reader.buffer_position()).map_err(|_| malformed())
    }

    fn open(&mut self, raw: &'a str) -> Result<Tag<'a>> {
        match self.place {
            Place::Start | Place::BehindDocumentType => self.place = Place::Root,
            Place::Root => {}
            Place::Finish => return Err(malformed()),
        }
        self.depth = self.depth.saturating_add(1);
        check(LimitKind::ElementDepth, self.depth, MAX_ELEMENT_DEPTH)?;
        let inner = raw
            .strip_suffix("/>")
            .or_else(|| raw.strip_suffix('>'))
            .and_then(|raw| raw.strip_prefix('<'))
            .ok_or_else(malformed)?;
        let end = inner.bytes().position(is_space).unwrap_or(inner.len());
        let (name, attributes) = inner.split_at_checked(end).ok_or_else(malformed)?;
        demand(is_name(name))?;
        let mut tag = Tag {
            name,
            attributes: split_attributes(attributes, self.maximum)?,
            depth: self.depth,
            outside: Vec::new(),
        };
        self.namespaces.enter(&mut tag)?;
        Ok(tag)
    }

    /// The end tag, or the end of an element without content, for which there
    /// is no text of its own.
    fn close(&mut self, raw: &str) -> Result<Token<'a>> {
        if !raw.is_empty() {
            let inner = raw.strip_prefix("</").and_then(|raw| raw.strip_suffix('>'));
            let name = inner.map(|inner| inner.trim_end_matches([' ', '\t', '\r', '\n']));
            demand(name.is_some_and(is_name))?;
        }
        self.namespaces.leave(self.depth);
        self.depth = self.depth.checked_sub(1).ok_or_else(malformed)?;
        if self.depth == 0 {
            self.place = Place::Finish;
        }
        Ok(Token::Close)
    }

    /// The declaration at the start of the document [23]. The document has
    /// been read as UTF-8. Another encoding in the declaration does not
    /// matter as long as there are only characters of ASCII, which mean the
    /// same nearly everywhere.
    fn check_declaration(&self, raw: &'a str) -> Result<()> {
        let text = raw
            .strip_prefix("<?xml")
            .and_then(|raw| raw.strip_suffix("?>"));
        let mut attributes =
            split_attributes(text.ok_or_else(malformed)?, self.maximum)?.into_iter();
        let version = attributes.next().filter(|first| first.name == "version");
        let minor = version.and_then(|version| version.value.strip_prefix("1."));
        demand(minor.is_some_and(|minor| {
            !minor.is_empty() && minor.bytes().all(|byte| byte.is_ascii_digit())
        }))?;
        let mut next = attributes.next();
        if let Some(encoding) = next.filter(|next| next.name == "encoding") {
            let is_utf_8 = ["utf-8", "utf8"]
                .iter()
                .any(|name| encoding.value.eq_ignore_ascii_case(name));
            demand(is_utf_8 || self.source.is_ascii())?;
            next = attributes.next();
        }
        if let Some(standalone) = next {
            demand(standalone.name == "standalone" && matches!(standalone.value, "yes" | "no"))?;
        }
        demand(attributes.next().is_none())
    }
}

/// Number of attributes up to which each is compared with each.
const FEW_ATTRIBUTES: usize = 8;

/// Takes the attributes of a tag apart [41] and checks that no name occurs
/// twice. Fails if there are more than the memory for the whole content can
/// hold.
fn split_attributes(mut rest: &str, maximum: u64) -> Result<Vec<RawAttribute<'_>>> {
    let mut attributes = Vec::new();
    let mut budget = Budget::new(maximum);
    loop {
        let from_name = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        if from_name.is_empty() {
            break;
        }
        demand(from_name.len() < rest.len())?;
        let (name, from_value) = from_name.split_once('=').ok_or_else(malformed)?;
        let name = name.trim_end_matches([' ', '\t', '\r', '\n']);
        demand(is_name(name))?;
        let from_value = from_value.trim_start_matches([' ', '\t', '\r', '\n']);
        let quote = from_value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''));
        let quote = quote.ok_or_else(malformed)?;
        let from_value = from_value.strip_prefix(quote).ok_or_else(malformed)?;
        let (value, behind) = from_value.split_once(quote).ok_or_else(malformed)?;
        check_attribute_value(value)?;
        budget.charge(weight::ATTRIBUTE)?;
        push(&mut attributes, RawAttribute { name, value })?;
        rest = behind;
    }
    if attributes.len() <= FEW_ATTRIBUTES {
        let mut others = attributes.iter();
        while let Some(attribute) = others.next() {
            demand(others.clone().all(|other| other.name != attribute.name))?;
        }
    } else {
        // Comparing each with each would take hours for a million of them.
        let mut names: Vec<&str> = Vec::new();
        names
            .try_reserve_exact(attributes.len())
            .map_err(out_of_memory)?;
        names.extend(attributes.iter().map(|attribute| attribute.name));
        names.sort_unstable();
        demand(names.is_sorted_by(|left, right| left < right))?;
    }
    Ok(attributes)
}

/// Checks the references in the value of an attribute [10].
fn check_attribute_value(value: &str) -> Result<()> {
    demand(!value.contains('<'))?;
    let mut parts = value.split('&');
    parts.next();
    for part in parts {
        let name = part.split_once(';').map(|(name, _)| name);
        demand(name.and_then(referenced).is_some())?;
    }
    Ok(())
}

impl<'a> RawAttribute<'a> {
    /// The value as the program that wrote it meant it: references are
    /// resolved, and white space that is not written as a reference becomes a
    /// blank (section 3.3.3).
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(super) fn value(&self) -> Result<Text<'a>> {
        let is_special = |byte: u8| matches!(byte, b'&' | b'\t' | b'\r' | b'\n');
        if !self.value.bytes().any(is_special) {
            return Ok(Text::Borrowed(self.value));
        }
        let mut line_ends = SecretBytes::with_capacity(self.value.len())?;
        append_with_line_ends(self.value, &mut line_ends)?;
        for byte in line_ends.expose_mut() {
            if matches!(byte, b'\t' | b'\n') {
                *byte = b' ';
            }
        }
        let mut out = SecretBytes::with_capacity(line_ends.len())?;
        // The changes above replaced ASCII characters by other ones.
        let text = str::from_utf8(line_ends.expose()).map_err(|_| malformed())?;
        let mut parts = text.split('&');
        out.extend(parts.next().unwrap_or_default().as_bytes())?;
        for part in parts {
            let (name, text) = part.split_once(';').ok_or_else(malformed)?;
            let character = referenced(name).ok_or_else(malformed)?;
            Piece::Character(character).append_to(&mut out)?;
            out.extend(text.as_bytes())?;
        }
        Text::from_bytes(&out)
    }
}

impl Piece<'_> {
    fn append_to(self, out: &mut SecretBytes) -> Result<()> {
        match self {
            Piece::Plain(text) => append_with_line_ends(text, out),
            Piece::Character(character) => {
                out.extend(character.encode_utf8(&mut [0; 4]).as_bytes())
            }
        }
    }
}

impl<'a> Text<'a> {
    fn from_bytes(bytes: &SecretBytes) -> Result<Self> {
        let text = str::from_utf8(bytes.expose()).map_err(|_| malformed())?;
        SharedText::copy_of(text).map(Text::Built)
    }

    pub(super) fn as_str(&self) -> &str {
        match self {
            Text::Borrowed(text) => text,
            Text::Built(text) => text.expose(),
        }
    }

    /// The text for the model.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(super) fn into_shared(self) -> Result<SharedText> {
        match self {
            Text::Borrowed(text) => SharedText::copy_of(text),
            Text::Built(text) => Ok(text),
        }
    }
}

/// Puts the pieces of a text together.
///
/// Most texts consist of one piece that can be used as it stands in the
/// document. Memory is needed only for the others.
#[derive(Default)]
pub(super) struct TextBuilder<'a> {
    only: Option<&'a str>,
    buffer: Option<SecretBytes>,
}

impl<'a> TextBuilder<'a> {
    pub(super) fn push(&mut self, piece: Piece<'a>) -> Result<()> {
        if self.buffer.is_none()
            && self.only.is_none()
            && let Piece::Plain(text) = piece
        {
            self.only = Some(text);
            return Ok(());
        }
        let buffer = self.buffer.get_or_insert_default();
        if let Some(first) = self.only.take() {
            Piece::Plain(first).append_to(buffer)?;
        }
        piece.append_to(buffer)
    }

    /// The text, or `None` if there is nothing but white space. The builder
    /// is empty afterwards.
    pub(super) fn take_unless_blank(&mut self) -> Result<Option<Text<'a>>> {
        let is_blank = match (self.only, &self.buffer) {
            (Some(text), _) => is_blank(text),
            (None, Some(buffer)) => buffer.expose().iter().copied().all(is_space),
            (None, None) => true,
        };
        let text = core::mem::take(self);
        if is_blank {
            Ok(None)
        } else {
            text.finish().map(Some)
        }
    }

    /// The text.
    pub(super) fn finish(self) -> Result<Text<'a>> {
        match (self.only, self.buffer) {
            (Some(text), _) if !text.contains('\r') => Ok(Text::Borrowed(text)),
            (Some(text), _) => {
                let mut buffer = SecretBytes::with_capacity(text.len())?;
                append_with_line_ends(text, &mut buffer)?;
                Text::from_bytes(&buffer)
            }
            (None, Some(buffer)) => Text::from_bytes(&buffer),
            (None, None) => Ok(Text::Borrowed("")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the parts in a form that is easy to compare: `<name a=1>`,
    /// texts in quotes, `/`.
    fn parts(document: &str) -> Result<String> {
        let mut tokens = Tokens::new(document.as_bytes(), u64::MAX)?;
        let mut shown = String::new();
        let mut text = TextBuilder::default();
        loop {
            let token = tokens.next()?;
            if let Token::Text(piece) = token {
                text.push(piece)?;
                continue;
            }
            let built = core::mem::take(&mut text).finish()?;
            if !built.as_str().is_empty() {
                shown.push_str(&format!("{:?}", built.as_str()));
            }
            match token {
                Token::Open(tag) => {
                    shown.push_str(&format!("<{}", tag.name));
                    for attribute in &tag.attributes {
                        let value = attribute.value()?;
                        shown.push_str(&format!(" {}={:?}", attribute.name, value.as_str()));
                    }
                    shown.push('>');
                }
                Token::Close => shown.push('/'),
                Token::End => return Ok(shown),
                Token::Text(_) => {}
            }
        }
    }

    #[test]
    fn takes_a_document_apart() {
        for (document, expected) in [
            ("<a/>", "<a>/"),
            ("<a></a >", "<a>/"),
            (
                "\u{FEFF}<?xml version=\"1.0\"?>\r\n<a/>\n<!-- c --><?p x?>",
                "<a>/",
            ),
            (
                "<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><a>ä</a>",
                "<a>\"ä\"/",
            ),
            (
                "<?xml version=\"1.0\" encoding=\"us-ascii\"?><a>a</a>",
                "<a>\"a\"/",
            ),
            // No name of an encoding, but there is no doubt about it.
            (
                "<?xml version=\"1.0\" encoding=\"utf8\"?><a>ä</a>",
                "<a>\"ä\"/",
            ),
            (
                "<!DOCTYPE a SYSTEM \"file:///x\" [<!ENTITY e \"<b>\">]><a/>",
                "<a>/",
            ),
            ("<a> b<c/>\r\nd</a>", "<a>\" b\"<c>/\"\\nd\"/"),
            (
                "<a>1<!-- - -->2<![CDATA[&amp;<b>\r]]>&lt;&#xD;<?p?>3</a>",
                "<a>\"12&amp;<b>\\n<\\r3\"/",
            ),
            (
                "<a b=\"1\" c = '\"'\n\td='&lt;&#10;&#x41;'/>",
                "<a b=\"1\" c=\"\\\"\" d=\"<\\nA\">/",
            ),
            ("<a b='1\t2\r\n3\n4\r5&#9;'/>", "<a b=\"1 2 3 4 5\\t\">/"),
            (
                "<x:a xmlns:x='u' x:b='>'/>",
                "<x:a xmlns:x=\"u\" x:b=\">\">/",
            ),
        ] {
            assert_eq!(parts(document).as_deref(), Ok(expected), "{document}");
        }
    }

    /// Documents that every XML parser has to refuse. `xmllint` confirms this
    /// in the tests from outside.
    pub(in crate::xml) const MALFORMED: &[&str] = &[
        "",
        " ",
        "text",
        "<a>",
        "<a></b>",
        "</a>",
        "<a/><b/>",
        "<a/>text",
        "text<a/>",
        "<a/>&amp;",
        "<a/><![CDATA[x]]>",
        "<a><b></a></b>",
        "< a/>",
        "<a></ a>",
        "<a></a b='1'>",
        "<1a/>",
        "<a!/>",
        "<a b/>",
        "<a b=1/>",
        "<a b=\"1/>",
        "<a b=\"1\"c=\"2\"/>",
        "<a b=\"1\" b=\"2\"/>",
        "<a b=\"<\"/>",
        "<a b=\"&\"/>",
        "<a b=\"&x;\"/>",
        "<a b=\"&#0;\"/>",
        "<a =\"1\"/>",
        "<a / >",
        "<a>&</a>",
        "<a>&x;</a>",
        "<a>&amp</a>",
        "<a>&#x1;</a>",
        "<a>&#xFFFF;</a>",
        "<a>&#X41;</a>",
        "<a>]]></a>",
        "<a>\u{1}</a>",
        "<a>\u{FFFF}</a>",
        "<a b=\"\u{B}\"/>",
        "<a><!-- -- --></a>",
        "<a><!-- ---></a>",
        "<a><!--></a>",
        "<a><!--->-></a>",
        "<a><?xml version=\"1.0\"?></a>",
        "<a><?XML x?></a>",
        "<a><? x?></a>",
        "<a><??></a>",
        "<a><?:x?></a>",
        "<a><?x: x?></a>",
        "<a><?x:y x?></a>",
        "<?:xml version=\"1.0\"?><a/>",
        "<a><!x></a>",
        "<a><![CDATA[</a>",
        "<a><![cdata[x]]></a>",
        " <?xml version=\"1.0\"?><a/>",
        "<?xml?><a/>",
        "<?xml version=\"2.0\"?><a/>",
        "<?xml version=\"1.\"?><a/>",
        "<?xml encoding=\"utf-8\"?><a/>",
        "<?xml version=\"1.0\" standalone=\"maybe\"?><a/>",
        "<?xml version=\"1.0\" standalone=\"yes\" encoding=\"utf-8\"?><a/>",
        "<?xml version=\"1.0\" x=\"1\"?><a/>",
        "<a/><!DOCTYPE a>",
        "<!DOCTYPE a><!DOCTYPE a><a/>",
        "<!doctype a><a/>",
        "<a><!DOCTYPE a></a>",
    ];

    #[test]
    fn refuses_what_is_not_xml() {
        for document in MALFORMED {
            assert_eq!(parts(document), Err(malformed()), "{document}");
        }
        // A declaration that does not tell the truth.
        let document = "<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><a>ä</a>";
        assert_eq!(parts(document), Err(malformed()));
        for bytes in [
            &b"<a>\xE4</a>"[..],
            b"<a>\xED\xA0\x80</a>",
            b"\xFF\xFE<\0a\0/\0>\0",
        ] {
            assert!(matches!(
                Tokens::new(bytes, u64::MAX),
                Err(Error::Damaged(Damage::Xml))
            ));
        }
    }

    #[test]
    fn many_attributes_are_compared_as_well() {
        let tag = |names: &[usize]| {
            let attributes: String = names.iter().map(|n| format!(" a{n}='1'")).collect();
            parts(&format!("<a{attributes}/>"))
        };
        let mut names: Vec<usize> = (0..20).collect();
        assert!(tag(&names).is_ok());
        names.push(3);
        assert_eq!(tag(&names), Err(malformed()));
    }

    #[test]
    fn nesting_has_a_limit() {
        let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
        assert!(parts(&nested(1024)).is_ok());
        assert_eq!(
            parts(&nested(1025)),
            Err(Error::LimitExceeded {
                limit: LimitKind::ElementDepth,
                value: 1025,
                maximum: 1024,
            })
        );
        // Without any end tag, and with elements beside each other.
        assert!(parts(&"<a>".repeat(100_000)).is_err());
        let beside = format!("<a>{}</a>", "<b/><c></c>".repeat(5000));
        assert!(parts(&beside).is_ok());
    }

    #[test]
    fn names_of_elements_have_a_limit() {
        let long = "n".repeat(65_536);
        let is_too_long = |document: &str| {
            matches!(
                parts(document),
                Err(Error::LimitExceeded {
                    limit: LimitKind::NameLength,
                    value: 65_537,
                    maximum: 65_536,
                })
            )
        };
        for good in [
            format!("<{long}></{long}>"),
            format!("<{long}/>"),
            format!("<a {long}n='1'/>"),
            format!("<a><!--{long}n--><![CDATA[<{long}n]]>{long}n</a>"),
        ] {
            assert!(parts(&good).is_ok());
        }
        for bad in [
            format!("<{long}n/>"),
            format!("<a>x<{long}n>"),
            format!("<a></a{long}>"),
            format!("<a><b/><{long}n"),
        ] {
            assert!(is_too_long(&bad));
        }
    }

    #[test]
    fn attributes_have_a_limit_before_the_content_is_counted() {
        let document = format!(
            "<a {}/>",
            (0..100).map(|n| format!("a{n}='' ")).collect::<String>()
        );
        let mut tokens = Tokens::new(document.as_bytes(), 100 * weight::ATTRIBUTE).unwrap();
        assert!(tokens.next().is_ok());
        let mut tokens = Tokens::new(document.as_bytes(), 99 * weight::ATTRIBUTE).unwrap();
        assert!(matches!(
            tokens.next(),
            Err(Error::LimitExceeded {
                limit: LimitKind::Content,
                ..
            })
        ));
    }

    #[test]
    fn a_text_without_special_characters_is_not_copied() {
        let document = "<a b='1 2'>text</a>";
        let mut tokens = Tokens::new(document.as_bytes(), u64::MAX).unwrap();
        let Token::Open(tag) = tokens.next().unwrap() else {
            panic!("a tag");
        };
        assert!(matches!(
            tag.attributes[0].value(),
            Ok(Text::Borrowed("1 2"))
        ));
        let mut text = TextBuilder::default();
        while let Token::Text(piece) = tokens.next().unwrap() {
            text.push(piece).unwrap();
        }
        assert!(matches!(text.finish(), Ok(Text::Borrowed("text"))));
    }

    #[test]
    fn white_space_alone_can_be_passed_over() {
        let mut text = TextBuilder::default();
        assert!(text.take_unless_blank().unwrap().is_none());
        text.push(Piece::Plain(" \r\n")).unwrap();
        assert!(text.take_unless_blank().unwrap().is_none());
        text.push(Piece::Plain(" \r\n")).unwrap();
        text.push(Piece::Character('\t')).unwrap();
        assert!(text.take_unless_blank().unwrap().is_none());
        text.push(Piece::Plain(" \r\n")).unwrap();
        text.push(Piece::Character('x')).unwrap();
        assert_eq!(text.take_unless_blank().unwrap().unwrap().as_str(), " \nx");
        assert!(text.take_unless_blank().unwrap().is_none());
    }
}
