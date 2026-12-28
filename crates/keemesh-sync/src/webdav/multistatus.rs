//! The answer to the question for the properties of files: a document of XML
//! (RFC 4918, section 14.16).
//!
//! It comes from outside and can contain anything. There is no way in it to name
//! another file or to define a text that grows: a document type is refused, and
//! only the entities are known that XML itself has (NET-17).

use quick_xml::{
    escape::resolve_xml_entity,
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
};

use super::{date, version};
use crate::target::{Moment, Version};

/// The question for everything that [`Item`] holds.
pub(super) const QUESTION: &[u8] = b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\
    <D:propfind xmlns:D=\"DAV:\"><D:prop><D:resourcetype/><D:getcontentlength/>\
    <D:getlastmodified/><D:getetag/></D:prop></D:propfind>";

/// The elements that count are at most six deep. Servers add others in the
/// properties, but not many levels of them.
const MAX_DEPTH: usize = 64;

/// What a server says about a file or folder.
#[derive(Debug, Clone, Default)]
pub(super) struct Item {
    /// Its address, still encoded, in one of many possible forms.
    pub(super) address: String,
    /// The status of the whole item, if the server gives one instead of
    /// properties.
    pub(super) status: Option<u16>,
    pub(super) properties: Properties,
}

/// The properties of a file or folder, as far as the server has them.
#[derive(Debug, Clone, Default)]
pub(super) struct Properties {
    pub(super) is_folder: bool,
    pub(super) size: Option<u64>,
    pub(super) modified: Option<Moment>,
    pub(super) version: Option<Version>,
}

/// The elements that count. Each is only itself in the right place: an address
/// within a property is not the address of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Element {
    Root,
    Response,
    Address,
    /// A group of properties with the same status.
    Group,
    /// The status of a group or of the whole item.
    Status,
    Properties,
    Kind,
    Folder,
    Size,
    Modified,
    Version,
    Other,
}

impl Element {
    fn new(parent: Option<Self>, name: &str) -> Self {
        match (parent, name) {
            (None, "multistatus") => Self::Root,
            (Some(Self::Root), "response") => Self::Response,
            (Some(Self::Response), "href") => Self::Address,
            (Some(Self::Response), "propstat") => Self::Group,
            (Some(Self::Response | Self::Group), "status") => Self::Status,
            (Some(Self::Group), "prop") => Self::Properties,
            (Some(Self::Properties), "resourcetype") => Self::Kind,
            (Some(Self::Kind), "collection") => Self::Folder,
            (Some(Self::Properties), "getcontentlength") => Self::Size,
            (Some(Self::Properties), "getlastmodified") => Self::Modified,
            (Some(Self::Properties), "getetag") => Self::Version,
            _ => Self::Other,
        }
    }

    fn has_text(self) -> bool {
        matches!(
            self,
            Self::Address | Self::Status | Self::Size | Self::Modified | Self::Version
        )
    }
}

/// Reads the answer. `None` if it is no such document or not a whole one.
pub(super) fn read(document: &[u8]) -> Option<Vec<Item>> {
    let source = str::from_utf8(document).ok()?;
    let source = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut reader = NsReader::from_str(source);
    reader.config_mut().expand_empty_elements = true;
    let mut answer = Answer::default();
    loop {
        // The errors of the reader can contain texts of the document.
        let (namespace, event) = reader.read_resolved_event().ok()?;
        match event {
            Event::Start(start) => {
                let is_known = namespace == ResolveResult::Bound(Namespace("DAV:"));
                let name = start.local_name();
                answer.open(if is_known { name.into_inner() } else { "" })?;
            }
            Event::End(_) => answer.close()?,
            Event::Text(text) => answer.add(&text),
            Event::CData(text) => answer.add(&text),
            Event::GeneralRef(name) => match name.resolve_char_ref().ok()? {
                Some(c) => answer.add(c.encode_utf8(&mut [0; 4])),
                None => answer.add(resolve_xml_entity(&name)?),
            },
            Event::Decl(declaration) => {
                let encoding = declaration.encoding().transpose().ok()?;
                let is_right = encoding.is_none_or(|it| it.eq_ignore_ascii_case("utf-8"));
                // The others in use are the same for these characters.
                if !is_right && !source.is_ascii() {
                    return None;
                }
            }
            Event::Eof => return answer.finish(),
            // No server needs it, and it is what attacks are made of.
            Event::DocType(_) => return None,
            Event::Comment(_) | Event::PI(_) | Event::Empty(_) => {}
        }
    }
}

/// What has been read of a document so far.
#[derive(Default)]
struct Answer {
    items: Vec<Item>,
    /// The elements that are open.
    open: Vec<Element>,
    /// The text of the element that is open, if it has one that counts.
    text: String,
    item: Item,
    group: Group,
    has_root: bool,
}

#[derive(Default)]
struct Group {
    status: Option<u16>,
    properties: Properties,
}

impl Answer {
    fn open(&mut self, name: &str) -> Option<()> {
        let element = Element::new(self.open.last().copied(), name);
        match element {
            Element::Root if self.has_root => return None,
            Element::Root => self.has_root = true,
            _ if self.open.is_empty() || self.open.len() >= MAX_DEPTH => return None,
            Element::Response => self.item = Item::default(),
            Element::Group => self.group = Group::default(),
            Element::Folder => self.group.properties.is_folder = true,
            element if element.has_text() => self.text.clear(),
            _ => {}
        }
        self.open.push(element);
        Some(())
    }

    fn add(&mut self, text: &str) {
        if self.open.last().is_some_and(|element| element.has_text()) {
            self.text += text;
        }
    }

    fn close(&mut self) -> Option<()> {
        let element = self.open.pop()?;
        let text = self.text.trim();
        let properties = &mut self.group.properties;
        match element {
            Element::Address if self.item.address.is_empty() => {
                text.clone_into(&mut self.item.address)
            }
            Element::Status => {
                let status = Some(status(text)?);
                if self.open.last() == Some(&Element::Group) {
                    self.group.status = status;
                } else {
                    self.item.status = status;
                }
            }
            Element::Size => properties.size = number(text),
            Element::Modified => properties.modified = date::parse(text),
            Element::Version => properties.version = version::parse(text),
            Element::Group => self.take_group(),
            Element::Response => self.items.push(core::mem::take(&mut self.item)),
            _ => {}
        }
        Some(())
    }

    /// The server puts the properties that it does not have into a group of
    /// their own with another status.
    fn take_group(&mut self) {
        let Group { status, properties } = core::mem::take(&mut self.group);
        if status.is_some_and(is_success) {
            let all = &mut self.item.properties;
            all.is_folder |= properties.is_folder;
            all.size = all.size.or(properties.size);
            all.modified = all.modified.or(properties.modified);
            all.version = all.version.take().or(properties.version);
        }
    }

    /// The document is over. It is only an answer if nothing is missing.
    fn finish(self) -> Option<Vec<Item>> {
        (self.has_root && self.open.is_empty()).then_some(self.items)
    }
}

pub(super) fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

/// Reads the number in a line such as `HTTP/1.1 200 OK`.
fn status(line: &str) -> Option<u16> {
    let number = line.split_ascii_whitespace().nth(1)?;
    (number.len() == 3)
        .then(|| self::number(number))??
        .try_into()
        .ok()
}

fn number(text: &str) -> Option<u64> {
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer with everything that servers do to it: other prefixes, line
    /// breaks, further properties and groups for what is missing.
    const ANSWER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/folder/</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype><D:collection/></lp1:resourcetype>
<lp1:getlastmodified>Sun, 31 Jan 2027 14:05:59 GMT</lp1:getlastmodified>
<lp1:getetag>"1000-5f"</lp1:getetag>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
<D:propstat>
<D:prop><D:getcontentlength/></D:prop>
<D:status>HTTP/1.1 404 Not Found</D:status>
</D:propstat>
</D:response>
<!-- a comment -->
<D:response>
<D:href>
  /folder/a%20&amp;&#x20;b.kdbx
</D:href>
<D:propstat>
<D:prop>
<resourcetype xmlns="DAV:"/>
<D:getcontentlength> 1234 </D:getcontentlength>
<D:getlastmodified><![CDATA[Sun, 31 Jan 2027 14:05:59 GMT]]></D:getlastmodified>
<D:getetag>W/&quot;5f-<!-- in between -->18a"</D:getetag>
<D:owner><D:href>/principals/somebody</D:href><D:status>x</D:status></D:owner>
<x:getcontentlength xmlns:x="urn:other">99</x:getcontentlength>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
<D:responsedescription>fine</D:responsedescription>
</D:response>
<D:response><D:href>/folder/gone</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>
</D:multistatus>
"#;

    #[test]
    fn a_whole_answer() {
        let items = read(ANSWER.as_bytes()).unwrap();
        let time = Some(Moment::from_seconds(1_801_404_359));
        let [folder, file, gone] = items.as_slice() else {
            panic!("{items:?}");
        };
        assert_eq!(folder.address, "/folder/");
        assert_eq!(folder.status, None);
        assert!(folder.properties.is_folder);
        assert_eq!(folder.properties.size, None);
        assert_eq!(folder.properties.modified, time);

        assert_eq!(file.address, "/folder/a%20& b.kdbx");
        assert!(!file.properties.is_folder);
        assert_eq!(file.properties.size, Some(1234));
        assert_eq!(file.properties.modified, time);
        let version = file.properties.version.as_ref().unwrap();
        assert_eq!(
            (version.value.as_str(), version.is_weak),
            ("\"5f-18a\"", true)
        );

        assert_eq!(
            (gone.address.as_str(), gone.status),
            ("/folder/gone", Some(404))
        );
        assert!(gone.properties.version.is_none());

        // Also with the mark at the start that some systems like.
        assert_eq!(
            read(format!("\u{FEFF}{ANSWER}").as_bytes()).unwrap().len(),
            3
        );
    }

    /// Cut off anywhere, it is no answer. Otherwise files would seem to be gone.
    #[test]
    fn a_part_of_an_answer_is_none() {
        let end = ANSWER.trim_end().len();
        for end in 0..end {
            assert!(read(&ANSWER.as_bytes()[..end]).is_none(), "{end}");
        }
    }

    fn with(properties: &str) -> String {
        format!(
            "<multistatus xmlns=\"DAV:\"><response><href>/a</href>{properties}</response></multistatus>"
        )
    }

    fn item(document: &str) -> Item {
        let mut items = read(document.as_bytes()).unwrap();
        assert_eq!(items.len(), 1);
        items.remove(0)
    }

    #[test]
    fn only_groups_that_the_server_vouches_for_count() {
        let group = |status: &str| {
            let document = format!(
                "<propstat>{status}<prop><getcontentlength>5</getcontentlength></prop></propstat>"
            );
            item(&with(&document)).properties.size
        };
        assert_eq!(group("<status>HTTP/1.1 200 OK</status>"), Some(5));
        assert_eq!(group("<status>HTTP/1.0 200</status>"), Some(5));
        assert_eq!(group("<status>HTTP/1.1 403 Forbidden</status>"), None);
        assert_eq!(group(""), None);
        for wrong in [
            "",
            "200",
            "OK",
            "HTTP/1.1 OK",
            "HTTP/1.1 2000",
            "HTTP/1.1 +20",
        ] {
            let document = format!("<propstat><status>{wrong}</status></propstat>");
            assert!(read(with(&document).as_bytes()).is_none(), "{wrong}");
        }
    }

    #[test]
    fn numbers_that_are_none() {
        for (text, expected) in [
            ("0", Some(0)),
            ("18446744073709551615", Some(u64::MAX)),
            ("18446744073709551616", None),
            ("-1", None),
            ("+1", None),
            ("1.0", None),
            ("", None),
        ] {
            let document = format!(
                "<propstat><prop><getcontentlength>{text}</getcontentlength></prop>\
                 <status>HTTP/1.1 200 OK</status></propstat>"
            );
            assert_eq!(item(&with(&document)).properties.size, expected, "{text}");
        }
    }

    #[test]
    fn what_is_no_answer() {
        let right = "<multistatus xmlns=\"DAV:\"/>";
        assert_eq!(read(right.as_bytes()).unwrap().len(), 0);
        for document in [
            "",
            "text",
            "<html><body>Sign in</body></html>",
            "<multistatus/>",
            "<multistatus xmlns=\"other\"/>",
            "<x:multistatus/>",
            "<multistatus xmlns=\"DAV:\"/><multistatus xmlns=\"DAV:\"/>",
            "<multistatus xmlns=\"DAV:\"/><html/>",
            "<multistatus xmlns=\"DAV:\"></response>",
            "<multistatus xmlns=\"DAV:\">&unknown;</multistatus>",
            "<multistatus xmlns=\"DAV:\">&#0;</multistatus>",
            "<!DOCTYPE multistatus><multistatus xmlns=\"DAV:\"/>",
            "<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><multistatus xmlns=\"DAV:\">ä</multistatus>",
        ] {
            assert!(read(document.as_bytes()).is_none(), "{document}");
        }
        assert!(read(b"<multistatus xmlns=\"DAV:\">\xE4</multistatus>").is_none());
    }

    /// Entities that grow, and entities that name a file (NET-17).
    #[test]
    fn attacks_with_entities() {
        for declaration in [
            "<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">",
            "<!ENTITY b SYSTEM \"file:///etc/hostname\">",
            "<!ENTITY % b SYSTEM \"http://127.0.0.1/\"> %b;",
        ] {
            let document = with("").replace("/a", "&b;");
            let document = format!("<!DOCTYPE multistatus [{declaration}]>{document}");
            assert!(read(document.as_bytes()).is_none(), "{declaration}");
        }
        assert!(read(with("").replace("/a", "&b;").as_bytes()).is_none());
    }

    #[test]
    fn the_depth_is_limited() {
        let nested = |depth: usize| {
            let (start, end) = ("<x>".repeat(depth), "</x>".repeat(depth));
            read(with(&format!("{start}{end}")).as_bytes())
        };
        assert!(nested(MAX_DEPTH - 2).is_some());
        assert!(nested(MAX_DEPTH - 1).is_none());
        assert!(nested(100_000).is_none());
    }
}
