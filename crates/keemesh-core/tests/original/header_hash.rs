//! The hash of the outer header in KDBX 3.1: this program accepts the same
//! ways to write it down as the original (KDBX-12).

use keemesh_core::{kdbx::Limits, xml};

use crate::{
    forge::{self, Forge},
    support::{CLASSIC, PASSWORD, default_key, unlock},
    tool::{Original, each},
};

/// Ways to write the hash. `HASH` stands for it, `A` for its first letter as a
/// number, `REST` for what follows, `ONE` and `TWO` for its parts, `BARE` for
/// the hash without the sign at its end.
const FORMS: [&str; 30] = [
    "<HeaderHash>HASH</HeaderHash>",
    "<HeaderHash>\r\n\t HASH \r\n</HeaderHash>",
    "<HeaderHash>ONE\r\n\t TWO</HeaderHash>",
    "<HeaderHash>ONE\u{a0}TWO</HeaderHash>",
    "<HeaderHash>ONE\u{2003}TWO</HeaderHash>",
    "<HeaderHash>ONE\u{85}TWO</HeaderHash>",
    "<HeaderHash>&#A;REST</HeaderHash>",
    "<HeaderHash>ONE&#10;&#32;&#9;&#13;TWO</HeaderHash>",
    "<HeaderHash>ONE&amp;TWO</HeaderHash>",
    "<HeaderHash>ONE&unknown;TWO</HeaderHash>",
    "<HeaderHash><![CDATA[HASH]]></HeaderHash>",
    "<HeaderHash>ONE<![CDATA[ TWO ]]></HeaderHash>",
    "<HeaderHash>ONE<!-- a -->TWO</HeaderHash>",
    "<HeaderHash>ONE<?a b?>TWO</HeaderHash>",
    "<HeaderHash>ONE<?a b:c?>TWO</HeaderHash>",
    "<HeaderHash>ONE<?a:b c?>TWO</HeaderHash>",
    "<HeaderHash>ONE<?:a b?>TWO</HeaderHash>",
    "<HeaderHash>ONE<A/>TWO</HeaderHash>",
    "<HeaderHash>HASH<A>a</A></HeaderHash>",
    "<HeaderHash> \r\n </HeaderHash>",
    "<HeaderHash>&#32;</HeaderHash>",
    "<HeaderHash></HeaderHash>",
    "<HeaderHash>HASHHASH</HeaderHash>",
    "<HeaderHash>AAAA</HeaderHash>",
    "<HeaderHash>BARE</HeaderHash>",
    "<HeaderHash>AAAA</HeaderHash><HeaderHash>HASH</HeaderHash>",
    "<HeaderHash>HASH</HeaderHash><HeaderHash>AAAA</HeaderHash>",
    "<HeaderHash>HASH</HeaderHash><HeaderHash>HASH</HeaderHash>",
    "<HeaderHash></HeaderHash><HeaderHash>HASH</HeaderHash>",
    "<HeaderHash></HeaderHash><HeaderHash>AAAA</HeaderHash>",
];

fn file_with(form: &str) -> Vec<u8> {
    let forge = Forge::version_3_1();
    let (inner, xml) = forge.parts(CLASSIC);
    let header = forge.header(&forge.outer(&inner));
    let xml = String::from_utf8(forge::with_header_hash(&xml, &header)).unwrap();
    let (front, rest) = xml.split_once("<HeaderHash>").unwrap();
    let (hash, behind) = rest.split_once("</HeaderHash>").unwrap();
    let element = form
        .replace("HASH", hash)
        .replace("ONE", &hash[..20])
        .replace("TWO", &hash[20..])
        .replace("BARE", hash.trim_end_matches('='))
        .replace("REST", &hash[1..])
        .replace("#A;", &format!("#{};", hash.as_bytes()[0]));
    let xml = format!("{front}{element}{behind}");
    forge.file_from_parts(&inner, xml.as_bytes(), PASSWORD)
}

#[test]
fn the_same_forms_are_accepted() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut wrong = Vec::new();
    for forms in FORMS.chunks(6) {
        let results = each(forms, |form| {
            let data = file_with(form);
            let key = default_key();
            let theirs = original.export(&data, &key);
            let ours = unlock(&data, &key)
                .and_then(|(file, _)| xml::read(&file.payload, &Limits::DESKTOP).map(|_| ()));
            (ours, theirs.map(|_| ()))
        });
        for (form, (ours, theirs)) in forms.iter().zip(results) {
            if ours.is_ok() != theirs.is_ok() {
                wrong.push((form, ours, theirs));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
