//! Takes good files apart, damages one part, and packs everything again so
//! that all hashes and codes fit.

use std::sync::LazyLock;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{kdbx::Limits, xml as product};

use crate::{
    bytes, compare, doc,
    forge::{self, Field, Forge, Stream},
    maker::Maker,
    samples::{self, RICH, Sample},
    support::{self, CLASSIC, PASSWORD, TestKey, default_key},
    tree, values,
    xml::{self, Node},
};

/// A damaged file and its key.
pub(crate) struct Case {
    pub(crate) data: Vec<u8>,
    pub(crate) key: TestKey,
    /// Whether the file was packed by the [`Forge`], so that it can show the
    /// fields of the file.
    pub(crate) is_forged: bool,
}

type Make = fn(&mut Maker) -> Case;

/// The kinds of damage. The first two need no password.
pub(crate) const FAMILIES: [(&str, Make); 8] = [
    ("file", whole_file),
    ("proven-header", proven_header),
    ("inner-header", inner_header),
    ("compressed", compressed),
    ("payload", payload),
    ("document", document_bytes),
    ("tree", document_tree),
    ("values", hostile_values),
];

/// The content of a good file: the document with readable protected values,
/// and the fields of the inner header.
#[derive(Clone)]
struct Content {
    tree: Node,
    attachments: Vec<Field>,
}

/// The documents of the corpus that exist in plain text: the sources of the
/// files of the other program, and the exports of the original.
static DOCUMENTS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut out = vec![CLASSIC.to_owned(), RICH.to_owned()];
    let mut exports: Vec<_> = std::fs::read_dir(samples::folder().join("exports"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("original-")
        })
        .collect();
    exports.sort();
    let texts = exports.iter().map(std::fs::read_to_string);
    out.extend(texts.map(Result::unwrap));
    out
});

/// The files of the corpus. Those whose key takes long are left out.
static FILES: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    let mut files = samples::samples();
    files.retain(|file| !file.name.contains("realistic") && !file.name.contains("long"));
    files
});

/// Settings of a file: every combination, with a key that costs nothing.
fn forge(dice: &mut Maker) -> Forge {
    let old = dice.once_in(4);
    let start = if old {
        Forge::version_3_1()
    } else {
        Forge::default()
    };
    Forge {
        minor: if old {
            1
        } else {
            u16::try_from(dice.below(3)).unwrap()
        },
        cipher: dice.one_of(&[forge::AES256, forge::CHACHA20, forge::TWOFISH]),
        compress: !dice.once_in(3),
        stream: dice.one_of(&[forge::SALSA20, forge::STREAM_CHACHA20]),
        block_size: dice.one_of(&[500, 10_000, 1 << 20]),
        ..start
    }
}

/// A document of the corpus, or one with random content.
fn content(dice: &mut Maker, forge: &Forge) -> Content {
    if dice.once_in(3) {
        let mut maker = Maker::new(dice.number(), true);
        let document = product::write(&maker.database(0), &Limits::DESKTOP).unwrap();
        let file = doc::unlocked_bytes(
            document.xml.expose(),
            &document.attachments,
            document.inner_key,
        );
        let mut tree = support::decrypted(&file);
        let attachments = document.attachments.iter();
        let mut attachments: Vec<Field> = attachments
            .map(|a| (3, [&[a.is_protected().into()], a.data().expose()].concat()))
            .collect();
        if forge.major == 3 {
            list_attachments(&mut tree, &attachments);
            attachments.clear();
        }
        return Content { tree, attachments };
    }
    let mut tree = xml::parse(dice.one_of(&DOCUMENTS).as_bytes());
    tree.visit_mut(&mut |node| {
        for (name, _) in &mut node.attrs {
            if name == "ProtectInMemory" {
                *name = "Protected".into();
            }
        }
    });
    let mut attachments = Vec::new();
    if forge.major == 4 {
        compare::times_to_kdbx_4(&mut tree);
        for (protected, data) in compare::take_binaries(&mut tree) {
            attachments.push((3, [&[u8::from(protected)][..], &data].concat()));
        }
    }
    Content { tree, attachments }
}

/// Puts the contents of attachments into the document, as in KDBX 3.1.
fn list_attachments(tree: &mut Node, attachments: &[Field]) {
    let binaries = attachments.iter().enumerate().map(|(id, (_, field))| Node {
        name: "Binary".into(),
        attrs: vec![
            ("ID".into(), id.to_string()),
            (
                "Protected".into(),
                if field[0] == 0 { "False" } else { "True" }.into(),
            ),
        ],
        text: STANDARD.encode(&field[1..]),
        ..Node::default()
    });
    let list = Node {
        name: "Binaries".into(),
        children: binaries.collect(),
        ..Node::default()
    };
    let meta = tree.children.iter_mut().find(|node| node.name == "Meta");
    meta.unwrap().children.push(list);
}

const INNER_KEY: [u8; 64] = [7; 64];

fn fields(forge: &Forge, content: &Content) -> Vec<Field> {
    let mut inner = vec![
        (1, forge.stream.to_le_bytes().to_vec()),
        (2, INNER_KEY.to_vec()),
    ];
    inner.extend(content.attachments.iter().cloned());
    inner
}

/// The document as it is stored: whatever is marked is encrypted, one value
/// after the other.
fn stored(forge: &Forge, content: &Content) -> Vec<u8> {
    let mut stream = Stream::new(forge.stream, &INNER_KEY);
    let mut tree = content.tree.clone();
    tree.visit_mut(&mut |node| {
        if node.flag("Protected") {
            let content = match node.name.as_str() {
                // The content of an attachment in KDBX 3.1.
                "Binary" => STANDARD.decode(node.text.trim()).unwrap_or_default(),
                _ => node.text.clone().into_bytes(),
            };
            node.text = STANDARD.encode(stream.apply(&content));
        }
    });
    xml::write(&tree)
}

fn forged(data: Vec<u8>) -> Case {
    Case {
        data,
        key: default_key(),
        is_forged: true,
    }
}

/// Any byte of a file, as it can happen to a file without anybody's
/// intention. Everybody can make the plain hash of the header fit.
fn whole_file(dice: &mut Maker) -> Case {
    let sample = &FILES[dice.below(FILES.len())];
    let mut data = sample.data.clone();
    let len = forge::read_header(&data).header_len;
    let is_new = data[10] == 4;
    if is_new && dice.once_in(2) {
        let mut header = data[..len].to_vec();
        bytes::change(dice, &mut header);
        let new_len = header.len();
        header.extend(&data[len..]);
        data = header;
        if data.len() >= new_len + 32 {
            forge::fix_header_hash(&mut data, new_len);
        }
    } else {
        bytes::change(dice, &mut data);
    }
    Case {
        data,
        key: sample.key.clone(),
        is_forged: false,
    }
}

/// A dictionary of public custom data with random items.
fn dictionary(dice: &mut Maker) -> Vec<u8> {
    let kinds = [0x04, 0x05, 0x08, 0x0C, 0x0D, 0x18, 0x42, 0x77];
    let items: Vec<forge::Item> = (0..dice.below(6))
        .map(|_| {
            let kind = dice.one_of(&kinds);
            let size = match kind {
                0x04 | 0x0C => 4,
                0x05 | 0x0D => 8,
                0x08 => 1,
                _ => dice.below(40),
            };
            let value = (0..size).map(|_| u8::from(dice.once_in(2))).collect();
            (kind, dice.text(), value)
        })
        .collect();
    forge::write_dictionary(&items)
}

/// Fields that are missing, doubled, unknown, in another order or with
/// another content.
fn change_fields(dice: &mut Maker, fields: &mut Vec<Field>) {
    for _ in 0..=dice.below(3) {
        let at = dice.below(fields.len().max(1));
        match dice.below(8) {
            0 if !fields.is_empty() => drop(fields.remove(at)),
            1 if !fields.is_empty() => {
                let twin = fields[at].clone();
                fields.push(twin);
            }
            2 | 3 => {
                let id = u8::try_from(1 + dice.below(255)).unwrap();
                let content = dice.text().into_bytes();
                let place = dice.below(fields.len() + 1);
                fields.insert(place, (id, content));
            }
            4 => {
                let place = dice.below(fields.len() + 1);
                fields.insert(place, (12, dictionary(dice)));
            }
            5 => fields.rotate_left(at),
            _ if !fields.is_empty() => bytes::change(dice, &mut fields[at].1),
            _ => {}
        }
        fields.retain(|(id, _)| *id != 0);
    }
}

/// The outer header of somebody who knows the password: the hash and the code
/// of the header fit, whatever it says.
fn proven_header(dice: &mut Maker) -> Case {
    let forge = forge(dice);
    let content = content(dice, &forge);
    let inner = fields(&forge, &content);
    let mut outer = forge.outer(&inner);
    change_fields(dice, &mut outer);
    let header = forge.header(&outer);
    let mut xml = stored(&forge, &content);
    if forge.major == 3 {
        xml = with_header_hash(&xml, &header);
    }
    let payload = pack(&forge, &forge.payload(&inner, &xml));
    forged(forge.file_from_header(header, &payload, PASSWORD))
}

/// A document may have been changed so much that it has no place for it.
fn with_header_hash(xml: &[u8], header: &[u8]) -> Vec<u8> {
    match str::from_utf8(xml) {
        Ok(_) => forge::with_header_hash(xml, header),
        Err(_) => xml.to_vec(),
    }
}

fn pack(forge: &Forge, payload: &[u8]) -> Vec<u8> {
    if forge.compress {
        forge::gzip(payload)
    } else {
        payload.to_vec()
    }
}

/// Packs a document and its inner header.
fn file(forge: &Forge, inner: &[Field], xml: &[u8]) -> Case {
    let header = forge.header(&forge.outer(inner));
    let xml = if forge.major == 3 {
        with_header_hash(xml, &header)
    } else {
        xml.to_vec()
    };
    let payload = pack(forge, &forge.payload(inner, &xml));
    forged(forge.file_from_header(header, &payload, PASSWORD))
}

fn inner_header(dice: &mut Maker) -> Case {
    let forge = Forge {
        major: 4,
        ..forge(dice)
    };
    let content = content(dice, &forge);
    let mut inner = fields(&forge, &content);
    let xml = stored(&forge, &content);
    let outer = forge.outer(&inner);
    change_fields(dice, &mut inner);
    let payload = pack(&forge, &forge.payload(&inner, &xml));
    forged(forge.file_from_header(forge.header(&outer), &payload, PASSWORD))
}

/// The compressed stream itself: its header, its blocks and its checksum.
fn compressed(dice: &mut Maker) -> Case {
    let forge = Forge {
        compress: true,
        ..forge(dice)
    };
    let content = content(dice, &forge);
    let inner = fields(&forge, &content);
    let header = forge.header(&forge.outer(&inner));
    let mut xml = stored(&forge, &content);
    if forge.major == 3 {
        xml = with_header_hash(&xml, &header);
    }
    let payload = forge.payload(&inner, &xml);
    let mut packed = match dice.below(4) {
        // Two streams behind each other, which belong together.
        0 => {
            let (first, second) = payload.split_at(dice.below(payload.len()));
            [forge::gzip(first), forge::gzip(second)].concat()
        }
        // A name, a comment and more in front of the content.
        1 => {
            let mut encoder = flate2::GzBuilder::new()
                .extra(dice.text())
                .filename(dice.text().replace('\0', ""))
                .comment(dice.text().replace('\0', ""))
                .write(Vec::new(), flate2::Compression::none());
            std::io::Write::write_all(&mut encoder, &payload).unwrap();
            encoder.finish().unwrap()
        }
        _ => forge::gzip(&payload),
    };
    if !dice.once_in(4) {
        bytes::change(dice, &mut packed);
    }
    forged(forge.file_from_header(header, &packed, PASSWORD))
}

fn change_text(dice: &mut Maker, data: &mut Vec<u8>) {
    if dice.once_in(2) {
        bytes::change_letters(dice, data);
    } else {
        bytes::change(dice, data);
    }
}

/// Any byte of the content, compressed again with a checksum that fits.
fn payload(dice: &mut Maker) -> Case {
    let forge = forge(dice);
    let content = content(dice, &forge);
    let inner = fields(&forge, &content);
    let mut payload = forge.payload(&inner, &stored(&forge, &content));
    change_text(dice, &mut payload);
    let header = forge.header(&forge.outer(&inner));
    forged(forge.file_from_header(header, &pack(&forge, &payload), PASSWORD))
}

/// Any byte of the document.
fn document_bytes(dice: &mut Maker) -> Case {
    let forge = forge(dice);
    let content = content(dice, &forge);
    let mut xml = stored(&forge, &content);
    change_text(dice, &mut xml);
    file(&forge, &fields(&forge, &content), &xml)
}

/// The document as a tree. The result is always well-formed, and what is
/// marked as protected is encrypted correctly.
fn document_tree(dice: &mut Maker) -> Case {
    let forge = forge(dice);
    let mut content = content(dice, &forge);
    tree::change(dice, &mut content.tree);
    file(&forge, &fields(&forge, &content), &stored(&forge, &content))
}

/// Fields that are computed when they are shown: one-time codes and
/// references. The document itself is as good as before.
fn hostile_values(dice: &mut Maker) -> Case {
    let forge = forge(dice);
    let mut content = content(dice, &forge);
    let mut fresh = Maker::new(dice.number(), true);
    let often = 1 + dice.below(3);
    content.tree.visit_mut(&mut |node| {
        if !matches!(node.name.as_str(), "Entry") || !fresh.once_in(often) {
            return;
        }
        for _ in 0..=fresh.below(4) {
            let value = match fresh.below(3) {
                0 => values::address(&mut fresh),
                1 => values::references(&mut fresh),
                _ => values::text(&mut fresh),
            };
            let is_protected = fresh.once_in(2);
            let leaf = |name: &str, text: String, attrs| Node {
                name: name.into(),
                text,
                attrs,
                ..Node::default()
            };
            let mark = vec![("Protected".to_owned(), "True".to_owned())];
            let mark = if is_protected { mark } else { Vec::new() };
            let name = values::field_name(&mut fresh);
            node.children
                .retain(|child| child.name != "String" || child.child_text("Key") != name);
            node.children.push(Node {
                name: "String".into(),
                children: vec![
                    leaf("Key", name.into(), Vec::new()),
                    leaf("Value", value, mark),
                ],
                ..Node::default()
            });
        }
    });
    file(&forge, &fields(&forge, &content), &stored(&forge, &content))
}
