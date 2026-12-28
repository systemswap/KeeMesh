//! Key files (KDBX-14).
//!
//! KeePass knows five forms, and they are tried in this order:
//!
//! 1. XML with the root element `KeyFile`, version 1.x: the key in Base64;
//! 2. the same in version 2.x: the key in hexadecimal digits, normally
//!    together with the start of its SHA-256;
//! 3. exactly 32 bytes: the key itself;
//! 4. exactly 64 hexadecimal digits: the key;
//! 5. any other file: the SHA-256 of its content.
//!
//! A file that is recognised as an XML key file but cannot be used is an
//! error and does not fall through to form 5. Otherwise a damaged key file
//! would silently be another key, and a new database locked with it could
//! not be opened with the intact file.

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

use super::{ComponentKind, Contribution, FileContext, KeyComponent};
use crate::{
    crypto::{random_key, sha256_key},
    error::{Error, KeyFileProblem, Result},
    secret::{SecretBytes, SecretKey},
    signature,
    stack::leave_no_trace,
    xml_path::XmlPath,
};

/// Largest key file that is accepted. Any file can be a key file, a photo for
/// example, so the limit is generous.
pub const MAX_KEY_FILE_SIZE: usize = 64 << 20;

/// Length of the hash in an XML key file: the first four bytes of the
/// SHA-256.
const HASH_LEN: usize = 4;

/// The key from a key file as a component of the composite key.
#[derive(Debug)]
pub struct KeyFile(SecretBytes);

impl KeyFile {
    /// Reads the content of a key file of any form, to open a database with
    /// it. For the key of a new database see
    /// [`KeyFile::parse_for_new_key`].
    ///
    /// An XML key file can state the hash of its key, and then the key is
    /// checked. The hash is optional. Without one, damage of the key inside
    /// the file cannot be noticed: it gives another key, and the database
    /// does not open.
    ///
    /// # Errors
    ///
    /// [`Error::KeyFile`] if the file is too large or an XML key file that
    /// cannot be used, and [`Error::OutOfMemory`].
    pub fn parse(content: &[u8]) -> Result<Self> {
        if content.len() > MAX_KEY_FILE_SIZE {
            return Err(Error::KeyFile(KeyFileProblem::TooLarge));
        }
        leave_no_trace(|| Self::read(content))
    }

    fn read(content: &[u8]) -> Result<Self> {
        if let Some(key) = parse_xml_file(content)? {
            return Ok(Self(key));
        }
        if content.len() == 32 {
            return Ok(Self(SecretBytes::copy_of(content)?));
        }
        if content.len() == 64
            && let Some(key) = unhex(content)?
        {
            return Ok(Self(key));
        }
        Ok(Self(SecretBytes::copy_of(sha256_key(&[content]).expose())?))
    }

    /// Reads the content of a key file for a key that is about to lock a
    /// database.
    ///
    /// Any file can be a key file, but a database must not become one. It
    /// changes with every save, and what it has locked could never be opened
    /// again. A database that is locked this way already still opens with
    /// [`KeyFile::parse`].
    ///
    /// # Errors
    ///
    /// [`KeyFileProblem::IsDatabase`] for a database of KeePass 1.x or 2.x,
    /// otherwise the errors of [`KeyFile::parse`].
    pub fn parse_for_new_key(content: &[u8]) -> Result<Self> {
        if signature::is_database(content) {
            return Err(Error::KeyFile(KeyFileProblem::IsDatabase));
        }
        Self::parse(content)
    }

    /// Creates a new key file. Returns its content in XML version 2.0, to be
    /// stored by the caller, together with the component for it.
    ///
    /// # Errors
    ///
    /// [`Error::NoRandomNumbers`] or [`Error::OutOfMemory`].
    pub fn create() -> Result<(SecretBytes, Self)> {
        leave_no_trace(|| {
            let key = random_key::<32>()?;
            let content = write_version_2(&key)?;
            Ok((content, Self(SecretBytes::copy_of(key.expose())?)))
        })
    }
}

impl KeyComponent for KeyFile {
    fn kind(&self) -> ComponentKind {
        ComponentKind::KeyFile
    }

    fn contribute(&self, _: &FileContext<'_>) -> Result<Contribution> {
        Ok(Contribution::Ready(SecretBytes::copy_of(self.0.expose())?))
    }
}

/// The key of an XML key file, or `None` if the content is something else.
fn parse_xml_file(content: &[u8]) -> Result<Option<SecretBytes>> {
    if let Some(text) = utf16_to_utf8(content)? {
        return parse_xml(text.expose());
    }
    parse_xml(content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content))
}

/// Editors store text in UTF-16 now and then, and an XML key file is meant to
/// survive that. Returns `None` if there is no byte order mark of UTF-16 or
/// if the text behind it is not valid.
fn utf16_to_utf8(content: &[u8]) -> Result<Option<SecretBytes>> {
    let unit: fn([u8; 2]) -> u16 = match content {
        [0xFF, 0xFE, ..] => u16::from_le_bytes,
        [0xFE, 0xFF, ..] => u16::from_be_bytes,
        _ => return Ok(None),
    };
    let (pairs, []) = content.as_chunks::<2>() else {
        return Ok(None);
    };
    let units = pairs.iter().skip(1).map(|pair| unit(*pair));
    let mut text = SecretBytes::with_capacity(content.len())?;
    for character in char::decode_utf16(units) {
        let Ok(character) = character else {
            return Ok(None);
        };
        text.extend(character.encode_utf8(&mut [0; 4]).as_bytes())?;
    }
    Ok(Some(text))
}

/// What the XML of a key file says. An element that has not been found is
/// `None`.
#[derive(Default)]
struct XmlKeyFile {
    version: Option<SecretBytes>,
    /// Content of `Data` without white space.
    data: Option<SecretBytes>,
    /// Attribute `Hash` of `Data`.
    hash: Option<SecretBytes>,
}

fn parse_xml(content: &[u8]) -> Result<Option<SecretBytes>> {
    if !content.trim_ascii_start().starts_with(b"<") {
        return Ok(None);
    }
    let damaged = Error::KeyFile(KeyFileProblem::NotWellFormed);
    let mut reader = Reader::from_reader(content);
    // Whatever comes before the root element decides nothing.
    let root = loop {
        match reader.read_event() {
            // In a namespace the name means something else. The original takes
            // such a file for any other one.
            Ok(Event::Start(tag)) => {
                break tag.name().as_ref() == "KeyFile" && !is_in_namespace(&tag);
            }
            Ok(Event::Empty(tag)) if tag.name().as_ref() == "KeyFile" => return Err(damaged),
            Ok(Event::Empty(_) | Event::Eof) => break false,
            Ok(_) => {}
            // Not readable up to the root element, for example because of
            // characters in another encoding. If a key file seems to follow,
            // the content must not be taken for "any other file".
            Err(_) if contains(content, b"<KeyFile") => return Err(damaged),
            Err(_) => break false,
        }
    };
    if !root {
        return Ok(None);
    }
    read_elements(reader)?.into_key().map(Some)
}

/// Reads everything after the start tag of the root element. The reader keeps
/// no tree and resolves no entities, so neither the depth of nesting nor a
/// definition inside the document can make it use much memory.
///
/// The reader does not mind if something follows the root element, and it
/// tells of every `Data` that it finds. Two keys in one file would become a
/// third one without a word, and the hash of the first would be forgotten. So
/// both are damage (KDBX-14).
fn read_elements(mut reader: Reader<&[u8]>) -> Result<XmlKeyFile> {
    let damaged = || Error::KeyFile(KeyFileProblem::NotWellFormed);
    let mut file = XmlKeyFile::default();
    let mut version = XmlPath::new(&["KeyFile", "Meta", "Version"]);
    let mut data = XmlPath::new(&["KeyFile", "Key", "Data"]);
    version.enter("KeyFile");
    data.enter("KeyFile");
    let mut open = 1usize;
    loop {
        let event = reader.read_event().map_err(|_| damaged())?;
        if open == 0 && !can_follow_the_root(&event) {
            return Err(damaged());
        }
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                version.enter(tag.name().as_ref());
                data.enter(tag.name().as_ref());
                file.begin(tag, version.is_here(), data.is_here())?;
                if matches!(event, Event::Empty(_)) {
                    version.leave();
                    data.leave();
                } else {
                    open = open.checked_add(1).ok_or_else(damaged)?;
                }
            }
            Event::End(_) => {
                open = open.checked_sub(1).ok_or_else(damaged)?;
                version.leave();
                data.leave();
            }
            Event::Eof if open == 0 => return Ok(file),
            Event::Eof => return Err(damaged()),
            Event::Text(text) => {
                let text = text.as_ref();
                file.take_text(text, version.is_here(), data.is_here())?;
            }
            Event::CData(text) => {
                let text = text.as_ref();
                file.take_text(text, version.is_here(), data.is_here())?;
            }
            // A character can be written as its number. None of those with a
            // name can be in a version or a key.
            Event::GeneralRef(reference) if version.is_here() || data.is_here() => {
                let character = reference.resolve_char_ref().ok().flatten();
                let character = character.ok_or_else(damaged)?;
                let mut bytes = [0; 4];
                let text = character.encode_utf8(&mut bytes);
                file.take_text(text, version.is_here(), data.is_here())?;
            }
            _ => {}
        }
    }
}

/// Whether XML allows this behind the end of the root element (section 2.1,
/// `Misc`).
fn can_follow_the_root(event: &Event<'_>) -> bool {
    match event {
        Event::Comment(_) | Event::PI(_) | Event::Eof => true,
        Event::Text(text) => text
            .as_ref()
            .trim_matches([' ', '\t', '\r', '\n'])
            .is_empty(),
        _ => false,
    }
}

/// Whether the element names a namespace for itself and what is in it.
fn is_in_namespace(tag: &BytesStart<'_>) -> bool {
    let mut attributes = tag.attributes().flatten();
    attributes.any(|attribute| attribute.key.as_ref() == "xmlns" && !attribute.value.is_empty())
}

fn hash_attribute(tag: &BytesStart<'_>) -> Result<Option<SecretBytes>> {
    let damaged = |()| Error::KeyFile(KeyFileProblem::NotWellFormed);
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|_| damaged(()))?;
        if attribute.key.as_ref() == "Hash" {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|_| damaged(()))?;
            return SecretBytes::copy_of(value.trim().as_bytes()).map(Some);
        }
    }
    Ok(None)
}

impl XmlKeyFile {
    /// Takes note of the start of an element. Each of the two can be there
    /// only once.
    fn begin(&mut self, tag: &BytesStart<'_>, is_version: bool, is_data: bool) -> Result<()> {
        let target = if is_version {
            &mut self.version
        } else if is_data {
            self.hash = hash_attribute(tag)?;
            &mut self.data
        } else {
            return Ok(());
        };
        match target.replace(SecretBytes::new()) {
            None => Ok(()),
            Some(_) => Err(Error::KeyFile(KeyFileProblem::NotWellFormed)),
        }
    }

    /// Takes a text without its white space of any kind. A key that was copied
    /// from a printed page or a web site can have spaces that do not break the
    /// line, and the original leaves them out too.
    fn take_text(&mut self, text: &str, is_version: bool, is_data: bool) -> Result<()> {
        let target = if is_version {
            &mut self.version
        } else if is_data {
            &mut self.data
        } else {
            return Ok(());
        };
        let target = target.get_or_insert_default();
        for part in text.split(char::is_whitespace) {
            target.extend(part.as_bytes())?;
        }
        Ok(())
    }

    fn into_key(self) -> Result<SecretBytes> {
        let problem = |problem| Err(Error::KeyFile(problem));
        let Some(data) = self.data.filter(|data| !data.is_empty()) else {
            return problem(KeyFileProblem::NoKey);
        };
        let key = match major_version(self.version.unwrap_or_default().expose()) {
            Some(1) => decode_base64(&data)?,
            Some(2) => unhex(data.expose())?.ok_or(Error::KeyFile(KeyFileProblem::MalformedKey))?,
            _ => return problem(KeyFileProblem::UnsupportedVersion),
        };
        // The hash is optional, but one that is there has to be right.
        if let Some(hash) = self.hash.filter(|hash| !hash.is_empty()) {
            let Some(hash) = unhex(hash.expose())?.filter(|hash| hash.len() == HASH_LEN) else {
                return problem(KeyFileProblem::MalformedHash);
            };
            if !sha256_key(&[key.expose()])
                .expose()
                .starts_with(hash.expose())
            {
                return problem(KeyFileProblem::HashMismatch);
            }
        }
        Ok(key)
    }
}

fn decode_base64(data: &SecretBytes) -> Result<SecretBytes> {
    let malformed = Error::KeyFile(KeyFileProblem::MalformedKey);
    let mut key = SecretBytes::new();
    key.extend_with_zeros(base64::decoded_len_estimate(data.len()))?;
    let len = STANDARD
        .decode_slice(data.expose(), key.expose_mut())
        .map_err(|_| malformed)?;
    key.truncate(len);
    Ok(key)
}

/// The number before the first dot. A later minor version may add things but
/// keeps the meaning of what is there; a hash proves it.
fn major_version(version: &[u8]) -> Option<u32> {
    let major = version.split(|byte| *byte == b'.').next()?;
    core::str::from_utf8(major).ok()?.parse().ok()
}

/// Decodes hexadecimal digits of either case. Returns `None` if there is
/// anything else or an odd number of them.
fn unhex(text: &[u8]) -> Result<Option<SecretBytes>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let (pairs, []) = text.as_chunks::<2>() else {
        return Ok(None);
    };
    let mut out = SecretBytes::with_capacity(pairs.len())?;
    for [high, low] in pairs {
        let (Some(high), Some(low)) = (digit(*high), digit(*low)) else {
            return Ok(None);
        };
        let Ok(byte) = u8::try_from(high << 4 | low) else {
            return Ok(None);
        };
        out.extend(&[byte])?;
    }
    Ok(Some(out))
}

/// Writes a key file in version 2.0 with the layout that KeePass uses: two
/// lines with four groups of eight digits, which are easy to compare with a
/// printed copy.
fn write_version_2(key: &SecretKey<32>) -> Result<SecretBytes> {
    let mut out = SecretBytes::new();
    out.extend(b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<KeyFile>\r\n")?;
    out.extend(b"\t<Meta>\r\n\t\t<Version>2.0</Version>\r\n\t</Meta>\r\n")?;
    out.extend(b"\t<Key>\r\n\t\t<Data Hash=\"")?;
    let hash = sha256_key(&[key.expose()]);
    for byte in hash.expose().iter().take(HASH_LEN) {
        out.extend(&hex(*byte))?;
    }
    out.extend(b"\">")?;
    for (index, byte) in key.expose().iter().enumerate() {
        match index {
            0 | 16 => out.extend(b"\r\n\t\t\t")?,
            index if index % 4 == 0 => out.extend(b" ")?,
            _ => {}
        }
        out.extend(&hex(*byte))?;
    }
    out.extend(b"\r\n\t\t</Data>\r\n\t</Key>\r\n</KeyFile>\r\n")?;
    Ok(out)
}

fn hex(byte: u8) -> [u8; 2] {
    let digit = |value: u8| {
        if value < 10 {
            b'0' + value
        } else {
            b'A' + (value - 10)
        }
    };
    [digit(byte >> 4), digit(byte & 15)]
}

fn contains(content: &[u8], part: &[u8]) -> bool {
    content.windows(part.len()).any(|window| window == part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{sha256, testing::unhex as vector};

    const KEY: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
    const HEX: &str = "303132333435363738396162636465666768696A6B6C6D6E6F70717273747576";
    const HASH: &str = "73337F47";

    fn xml(version: &str, attribute: &str, data: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<KeyFile><Meta><Version>{version}\
             </Version></Meta><Key><Data{attribute}>{data}</Data></Key></KeyFile>"
        )
    }

    fn key(content: &[u8]) -> Vec<u8> {
        KeyFile::parse(content).unwrap().0.expose().to_vec()
    }

    fn problem(content: impl AsRef<[u8]>) -> KeyFileProblem {
        match KeyFile::parse(content.as_ref()) {
            Err(Error::KeyFile(problem)) => problem,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_test_values_belong_together() {
        assert_eq!(vector(HEX), KEY);
        assert_eq!(sha256(&[KEY])[..4], vector(HASH));
    }

    #[test]
    fn xml_version_1() {
        let data = STANDARD.encode(KEY);
        for version in ["1.0", "1.00", "1"] {
            assert_eq!(key(xml(version, "", &data).as_bytes()), KEY);
        }
        let (start, end) = data.split_at(20);
        let spaced = xml("1.00", "", &format!("\r\n\t{start}\n {end}\t"));
        assert_eq!(key(spaced.as_bytes()), KEY);
    }

    #[test]
    fn xml_version_2_with_its_hash() {
        let hash = format!(" Hash=\"{HASH}\"");
        assert_eq!(key(xml("2.0", &hash, HEX).as_bytes()), KEY);
        assert_eq!(key(xml("2.1", &hash, HEX).as_bytes()), KEY);
        let lower = xml("2.0", &hash.to_lowercase().replace("hash", "Hash"), HEX);
        assert_eq!(key(lower.to_string().as_bytes()), KEY);
        let (a, b) = HEX.split_at(32);
        let spaced = xml(
            "2.0",
            &hash,
            &format!("\n\t{} {}\n\t{b}\n", &a[..8], &a[8..]),
        );
        assert_eq!(key(spaced.as_bytes()), KEY);
        let comment = xml("2.0", &hash, &format!("{a}<!-- a note -->{b}"));
        assert_eq!(key(comment.as_bytes()), KEY);
    }

    /// Without this check a damaged key file gives a wrong key without a word.
    #[test]
    fn a_hash_that_is_there_has_to_be_right() {
        let base64 = STANDARD.encode(KEY);
        for (version, data) in [("2.0", HEX), ("1.00", &base64)] {
            let with = |hash: &str| xml(version, &format!(" Hash=\"{hash}\""), data);
            assert_eq!(key(with(HASH).as_bytes()), KEY);
            assert_eq!(problem(with("00000000")), KeyFileProblem::HashMismatch);
            // Three bytes, five bytes, an odd number of digits, no digit.
            for hash in ["73337F", "73337F4700", "73337F4", "73337F4X"] {
                assert_eq!(
                    problem(with(hash)),
                    KeyFileProblem::MalformedHash,
                    "{version} {hash}"
                );
            }
        }
        let changed = HEX.replacen('3', "4", 1);
        assert_eq!(
            problem(xml("2.0", &format!(" Hash=\"{HASH}\""), &changed)),
            KeyFileProblem::HashMismatch
        );
    }

    #[test]
    fn a_missing_or_empty_hash_is_accepted() {
        for hash in ["", " Hash=\"\"", " Hash=\" \""] {
            assert_eq!(key(xml("2.0", hash, HEX).as_bytes()), KEY, "{hash}");
        }
    }

    #[test]
    fn a_database_opens_databases_but_locks_no_new_one() {
        for second in [signature::KDBX, signature::KDB] {
            let database = [&signature::COMMON[..], &second, b"content"].concat();
            assert_eq!(key(&database), sha256(&[&database]));
            assert_eq!(
                KeyFile::parse_for_new_key(&database).err(),
                Some(Error::KeyFile(KeyFileProblem::IsDatabase))
            );
        }
        // Everything else is treated as before.
        let half = [&signature::COMMON[..], b"content"].concat();
        for content in [&half[..], KEY, b""] {
            let new = KeyFile::parse_for_new_key(content).unwrap();
            assert_eq!(new.0.expose(), key(content));
        }
        let wrong = xml("2.0", " Hash=\"00000000\"", HEX);
        assert_eq!(
            KeyFile::parse_for_new_key(wrong.as_bytes()).err(),
            Some(Error::KeyFile(KeyFileProblem::HashMismatch))
        );
    }

    #[test]
    fn damaged_xml_key_files_are_errors_and_not_other_files() {
        let hash = format!(" Hash=\"{HASH}\"");
        let good = xml("2.0", &hash, HEX);
        for len in 60..good.len() {
            let part = &good[..len];
            assert_eq!(problem(part), KeyFileProblem::NotWellFormed, "{part}");
        }
        assert_eq!(
            problem(xml("3.0", &hash, HEX)),
            KeyFileProblem::UnsupportedVersion
        );
        assert_eq!(
            problem(xml("", &hash, HEX)),
            KeyFileProblem::UnsupportedVersion
        );
        assert_eq!(problem(xml("2.0", &hash, "")), KeyFileProblem::NoKey);
        assert_eq!(
            problem(xml("2.0", &hash, "3031X2")),
            KeyFileProblem::MalformedKey
        );
        assert_eq!(
            problem(xml("2.0", &hash, "303")),
            KeyFileProblem::MalformedKey
        );
        assert_eq!(
            problem(xml("1.0", "", "!!!!")),
            KeyFileProblem::MalformedKey
        );
        assert_eq!(
            problem(xml("1.0", "", "&amp;AAA")),
            KeyFileProblem::NotWellFormed
        );
        assert_eq!(
            problem(xml("2.0", &hash, &format!("{HEX}\u{200B}"))),
            KeyFileProblem::MalformedKey
        );
        assert_eq!(problem("<KeyFile/>"), KeyFileProblem::NotWellFormed);
        assert_eq!(problem("<KeyFile></KeyFile>"), KeyFileProblem::NoKey);
        // Text in another encoding before the root element.
        let mut latin = b"<!-- \xE4 -->".to_vec();
        latin.extend(good.as_bytes());
        assert_eq!(problem(latin), KeyFileProblem::NotWellFormed);
    }

    /// A reader that goes on behind the end or takes the parts of two keys
    /// together gets a key that no other program finds.
    #[test]
    fn a_second_key_is_an_error_and_not_another_key() {
        let hash = format!(" Hash=\"{HASH}\"");
        let good = xml("2.0", &hash, HEX);
        let element = "<KeyFile>";
        let second = &good[good.find(element).unwrap()..];
        for behind in [
            second,
            &second.replace("Hash", "Has"),
            "x",
            "<![CDATA[x]]>",
            "&#65;",
            "<X/>",
            "<X></X>",
        ] {
            let content = format!("{good}{behind}");
            assert_eq!(problem(content), KeyFileProblem::NotWellFormed, "{behind}");
        }
        for (once, twice) in [
            ("</Data>", format!("</Data><Data>{HEX}</Data>")),
            ("</Data>", "</Data><Data/>".into()),
            ("</Key>", format!("</Key><Key><Data>{HEX}</Data></Key>")),
            ("</Version>", "</Version><Version>2.0</Version>".into()),
        ] {
            let content = good.replace(once, &twice);
            assert_eq!(problem(content), KeyFileProblem::NotWellFormed, "{twice}");
        }
        // What XML allows behind the end.
        for behind in ["\r\n\t ", "<!-- x -->", "<?x y?>\n"] {
            assert_eq!(key(format!("{good}{behind}").as_bytes()), KEY);
        }
    }

    /// The original reads the key in all of them.
    #[test]
    fn letters_as_numbers_and_white_space_of_all_kinds() {
        let hash = format!(" Hash=\"{HASH}\"");
        let base64 = STANDARD.encode(KEY);
        for space in [
            "\u{A0}",
            "\u{85}\u{2003}\u{2028}\u{3000}",
            "&#13;&#xA;",
            "&#160;",
        ] {
            let data = format!("{}{space}{}", &HEX[..8], &HEX[8..]);
            assert_eq!(key(xml("2.0", &hash, &data).as_bytes()), KEY, "{space}");
            let data = format!("{}{space}{}", &base64[..8], &base64[8..]);
            assert_eq!(key(xml("1.0", "", &data).as_bytes()), KEY, "{space}");
        }
        let data = format!("&#51;{}", &HEX[1..]);
        assert_eq!(key(xml("&#50;.&#x30;", &hash, &data).as_bytes()), KEY);
    }

    /// The original does not take it for a key file of its own. With another
    /// key than the original has the database would not open.
    #[test]
    fn a_key_file_in_a_namespace_is_any_other_file() {
        let good = xml("2.0", "", HEX);
        let other = good.replace("<KeyFile>", "<KeyFile xmlns=\"a\">");
        assert_eq!(key(other.as_bytes()), sha256(&[other.as_bytes()]));
        for same in ["<KeyFile xmlns:a=\"a\">", "<KeyFile xmlns=\"\">"] {
            assert_eq!(key(good.replace("<KeyFile>", same).as_bytes()), KEY);
        }
    }

    #[test]
    fn xml_in_other_encodings() {
        let text = xml("2.0", &format!(" Hash=\"{HASH}\""), HEX);
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend(text.as_bytes());
        assert_eq!(key(&bom), KEY);
        let units = || core::iter::once(0xFEFF).chain(text.encode_utf16());
        let little: Vec<u8> = units().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = units().flat_map(u16::to_be_bytes).collect();
        assert_eq!(key(&little), KEY);
        assert_eq!(key(&big), KEY);
    }

    #[test]
    fn raw_and_hexadecimal_keys() {
        assert_eq!(key(KEY), KEY);
        assert_eq!(key(HEX.as_bytes()), KEY);
        assert_eq!(key(HEX.to_lowercase().as_bytes()), KEY);
    }

    #[test]
    fn any_other_file_is_hashed() {
        let line = format!("{HEX}\n");
        let no_hex = HEX.replacen('3', "g", 1);
        let others: [&[u8]; 9] = [
            b"",
            b"a",
            &[7; 31],
            &[7; 33],
            &[0xFF; 64],
            line.as_bytes(),
            no_hex.as_bytes(),
            b"<html><body>KeyFile</body></html>",
            b"\xFF\xFE<\x00\x00\xD8",
        ];
        for content in others {
            assert_eq!(key(content), sha256(&[content]));
        }
        let large = vec![3; 100_000];
        assert_eq!(key(&large), sha256(&[&large]));
    }

    #[test]
    fn hostile_files_end_in_an_error() {
        assert_eq!(
            problem(vec![0; MAX_KEY_FILE_SIZE + 1]),
            KeyFileProblem::TooLarge
        );
        let deep = format!("<KeyFile>{}", "<X>".repeat(200_000));
        assert_eq!(problem(deep), KeyFileProblem::NotWellFormed);
        let entities = "<!DOCTYPE KeyFile [<!ENTITY a \"0123456789\"><!ENTITY b \"&a;&a;\">]>\
                        <KeyFile><Meta><Version>2.0</Version></Meta>\
                        <Key><Data Hash=\"73337F47\">&b;</Data></Key></KeyFile>";
        assert_eq!(problem(entities), KeyFileProblem::NotWellFormed);
    }

    #[test]
    fn new_key_files() {
        let fixed = write_version_2(&SecretKey::copy_of(KEY).unwrap()).unwrap();
        let expected = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<KeyFile>\r\n\t<Meta>\r\n\
                        \t\t<Version>2.0</Version>\r\n\t</Meta>\r\n\t<Key>\r\n\
                        \t\t<Data Hash=\"73337F47\">\r\n\
                        \t\t\t30313233 34353637 38396162 63646566\r\n\
                        \t\t\t6768696A 6B6C6D6E 6F707172 73747576\r\n\
                        \t\t</Data>\r\n\t</Key>\r\n</KeyFile>\r\n";
        assert_eq!(core::str::from_utf8(fixed.expose()), Ok(expected));

        let (content, component) = KeyFile::create().unwrap();
        assert_eq!(key(content.expose()), component.0.expose());
        assert_eq!(component.0.len(), 32);
        let (other, _) = KeyFile::create().unwrap();
        assert_ne!(content.expose(), other.expose());
    }
}
