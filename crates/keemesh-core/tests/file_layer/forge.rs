//! A second implementation of KDBX 3.1 and 4 that shares no code with the
//! one under test, only the cryptographic libraries.
//!
//! It exists for two reasons. It shows the fields of both headers exactly as
//! they stand in a file, and it writes files that no program writes: unknown
//! fields, wrong sizes, values that do not fit together. It is a tool for
//! tests: seeds are fixed and nothing is checked.

use std::io::{Read, Write};

use aes::cipher::{
    BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit, StreamCipher, block_padding::Pkcs7,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::Mac;
use sha2::{Digest, Sha256, Sha512};

use crate::{compare, xml};

pub(crate) const AES256: [u8; 16] =
    *b"\x31\xc1\xf2\xe6\xbf\x71\x43\x50\xbe\x58\x05\x21\x6a\xfc\x5a\xff";
pub(crate) const TWOFISH: [u8; 16] =
    *b"\xad\x68\xf2\x9f\x57\x6f\x4b\xb9\xa3\x6a\xd4\x7a\xf9\x65\x34\x6c";
pub(crate) const CHACHA20: [u8; 16] =
    *b"\xd6\x03\x8a\x2b\x8b\x6f\x4c\xb5\xa5\x24\x33\x9a\x31\xdb\xb5\x9a";

pub(crate) const KDF_AES: [u8; 16] =
    *b"\xc9\xd9\xf3\x9a\x62\x8a\x44\x60\xbf\x74\x0d\x08\xc1\x8a\x4f\xea";
/// The second identifier for AES-KDF that some programs write.
pub(crate) const KDF_AES_OTHER: [u8; 16] =
    *b"\x7c\x02\xbb\x82\x79\xa7\x4a\xc0\x92\x7d\x11\x4a\x00\x64\x82\x38";
pub(crate) const KDF_ARGON2D: [u8; 16] =
    *b"\xef\x63\x6d\xdf\x8c\x29\x44\x4b\x91\xf7\xa9\xa4\x03\xe3\x0a\x0c";
pub(crate) const KDF_ARGON2ID: [u8; 16] =
    *b"\x9e\x29\x8b\x19\x56\xdb\x47\x73\xb2\x3d\xfc\x3e\xc6\xf0\xa1\xe6";

pub(crate) const SALSA20: u32 = 2;
pub(crate) const STREAM_CHACHA20: u32 = 3;

/// Size of the HMAC blocks if nothing else is said.
const BLOCK_SIZE: usize = 1 << 20;

const SEED: [u8; 32] = *b"fixed seed of a test database...";
const START_BYTES: [u8; 32] = [5; 32];

/// Number and value of a header field.
pub(crate) type Field = (u8, Vec<u8>);

/// Type, name and raw value of an item of a variant dictionary.
pub(crate) type Item = (u8, String, Vec<u8>);

pub(crate) fn write_dictionary(items: &[Item]) -> Vec<u8> {
    let mut out = vec![0x00, 0x01];
    for (kind, name, value) in items {
        out.push(*kind);
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend((value.len() as u32).to_le_bytes());
        out.extend(value);
    }
    out.push(0);
    out
}

pub(crate) fn read_dictionary(data: &[u8]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut cursor = Cursor { data, position: 2 };
    loop {
        let kind = cursor.take(1)[0];
        if kind == 0 {
            return items;
        }
        let len = cursor.u32();
        let name = String::from_utf8(cursor.take(len).to_vec()).expect("UTF-8");
        let len = cursor.u32();
        items.push((kind, name, cursor.take(len).to_vec()));
    }
}

pub(crate) fn kdf_aes(identifier: [u8; 16], rounds: u64) -> Vec<Item> {
    vec![
        (0x42, "$UUID".into(), identifier.to_vec()),
        (0x05, "R".into(), rounds.to_le_bytes().to_vec()),
        (0x42, "S".into(), SEED.to_vec()),
    ]
}

pub(crate) fn kdf_argon2(
    identifier: [u8; 16],
    memory: u64,
    iterations: u64,
    lanes: u32,
    version: u32,
) -> Vec<Item> {
    vec![
        (0x42, "$UUID".into(), identifier.to_vec()),
        (0x05, "I".into(), iterations.to_le_bytes().to_vec()),
        (0x05, "M".into(), memory.to_le_bytes().to_vec()),
        (0x04, "P".into(), lanes.to_le_bytes().to_vec()),
        (0x42, "S".into(), SEED.to_vec()),
        (0x04, "V".into(), version.to_le_bytes().to_vec()),
    ]
}

struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> &'a [u8] {
        let part = &self.data[self.position..self.position + len];
        self.position += len;
        part
    }

    fn u16(&mut self) -> usize {
        u16::from_le_bytes(self.take(2).try_into().unwrap()).into()
    }

    fn u32(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }
}

/// Everything a file contains, decrypted but not interpreted. The document is
/// as it is stored: protected values are still encrypted.
#[derive(Debug, Default)]
pub(crate) struct Container {
    pub(crate) major: usize,
    pub(crate) minor: usize,
    pub(crate) outer: Vec<Field>,
    /// Content of the closing field of the outer header.
    pub(crate) outer_end: Vec<u8>,
    pub(crate) header_len: usize,
    /// Sizes of the HMAC blocks without the closing one.
    pub(crate) blocks: Vec<usize>,
    /// The payload behind the cipher, as it was packed.
    pub(crate) packed: Vec<u8>,
    pub(crate) inner: Vec<Field>,
    /// Content of the closing field of the inner header.
    pub(crate) inner_end: Vec<u8>,
    pub(crate) xml: Vec<u8>,
}

impl Container {
    pub(crate) fn outer_field(&self, id: u8) -> &[u8] {
        let found = self.outer.iter().find(|(other, _)| *other == id);
        found.map(|(_, value)| value.as_slice()).expect("the field")
    }

    pub(crate) fn inner_field(&self, id: u8) -> &[u8] {
        let found = self.inner.iter().find(|(other, _)| *other == id);
        found.map(|(_, value)| value.as_slice()).expect("the field")
    }

    /// The protected values in the order of the document.
    pub(crate) fn protected_values(&self) -> Vec<String> {
        let id = u32::from_le_bytes(self.inner_field(1).try_into().unwrap());
        let mut stream = Stream::new(id, self.inner_field(2));
        let mut values = Vec::new();
        xml::parse(&self.xml).visit_mut(&mut |node| {
            if node.flag("Protected") {
                let value = STANDARD.decode(node.text.trim()).expect("Base64");
                values.push(String::from_utf8(stream.apply(&value)).expect("UTF-8"));
            }
        });
        values
    }
}

/// The numbers of fields in their order.
pub(crate) fn ids(fields: &[Field]) -> Vec<u8> {
    fields.iter().map(|(id, _)| *id).collect()
}

/// Reads the outer header of any version.
pub(crate) fn read_header(data: &[u8]) -> Container {
    let mut cursor = Cursor { data, position: 8 };
    let (minor, major) = (cursor.u16(), cursor.u16());
    let mut outer = Vec::new();
    let outer_end = loop {
        let id = cursor.take(1)[0];
        let len = if major == 3 {
            cursor.u16()
        } else {
            cursor.u32()
        };
        let value = cursor.take(len).to_vec();
        if id == 0 {
            break value;
        }
        outer.push((id, value));
    };
    Container {
        major,
        minor,
        outer,
        outer_end,
        header_len: cursor.position,
        ..Container::default()
    }
}

/// Reads a file of KDBX 4 that is locked with a password.
pub(crate) fn read(data: &[u8], password: &str) -> Container {
    let mut file = read_header(data);
    let header = &data[..file.header_len];
    let transformed = derive(&composite(password), &read_dictionary(file.outer_field(11)));
    let seed = file.outer_field(4).to_vec();
    let mut cursor = Cursor {
        data,
        position: file.header_len,
    };
    assert_eq!(cursor.take(32), Sha256::digest(header).as_slice());
    let hmac_key = sha512(&[&seed, &transformed, &[1]]);
    let header_key = sha512(&[&u64::MAX.to_le_bytes(), &hmac_key]);
    assert_eq!(cursor.take(32), hmac(&header_key, &[header]));
    let mut payload = Vec::new();
    for index in 0u64.. {
        let stored = cursor.take(32);
        let len = cursor.u32();
        let block = cursor.take(len);
        let index = index.to_le_bytes();
        let key = sha512(&[&index, &hmac_key]);
        let size = (len as u32).to_le_bytes();
        assert_eq!(stored, hmac(&key, &[&index, &size, block]));
        if len == 0 {
            break;
        }
        file.blocks.push(len);
        payload.extend(block);
    }
    assert_eq!(cursor.position, data.len(), "nothing behind the last block");
    let key = sha256(&[&seed, &transformed]);
    let cipher: [u8; 16] = file.outer_field(2).try_into().unwrap();
    payload = crypt(&cipher, &key, file.outer_field(7), &payload, false);
    file.packed.clone_from(&payload);
    if file.outer_field(3) == [1, 0, 0, 0] {
        payload = gunzip(&payload);
    }
    let mut cursor = Cursor {
        data: &payload,
        position: 0,
    };
    loop {
        let id = cursor.take(1)[0];
        let len = cursor.u32();
        let value = cursor.take(len).to_vec();
        if id == 0 {
            file.inner_end = value;
            break;
        }
        file.inner.push((id, value));
    }
    file.xml = payload[cursor.position..].to_vec();
    file
}

/// Settings for a file to be written.
#[derive(Clone)]
pub(crate) struct Forge {
    pub(crate) major: u16,
    pub(crate) minor: u16,
    pub(crate) cipher: [u8; 16],
    pub(crate) compress: bool,
    pub(crate) kdf: Vec<Item>,
    /// Algorithm of the protected values.
    pub(crate) stream: u32,
    /// Values that stand in the outer header instead of the ones that are
    /// really used. The hashes of the header fit the changed header.
    pub(crate) claimed: Vec<Field>,
    /// Further fields of the outer header, with the place before which they
    /// are inserted.
    pub(crate) extra_outer: Vec<(usize, Field)>,
    /// Further fields of the inner header in the same way.
    pub(crate) extra_inner: Vec<(usize, Field)>,
    pub(crate) block_size: usize,
}

impl Default for Forge {
    fn default() -> Self {
        Forge {
            major: 4,
            minor: 1,
            cipher: AES256,
            compress: true,
            kdf: kdf_aes(KDF_AES, 10),
            stream: STREAM_CHACHA20,
            claimed: Vec::new(),
            extra_outer: Vec::new(),
            extra_inner: Vec::new(),
            block_size: BLOCK_SIZE,
        }
    }
}

impl Forge {
    pub(crate) fn version_3_1() -> Self {
        Forge {
            major: 3,
            stream: SALSA20,
            ..Forge::default()
        }
    }

    /// Turns a plain XML export into a file.
    pub(crate) fn file(&self, plain_xml: &str, password: &str) -> Vec<u8> {
        let (inner, xml) = self.parts(plain_xml);
        self.file_from_parts(&inner, &xml, password)
    }

    /// Fields of the inner header and the XML document as they are stored:
    /// values with `ProtectInMemory` are encrypted, and in KDBX 4 times are
    /// converted and attachments are moved to the inner header.
    pub(crate) fn parts(&self, plain_xml: &str) -> (Vec<Field>, Vec<u8>) {
        let mut tree = xml::parse(plain_xml.as_bytes());
        let key = vec![7; 64];
        let mut inner = vec![(1, self.stream.to_le_bytes().to_vec()), (2, key.clone())];
        if self.major >= 4 {
            compare::times_to_kdbx_4(&mut tree);
            for (protected, data) in compare::take_binaries(&mut tree) {
                inner.push((3, [&[u8::from(protected)][..], &data].concat()));
            }
        }
        let mut stream = Stream::new(self.stream, &key);
        tree.visit_mut(&mut |node| {
            if node.flag("ProtectInMemory") {
                node.attrs.retain(|(name, _)| name != "ProtectInMemory");
                node.attrs.push(("Protected".into(), "True".into()));
                node.text = STANDARD.encode(stream.apply(node.text.as_bytes()));
            }
        });
        for (place, field) in self.extra_inner.iter().rev() {
            inner.insert(*place, field.clone());
        }
        (inner, xml::write(&tree))
    }

    pub(crate) fn file_from_parts(&self, inner: &[Field], xml: &[u8], password: &str) -> Vec<u8> {
        let mut payload = self.payload(inner, xml);
        if self.compress {
            payload = gzip(&payload);
        }
        self.file_from_payload(inner, &payload, password)
    }

    /// Inner header and XML document in one piece, before the compression.
    pub(crate) fn payload(&self, inner: &[Field], xml: &[u8]) -> Vec<u8> {
        let mut payload = Vec::new();
        if self.major >= 4 {
            for (id, value) in inner.iter().chain([&(0, Vec::new())]) {
                payload.push(*id);
                payload.extend((value.len() as u32).to_le_bytes());
                payload.extend(value);
            }
        }
        payload.extend(xml);
        payload
    }

    /// The fields of the outer header without the closing one.
    pub(crate) fn outer(&self, inner: &[Field]) -> Vec<Field> {
        let kdf = |name: &str| {
            let item = self.kdf.iter().find(|(_, other, _)| other == name);
            item.map(|(_, _, value)| value.clone()).unwrap_or_default()
        };
        let mut fields = vec![
            (2, self.cipher.to_vec()),
            (3, u32::from(self.compress).to_le_bytes().to_vec()),
            (4, SEED.to_vec()),
        ];
        if self.major == 3 {
            fields.push((5, kdf("S")));
            fields.push((6, kdf("R")));
            fields.push((7, self.iv()));
            fields.push((8, inner[1].1.clone()));
            fields.push((9, START_BYTES.to_vec()));
            fields.push((10, inner[0].1.clone()));
        } else {
            fields.push((7, self.iv()));
            fields.push((11, write_dictionary(&self.kdf)));
        }
        for (place, field) in self.extra_outer.iter().rev() {
            fields.insert(*place, field.clone());
        }
        for (id, value) in &self.claimed {
            for field in fields.iter_mut().filter(|(other, _)| other == id) {
                field.1.clone_from(value);
            }
        }
        fields
    }

    fn iv(&self) -> Vec<u8> {
        vec![9; if self.cipher == CHACHA20 { 12 } else { 16 }]
    }

    /// The outer header with exactly these fields and the closing one.
    pub(crate) fn header(&self, fields: &[Field]) -> Vec<u8> {
        let mut out = b"\x03\xd9\xa2\x9a\x67\xfb\x4b\xb5".to_vec();
        out.extend(self.minor.to_le_bytes());
        out.extend(self.major.to_le_bytes());
        for (id, value) in fields.iter().chain([&(0, b"\r\n\r\n".to_vec())]) {
            out.push(*id);
            if self.major == 3 {
                out.extend((value.len() as u16).to_le_bytes());
            } else {
                out.extend((value.len() as u32).to_le_bytes());
            }
            out.extend(value);
        }
        out
    }

    /// Writes a file with exactly this payload, which is already compressed.
    pub(crate) fn file_from_payload(
        &self,
        inner: &[Field],
        payload: &[u8],
        password: &str,
    ) -> Vec<u8> {
        let header = self.header(&self.outer(inner));
        self.file_from_header(header, payload, password)
    }

    pub(crate) fn file_from_header(
        &self,
        header: Vec<u8>,
        payload: &[u8],
        password: &str,
    ) -> Vec<u8> {
        if self.major == 3 {
            return self.file_from_blocks(header, &self.hashed_blocks(payload), password);
        }
        let transformed = derive(&composite(password), &self.kdf);
        let key = sha256(&[&SEED, &transformed]);
        let mut out = header;
        let hmac_key = sha512(&[&SEED, &transformed, &[1]]);
        let header_key = sha512(&[&u64::MAX.to_le_bytes(), &hmac_key]);
        let (hash, code) = (Sha256::digest(&out), hmac(&header_key, &[&out]));
        out.extend(hash);
        out.extend(code);
        let encrypted = crypt(&self.cipher, &key, &self.iv(), payload, true);
        let blocks = encrypted.chunks(self.block_size).chain([&[][..]]);
        for (index, block) in (0u64..).zip(blocks) {
            let index = index.to_le_bytes();
            let len = (block.len() as u32).to_le_bytes();
            let block_key = sha512(&[&index, &hmac_key]);
            out.extend(hmac(&block_key, &[&index, &len, block]));
            out.extend(len);
            out.extend(block);
        }
        out
    }

    /// Writes a file of KDBX 3.1 with exactly these start bytes and blocks.
    pub(crate) fn file_from_blocks(
        &self,
        header: Vec<u8>,
        blocks: &[u8],
        password: &str,
    ) -> Vec<u8> {
        let transformed = derive(&composite(password), &self.kdf);
        let key = sha256(&[&SEED, &transformed]);
        let mut out = header;
        out.extend(crypt(&self.cipher, &key, &self.iv(), blocks, true));
        out
    }

    /// Start bytes and hashed blocks of KDBX 3.1.
    pub(crate) fn hashed_blocks(&self, payload: &[u8]) -> Vec<u8> {
        let mut plain = START_BYTES.to_vec();
        let blocks = payload.chunks(self.block_size).chain([&[][..]]);
        for (index, block) in (0u32..).zip(blocks) {
            plain.extend(index.to_le_bytes());
            if block.is_empty() {
                plain.extend([0; 32]);
            } else {
                plain.extend(Sha256::digest(block));
            }
            plain.extend((block.len() as u32).to_le_bytes());
            plain.extend(block);
        }
        plain
    }

    /// A file of KDBX 3.1 that states the hash of its header like the format
    /// demands.
    pub(crate) fn file_with_header_hash(&self, plain_xml: &str, password: &str) -> Vec<u8> {
        let (inner, xml) = self.parts(plain_xml);
        let header = self.header(&self.outer(&inner));
        let xml = with_header_hash(&xml, &header);
        self.file_from_parts(&inner, &xml, password)
    }
}

/// Adds the hash of `header` to a document of KDBX 3.1.
pub(crate) fn with_header_hash(xml: &[u8], header: &[u8]) -> Vec<u8> {
    let hash = STANDARD.encode(Sha256::digest(header));
    let text = String::from_utf8(xml.to_vec()).expect("UTF-8");
    text.replacen(
        "<Meta>",
        &format!("<Meta><HeaderHash>{hash}</HeaderHash>"),
        1,
    )
    .into_bytes()
}

/// The running key stream of the protected values.
pub(crate) enum Stream {
    Salsa(Box<salsa20::Salsa20>),
    ChaCha(Box<chacha20::ChaCha20>),
}

impl Stream {
    pub(crate) fn new(id: u32, key: &[u8]) -> Self {
        if id == SALSA20 {
            let iv = [0xE8, 0x30, 0x09, 0x4B, 0x97, 0x20, 0x5D, 0x2A];
            let cipher = salsa20::Salsa20::new_from_slices(&Sha256::digest(key), &iv);
            Stream::Salsa(Box::new(cipher.unwrap()))
        } else {
            let hash = Sha512::digest(key);
            let cipher = chacha20::ChaCha20::new_from_slices(&hash[..32], &hash[32..44]);
            Stream::ChaCha(Box::new(cipher.unwrap()))
        }
    }

    pub(crate) fn apply(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        match self {
            Stream::Salsa(cipher) => cipher.apply_keystream(&mut out),
            Stream::ChaCha(cipher) => cipher.apply_keystream(&mut out),
        }
        out
    }
}

pub(crate) fn composite(password: &str) -> [u8; 32] {
    Sha256::digest(Sha256::digest(password.as_bytes())).into()
}

pub(crate) fn derive(composite: &[u8; 32], kdf: &[Item]) -> [u8; 32] {
    let find = |name: &str| kdf.iter().find(|(_, other, _)| other == name);
    let get = |name: &str| find(name).map_or(&[][..], |(_, _, value)| value);
    let number = |name: &str| {
        let mut raw = [0; 8];
        raw[..get(name).len()].copy_from_slice(get(name));
        u64::from_le_bytes(raw)
    };
    let identifier = get("$UUID");
    if identifier == KDF_AES || identifier == KDF_AES_OTHER {
        use aes::cipher::BlockCipherEncrypt;
        let cipher = aes::Aes256::new_from_slice(get("S")).unwrap();
        let mut out = Vec::new();
        for half in composite.chunks(16) {
            let half: [u8; 16] = half.try_into().unwrap();
            let mut block = half.into();
            for _ in 0..number("R") {
                cipher.encrypt_block(&mut block);
            }
            out.extend(block);
        }
        return Sha256::digest(out).into();
    }
    let algorithm = if identifier == KDF_ARGON2D {
        argon2::Algorithm::Argon2d
    } else {
        argon2::Algorithm::Argon2id
    };
    let version = u32::try_from(number("V")).unwrap();
    let params = argon2::ParamsBuilder::new()
        .m_cost(u32::try_from(number("M") / 1024).unwrap())
        .t_cost(u32::try_from(number("I")).unwrap())
        .p_cost(u32::try_from(number("P")).unwrap())
        .data(argon2::AssociatedData::new(get("A")).unwrap())
        .build()
        .unwrap();
    let version = argon2::Version::try_from(version).unwrap();
    let mut out = [0; 32];
    let mut memory = vec![argon2::Block::new(); params.block_count()];
    argon2::Argon2::new_with_secret(get("K"), algorithm, version, params)
        .unwrap()
        .hash_password_into_with_memory(composite, get("S"), &mut out, &mut memory)
        .unwrap();
    out
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut mac = hmac::Hmac::<Sha256>::new_from_slice(key).unwrap();
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().to_vec()
}

fn sha512(parts: &[&[u8]]) -> Vec<u8> {
    Sha512::digest(parts.concat()).to_vec()
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    Sha256::digest(parts.concat()).into()
}

/// Makes the plain hash behind the header fit a header that was changed.
/// Anybody can do that; the HMAC next to it needs the key.
pub(crate) fn fix_header_hash(file: &mut [u8], header_len: usize) {
    let hash = Sha256::digest(&file[..header_len]);
    file[header_len..header_len + 32].copy_from_slice(&hash);
}

fn crypt(cipher: &[u8; 16], key: &[u8], iv: &[u8], data: &[u8], encrypt: bool) -> Vec<u8> {
    macro_rules! cbc {
        ($cipher:ty) => {
            if encrypt {
                cbc::Encryptor::<$cipher>::new_from_slices(key, iv)
                    .unwrap()
                    .encrypt_padded_vec::<Pkcs7>(data)
            } else {
                cbc::Decryptor::<$cipher>::new_from_slices(key, iv)
                    .unwrap()
                    .decrypt_padded_vec::<Pkcs7>(data)
                    .unwrap()
            }
        };
    }
    match *cipher {
        AES256 => cbc!(aes::Aes256),
        TWOFISH => cbc!(twofish::Twofish),
        _ => {
            let mut out = data.to_vec();
            chacha20::ChaCha20::new_from_slices(key, iv)
                .unwrap()
                .apply_keystream(&mut out);
            out
        }
    }
}

pub(crate) fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut decoder = flate2::read::GzDecoder::new(data);
    decoder.read_to_end(&mut out).expect("GZip data");
    out
}

pub(crate) fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}
