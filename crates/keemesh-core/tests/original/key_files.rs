//! Key files in unusual forms: with each of them this program opens what the
//! original opens (KDBX-14, KDBX-12).

use keemesh_core::{crypto::NoControl, key::KeyFile};
use sha2::{Digest, Sha256};

use crate::{
    forge::Forge,
    support::{CLASSIC, PASSWORD, TestKey, default_key, plain, save_plain, unlock, writable},
    tool::{Original, each},
};

const KEY: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
const HEX: &str = "303132333435363738396162636465666768696A6B6C6D6E6F70717273747576";
const BASE64: &str = "MDEyMzQ1Njc4OWFiY2RlZmdoaWprbG1ub3BxcnN0dXY=";

fn with_key_file(content: &[u8]) -> TestKey {
    TestKey {
        password: None,
        key_file: Some(content.to_vec()),
    }
}

fn file(version: &str, attribute: &str, data: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<KeyFile><Meta><Version>{version}</Version>\
         </Meta><Key><Data{attribute}>{data}</Data></Key></KeyFile>"
    )
}

/// Which key a program takes from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// The one that is written in it.
    Key,
    /// The hash of the whole file.
    Hash,
    Nothing,
}

/// Forms for which the programs differ: a damaged key file is never used like
/// any other file, two keys are never one, and space around the hash does no
/// harm (KDBX-14). First what this program does, then the original.
const DIFFERENT: [(&str, Taken, Taken); 5] = [
    ("entity", Taken::Nothing, Taken::Hash),
    ("cut off", Taken::Nothing, Taken::Hash),
    ("something behind", Taken::Nothing, Taken::Hash),
    ("two keys", Taken::Nothing, Taken::Key),
    ("hash with space", Taken::Key, Taken::Nothing),
];

fn forms() -> Vec<(&'static str, String)> {
    let hash = " Hash=\"73337F47\"";
    let v2 = file("2.0", hash, HEX);
    vec![
        ("version 2", v2.clone()),
        ("version 1", file("1.0", "", BASE64)),
        (
            "a letter as its number",
            file("2.0", hash, &format!("&#51;{}", &HEX[1..])),
        ),
        (
            "a letter as its number, 1",
            file("1.0", "", &format!("&#77;{}", &BASE64[1..])),
        ),
        (
            "a line end as its number",
            file(
                "2.0",
                hash,
                &format!("{}&#13;&#10;{}", &HEX[..8], &HEX[8..]),
            ),
        ),
        (
            "a line end as its number, 1",
            file(
                "1.0",
                "",
                &format!("{}&#xD;&#xA;{}", &BASE64[..8], &BASE64[8..]),
            ),
        ),
        ("version as numbers", file("&#50;.0", hash, HEX)),
        (
            "hash as numbers",
            file("2.0", " Hash=\"&#55;3337F47\"", HEX),
        ),
        ("hash with space", file("2.0", " Hash=\" 73337F47 \"", HEX)),
        ("hash of an empty text", file("2.0", " Hash=\"\"", HEX)),
        ("hash is wrong", file("2.0", " Hash=\"73337F48\"", HEX)),
        ("hash is short", file("2.0", " Hash=\"7333\"", HEX)),
        ("hash is long", file("2.0", " Hash=\"73337F4700\"", HEX)),
        (
            "no-break space",
            file("2.0", hash, &format!("{}\u{a0}{}", &HEX[..8], &HEX[8..])),
        ),
        (
            "no-break space, 1",
            file(
                "1.0",
                "",
                &format!("{}\u{a0}{}", &BASE64[..8], &BASE64[8..]),
            ),
        ),
        (
            "em space, 1",
            file(
                "1.0",
                "",
                &format!("{}\u{2003}{}", &BASE64[..8], &BASE64[8..]),
            ),
        ),
        (
            "white space of all kinds",
            file(
                "2.0",
                hash,
                &format!(
                    "{}\u{85}\u{2003}\u{2028}\u{202f}\u{3000}{}",
                    &HEX[..8],
                    &HEX[8..]
                ),
            ),
        ),
        (
            "no-break space as number",
            file("2.0", hash, &format!("{}&#160;{}", &HEX[..8], &HEX[8..])),
        ),
        (
            "zero width space",
            file("2.0", hash, &format!("{}\u{200b}{}", &HEX[..8], &HEX[8..])),
        ),
        (
            "zero width no-break space",
            file("2.0", hash, &format!("{}\u{feff}{}", &HEX[..8], &HEX[8..])),
        ),
        ("version with no-break space", file("2.0\u{a0}", hash, HEX)),
        ("version with space inside", file("2 .0", hash, HEX)),
        ("version with plus", file("+2.0", hash, HEX)),
        ("version of one number and dot", file("2.", hash, HEX)),
        ("version of four numbers", file("2.0.0.1", hash, HEX)),
        ("version of five numbers", file("2.0.0.1.1", hash, HEX)),
        ("version 2.x", file("2.x", hash, HEX)),
        (
            "hash with inner space",
            file("2.0", " Hash=\"73 337F47\"", HEX),
        ),
        (
            "hash in small letters",
            file("2.0", " Hash=\"73337f47\"", HEX),
        ),
        ("hash of version 1", file("1.0", hash, BASE64)),
        (
            "wrong hash of version 1",
            file("1.0", " Hash=\"73337F48\"", BASE64),
        ),
        (
            "two attributes",
            file("2.0", " Hash=\"73337F47\" a=\"b\"", HEX),
        ),
        ("no version", v2.replace("<Version>2.0</Version>", "")),
        ("version 2.1", file("2.1", hash, HEX)),
        ("version of one number", file("2", hash, HEX)),
        ("version 1.1", file("1.1", "", BASE64)),
        ("version 3.0", file("3.0", hash, HEX)),
        ("version with space", file(" 2.0 ", hash, HEX)),
        ("version 02.00", file("02.00", hash, HEX)),
        (
            "unknown elements",
            v2.replace("<Meta>", "<Meta><A>b</A>")
                .replace("<Key>", "<X/><Key><A/>"),
        ),
        (
            "key in front of meta",
            format!(
                "<KeyFile><Key><Data{hash}>{HEX}</Data></Key><Meta><Version>2.0</Version></Meta></KeyFile>"
            ),
        ),
        ("no declaration", v2.split_once('\n').unwrap().1.to_owned()),
        ("small letters", file("2.0", hash, &HEX.to_lowercase())),
        ("cdata", file("2.0", hash, &format!("<![CDATA[{HEX}]]>"))),
        (
            "comment",
            file(
                "2.0",
                hash,
                &format!("{}<!-- a -->{}", &HEX[..8], &HEX[8..]),
            ),
        ),
        ("doctype", v2.replacen('\n', "<!DOCTYPE KeyFile>", 1)),
        (
            "entity",
            v2.replacen('\n', "<!DOCTYPE KeyFile [<!ENTITY a \"3\">]>", 1)
                .replace(">3031", ">&a;031"),
        ),
        ("short key", file("1.0", "", "AAAA")),
        (
            "two keys",
            v2.replace("</Data>", &format!("</Data><Data>{HEX}</Data>")),
        ),
        ("cut off", v2[..v2.len() - 5].to_owned()),
        ("something behind", format!("{v2}x")),
        (
            "another namespace",
            v2.replace("<KeyFile>", "<KeyFile xmlns=\"a\">"),
        ),
        (
            "empty namespace",
            v2.replace("<KeyFile>", "<KeyFile xmlns=\"\">"),
        ),
        ("prefix", v2.replace("<KeyFile>", "<KeyFile xmlns:a=\"a\">")),
        ("other xml", "<a>b</a>".into()),
        (
            "space in front",
            format!("\n{}", v2.split_once('\n').unwrap().1),
        ),
        (
            "bare",
            format!(
                "<KeyFile><Meta><Version>2.0</Version></Meta><Key><Data>{HEX}</Data></Key></KeyFile>"
            ),
        ),
        ("no padding", file("1.0", "", BASE64.trim_end_matches('='))),
        ("empty data", file("2.0", "", "")),
        ("hex line", format!("{HEX}\n")),
        ("empty root", "<KeyFile/>".into()),
    ]
}

#[test]
fn every_form_gives_the_key_of_the_original() {
    let Some(original) = Original::find() else {
        return;
    };
    let forge = Forge::default();
    let (opened, _) = unlock(&forge.file(CLASSIC, PASSWORD), &default_key()).unwrap();
    let (content, settings) = (plain(&opened), writable(&opened.settings));
    let locked_with = |key: &[u8]| {
        let mut settings = settings.clone();
        let composite = with_key_file(key).composite();
        let transformed = settings.renew_key(&composite, &NoControl).unwrap();
        save_plain(&content, &settings, &transformed).unwrap()
    };
    let by_key = locked_with(KEY);

    let mut wrong = Vec::new();
    for forms in forms().chunks(6) {
        let results = each(forms, |(_, form)| {
            let by_hash = locked_with(&Sha256::digest(form.as_bytes()));
            let taken = |opens: &dyn Fn(&[u8]) -> bool| match (opens(&by_key), opens(&by_hash)) {
                (true, false) => Taken::Key,
                (false, true) => Taken::Hash,
                (false, false) => Taken::Nothing,
                (true, true) => panic!("both keys"),
            };
            let key = with_key_file(form.as_bytes());
            let is_good = KeyFile::parse(form.as_bytes()).is_ok();
            (
                taken(&|data| is_good && unlock(data, &key).is_ok()),
                taken(&|data| original.export(data, &key).is_ok()),
            )
        });
        for ((name, _), (ours, theirs)) in forms.iter().zip(results) {
            let different = DIFFERENT.iter().find(|(other, ..)| other == name);
            let is_right = different.map_or(ours == theirs, |(_, one, another)| {
                (ours, theirs) == (*one, *another)
            });
            if !is_right {
                wrong.push((*name, ours, theirs));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
