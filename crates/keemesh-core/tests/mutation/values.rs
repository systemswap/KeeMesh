//! Texts that a hostile database can have in its fields: addresses of
//! one-time codes, references from field to field, numbers, times and
//! identifiers at the borders of what they can be.

use crate::maker::Maker;

/// The fields that the computations look at.
const FIELDS: [&str; 20] = [
    "Title",
    "UserName",
    "Password",
    "URL",
    "Notes",
    "otp",
    "TimeOtp-Secret",
    "TimeOtp-Secret-Hex",
    "TimeOtp-Secret-Base32",
    "TimeOtp-Secret-Base64",
    "TimeOtp-Length",
    "TimeOtp-Period",
    "TimeOtp-Algorithm",
    "TOTP Seed",
    "TOTP Settings",
    "HmacOtp-Secret",
    "HmacOtp-Counter",
    "Own",
    "_etm_position",
    "",
];

pub(crate) fn field_name(dice: &mut Maker) -> &'static str {
    dice.one_of(&FIELDS)
}

const NUMBERS: [&str; 24] = [
    "0",
    "-1",
    "1",
    "6",
    "8",
    "10",
    "30",
    "255",
    "256",
    "257",
    "65536",
    "86400",
    "86401",
    "2147483647",
    "2147483648",
    "-2147483648",
    "4294967295",
    "4294967296",
    "9223372036854775807",
    "-9223372036854775808",
    "18446744073709551615",
    "99999999999999999999999999",
    "1.5",
    " +7 ",
];

/// A number at one of the borders.
pub(crate) fn number(dice: &mut Maker) -> String {
    dice.one_of(&NUMBERS).into()
}

const KEYS: [&str; 14] = [
    "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
    "gezdgnbvgy3tqojq gezd-gnbv",
    "GEZDGNBVGY3TQOJQ======",
    "A",
    "=",
    "",
    "0189",
    "MZXW6YTBOI======X",
    "%47%45",
    "%",
    "%ZZ",
    "3132333435363738",
    "MTIzNDU2Nzg5MA==",
    "\u{e4}\u{20ac}",
];

const PARAMETERS: [&str; 16] = [
    "secret",
    "SECRET",
    "issuer",
    "algorithm",
    "digits",
    "period",
    "encoder",
    "counter",
    "key",
    "size",
    "step",
    "type",
    "encoding",
    "otpHashMode",
    "image",
    "",
];

const WORDS: [&str; 14] = [
    "SHA1",
    "SHA256",
    "SHA512",
    "HMAC-SHA-256",
    "MD5",
    "steam",
    "totp",
    "hotp",
    "Base32",
    "Example",
    "a:b:c",
    "a%3Ab",
    "\u{202e}",
    "%00%FF",
];

fn parameter(dice: &mut Maker) -> String {
    let name = dice.one_of(&PARAMETERS);
    let value = match dice.below(3) {
        0 => number(dice),
        1 => dice.one_of(&KEYS).into(),
        _ => dice.one_of(&WORDS).to_owned(),
    };
    let equals = if dice.once_in(20) { "" } else { "=" };
    format!("{name}{equals}{value}")
}

/// An address of one-time codes, right or wrong.
pub(crate) fn address(dice: &mut Maker) -> String {
    let start = dice.one_of(&[
        "otpauth://totp/",
        "otpauth://totp/",
        "otpauth://totp/Example:somebody",
        "OTPAUTH://TOTP/x",
        "otpauth://hotp/",
        "otpauth://steam/",
        "otpauth://",
        "otpauth-migration://offline",
        "",
    ]);
    let mut out = String::from(start);
    if !dice.once_in(20) {
        out.push('?');
    }
    if !dice.once_in(4) {
        out.push_str("secret=GEZDGNBVGY3TQOJQ&");
    }
    let most = if dice.once_in(50) { 2000 } else { 6 };
    for _ in 0..dice.below(most) {
        out.push_str(&parameter(dice));
        out.push_str(dice.one_of(&["&", "&", "&", ";", "&&", "#"]));
    }
    out
}

/// One reference, right or wrong.
fn reference(dice: &mut Maker) -> String {
    let wanted = dice.one_of(&["T", "U", "P", "A", "N", "I", "p", "O", "", "X", "TT"]);
    let searched = dice.one_of(&["T", "U", "P", "A", "N", "I", "O", "i", "", "X"]);
    let text = match dice.below(5) {
        0 => "a".into(),
        1 => "{REF:".into(),
        2 => "example".into(),
        3 => dice.text(),
        _ => number(dice),
    };
    let end = if dice.once_in(15) { "" } else { "}" };
    format!("{{REF:{wanted}@{searched}:{text}{end}")
}

/// A text with references. Every entry that has one of these fields is likely
/// to be the target of another one, so loops and doubling are common.
pub(crate) fn references(dice: &mut Maker) -> String {
    let most = if dice.once_in(50) { 300 } else { 5 };
    (0..=dice.below(most))
        .map(|_| {
            let between = dice.one_of(&["a", "", " ", "{", "}", "example"]);
            reference(dice) + between
        })
        .collect()
}

const TIMES: [&str; 14] = [
    "2024-02-29T12:30:01Z",
    "0001-01-01T00:00:00Z",
    "9999-12-31T23:59:59Z",
    "99999-12-31T23:59:59Z",
    "2024-02-29T12:30:01.25+14:00",
    "2023-02-29T00:00:00Z",
    "AAAAAAAAAAA=",
    "/////////38=",
    "AAAAAAAAAIA=",
    "//////////8=",
    "JXQl3Q4AAAA=",
    "JXQl3Q4AAAA",
    "never",
    " JXQl3Q4AAAA= ",
];

const IDENTIFIERS: [&str; 7] = [
    "AAAAAAAAAAAAAAAAAAAAAA==",
    "dG9wLWdyb3VwLS0tLS0tMQ==",
    "/////////////////////w==",
    " aWNvbi1ibHVlLS0tLTAwMQ==\n",
    "aWNvbi1ibHVlLS0tLTAwMQ",
    "AAAA",
    "",
];

const OTHERS: [&str; 16] = [
    "True",
    "False",
    "true",
    "null",
    "Null",
    "yes",
    "",
    " ",
    "\r\n\t",
    "#FF0000",
    "red",
    "{USERNAME}{TAB}{PASSWORD}{ENTER}",
    "{TOTP}{CMD:/calc/}{T-REPLACE-RX:/a/b/c/}",
    "a;b,c;;a",
    "\u{85}\u{a0}\u{2028}",
    "]]><!--",
];

/// Any text for any element.
pub(crate) fn text(dice: &mut Maker) -> String {
    match dice.below(16) {
        0..3 => number(dice),
        3 | 4 => dice.one_of(&TIMES).into(),
        5 | 6 => dice.one_of(&IDENTIFIERS).into(),
        7..10 => dice.one_of(&OTHERS).into(),
        10 | 11 => address(dice),
        12 | 13 => references(dice),
        14 => dice.text().repeat(dice.below(2000)),
        _ => dice.text(),
    }
}
