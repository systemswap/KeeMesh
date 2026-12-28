//! The side of the server in a login with NTLM version 2 ([MS-NLMP]).

use hmac::{Hmac, KeyInit, Mac};
use md4::{Digest, Md4};
use md5::Md5;

/// What the server sends as a surprise. It may be the same every time in a test.
const CHALLENGE: [u8; 8] = *b"surprise";

const START: &[u8; 8] = b"NTLMSSP\0";

/// UTF-16, signing, sealing, NTLM, keys of 128 bits, a key that the client has
/// chosen, and what follows below.
const FLAGS: u32 = 0xE28A_8235;

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Whether this is the first message of a client.
pub(crate) fn is_greeting(message: &[u8]) -> bool {
    message.starts_with(START) && message[8..12] == [1, 0, 0, 0]
}

/// The answer to the first message.
pub(crate) fn challenge(time: u64) -> Vec<u8> {
    let name = utf16("SERVER");
    let mut information = Vec::new();
    for (kind, value) in [
        (2_u16, name.clone()),
        (1, name.clone()),
        (7, time.to_le_bytes().to_vec()),
        (0, vec![]),
    ] {
        information.extend(kind.to_le_bytes());
        information.extend(u16::try_from(value.len()).unwrap().to_le_bytes());
        information.extend(value);
    }
    let mut message = START.to_vec();
    message.extend(2_u32.to_le_bytes());
    let mut start = 56;
    let mut place = |message: &mut Vec<u8>, content: &[u8]| {
        let length = u16::try_from(content.len()).unwrap().to_le_bytes();
        message.extend(length);
        message.extend(length);
        message.extend(u32::try_from(start).unwrap().to_le_bytes());
        start += content.len();
    };
    place(&mut message, &name);
    message.extend(FLAGS.to_le_bytes());
    message.extend(CHALLENGE);
    message.extend([0; 8]);
    place(&mut message, &information);
    message.extend([6, 1, 0, 0, 0, 0, 0, 15]);
    message.extend(name);
    message.extend(information);
    message
}

/// The name of the user, the domain and the key of the session, if the proof is
/// right. Otherwise only the name and the domain.
pub(crate) fn check(message: &[u8], password: &str) -> (String, String, Option<Vec<u8>>) {
    assert!(message.starts_with(START) && message[8..12] == [3, 0, 0, 0]);
    let part = |at: usize| {
        let length = u16::from_le_bytes([message[at], message[at + 1]]);
        let start = u32::from_le_bytes(message[at + 4..at + 8].try_into().unwrap());
        &message[usize::try_from(start).unwrap()..][..usize::from(length)]
    };
    let text = |at| {
        let units = part(at).chunks(2);
        let units: Vec<u16> = units.map(|it| u16::from_le_bytes([it[0], it[1]])).collect();
        String::from_utf16(&units).unwrap()
    };
    let (response, domain, user, key) = (part(20), text(28), text(36), part(52));
    let hash = Md4::digest(utf16(password));
    let identity = [utf16(&user.to_uppercase()), utf16(&domain)].concat();
    let hash = mac(&hash, &[&identity]);
    let (proof, rest) = response.split_at(16);
    let is_right = mac(&hash, &[&CHALLENGE, rest]) == proof;
    let key = is_right.then(|| rc4(&mac(&hash, &[proof]), key));
    (user, domain, key)
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut mac = Hmac::<Md5>::new_from_slice(key).unwrap();
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().to_vec()
}

/// Encrypts and decrypts.
fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut state: Vec<u8> = (0..=255).collect();
    let mut j = 0_u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0_u8, 0_u8);
    let next = |byte: &u8| {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(usize::from(i), usize::from(j));
        let sum = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        byte ^ state[usize::from(sum)]
    };
    data.iter().map(next).collect()
}

#[test]
fn the_cipher_is_the_right_one() {
    // From the article that made the method known.
    let expected = [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3];
    assert_eq!(rc4(b"Key", b"Plaintext"), expected);
}
