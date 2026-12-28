//! Damaged lists of a folder. Whatever a server sends: nothing breaks, nothing
//! takes for ever, and no name gets out that is not one of a file in the folder
//! (NET-17).

use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use keemesh_sync::target::{Folder, Place, Target, TargetError};

use crate::{
    disk::list,
    server::Server,
    support::{control::User, http::Answer, rng::Rng},
};

/// What means something in a list or in an address.
const PIECES: [&str; 40] = [
    "<",
    ">",
    "/",
    "\"",
    "&",
    ";",
    "&amp;",
    "&#0;",
    "&#x2F;",
    "&#xD800;",
    "&#99999999999;",
    "&b;",
    "<!--",
    "-->",
    "<![CDATA[",
    "]]>",
    "<?x",
    "?>",
    "<!DOCTYPE x [<!ENTITY b \"c\">]>",
    "<!ENTITY b SYSTEM \"file:///\">",
    " xmlns:d=\"DAV:\"",
    " xmlns=\"\"",
    "</d:response>",
    "<d:response>",
    "<d:href>",
    "</d:href>",
    "<d:collection/>",
    "<d:status>",
    "%2F",
    "%2E%2e",
    "%00",
    "%",
    "../",
    "/./",
    "http://x/",
    "://",
    "?",
    "\r\n",
    "\0",
    "\u{FEFF}",
];

fn change(rng: &mut Rng, data: &mut Vec<u8>) {
    for _ in 0..=rng.below(4) {
        change_once(rng, data);
    }
}

/// Changes only texts between the tags, so that the document stays one and the
/// damage gets further.
fn change_texts(rng: &mut Rng, data: &mut Vec<u8>) {
    let pieces: Vec<&str> = PIECES
        .into_iter()
        .filter(|piece| !piece.contains(['<', '>', '\0', '&']))
        .collect();
    for _ in 0..200 {
        let at = rng.below(data.len());
        let before = data[..at].iter().rev();
        let bracket = before.clone().find(|byte| matches!(byte, b'<' | b'>'));
        if bracket != Some(&b'>') || before.count() < 60 {
            continue;
        }
        if rng.below(3) == 0 && data[at].is_ascii_alphanumeric() {
            data[at] = rng.one_of(b"0159AFafxZ+/=. ");
        } else {
            data.splice(at..at, rng.one_of(&pieces).bytes());
        }
        if rng.below(3) == 0 {
            break;
        }
    }
}

fn change_once(rng: &mut Rng, data: &mut Vec<u8>) {
    if data.is_empty() {
        data.push(b'<');
    }
    let at = rng.below(data.len());
    let length = rng.one_of(&[1, 8, 64, 512]);
    let end = (at + rng.below(length) + 1).min(data.len());
    match rng.below(10) {
        0 => data[at] ^= 1 << rng.below(8),
        1 => data[at] = u8::try_from(rng.below(256)).unwrap(),
        2 => drop(data.drain(at..end)),
        3 => {
            let part = data[at..end].to_vec();
            let place = rng.below(data.len() + 1);
            data.splice(place..place, part);
        }
        4..7 => {
            let piece = rng.one_of(&PIECES);
            data.splice(at..at, piece.bytes());
        }
        7 | 8 => {
            let piece = rng.one_of(&PIECES);
            let end = (at + piece.len()).min(data.len());
            data.splice(at..end, piece.bytes());
        }
        _ if rng.below(4) == 0 => data.truncate(at),
        _ => data[at..end].fill(b"<%/&0"[rng.below(5)]),
    }
}

/// A list as servers write them, different every time.
fn whole_list(rng: &mut Rng) -> Vec<u8> {
    let folder = [
        "/my%20folder/",
        "/my%20folder",
        "http://127.0.0.1/my%20folder/",
    ];
    let folder = rng.one_of(&folder);
    let response = |address: &str, properties: &str| {
        format!(
            "<d:response>\n<d:href>{address}</d:href>\n<d:propstat>\n<d:prop>{properties}\
             </d:prop>\n<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\n"
        )
    };
    let mut items = vec![response(
        folder,
        "<d:resourcetype><d:collection/></d:resourcetype>",
    )];
    for number in 0..rng.below(6) {
        let number = rng.one_of(&["", "", "0", "1"]).to_owned() + &"9".repeat(number / 4);
        let name = rng.one_of(&[
            "a%20b.kdbx",
            ".a%20b.kdbx.keemesh-tmp-0",
            "%C3%A4&amp;",
            "x",
        ]);
        let start = rng.one_of(&["/my%20folder/", "/my%20folder/sub/", "/other/", ""]);
        let size = rng.number() >> rng.below(64);
        let day = rng.below(40);
        items.push(response(
            &format!("{start}{number}{name}"),
            &format!(
                "<d:resourcetype/><d:getcontentlength>{size}</d:getcontentlength>\
                 <d:getlastmodified>Sun, {day:02} Jan 2027 14:05:59 GMT</d:getlastmodified>\
                 <d:getetag>\"{size:x}\"</d:getetag>"
            ),
        ));
    }
    if rng.below(2) == 0 {
        items.reverse();
    }
    list(&items.concat()).content
}

/// Checks everything that comes out, and says what it was.
fn judge(server: &Server) -> &'static str {
    let mut target = server.target();
    let user = User::new();
    let listing = match target.list(Folder::OfDatabase, &user) {
        Ok(listing) => listing,
        Err(TargetError::Refused) => return "refused",
        Err(TargetError::NotReachable) => return "not reachable",
        Err(TargetError::TooLarge) => return "too large",
        Err(error) => panic!("{error}"),
    };
    for item in &listing.items {
        let name = item.name.as_str();
        assert!(!matches!(name, "" | "." | ".."), "{name:?}");
        assert!(!name.contains(['/', '\0']), "{name:?}");
    }
    // The same answer to a look at the database.
    match target.look(Place::Database, &user) {
        Ok(Some(_)) => "list and look",
        Ok(None) => "list, and no file",
        Err(_) => "list",
    }
}

fn number(name: &str) -> Option<u64> {
    Some(std::env::var(name).ok()?.parse().expect("a number"))
}

/// Usually a few thousand lists. The variable `KEEMESH_LISTS` chooses more, and
/// `KEEMESH_FIRST_SEED` others.
#[test]
fn damaged_lists() {
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    let seeds: Range<u64> = first..first + number("KEEMESH_LISTS").unwrap_or(2000);
    let next = AtomicU64::new(seeds.start);
    let tally = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let answer = Arc::new(Mutex::new(Vec::new()));
                let sent = Arc::clone(&answer);
                let server = Server::new(None, move |visit| {
                    if visit.request().is_some() {
                        let _ = visit.stream.write_all(&sent.lock().unwrap());
                    }
                });
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= seeds.end {
                        break;
                    }
                    *answer.lock().unwrap() = damaged_answer(&mut Rng::new(seed));
                    let result = std::panic::catch_unwind(|| judge(&server));
                    let result = result.unwrap_or_else(|_| panic!("seed {seed}"));
                    *tally.lock().unwrap().entry(result).or_insert(0) += 1;
                }
            });
        }
    });
    let tally = tally.into_inner().unwrap();
    println!("{tally:?}");
    // The changes must neither break everything nor nothing.
    for result in ["refused", "list", "list and look"] {
        let count = tally.get(result).copied().unwrap_or(0);
        assert!(
            count > (seeds.end - seeds.start) / 100,
            "{result}: {tally:?}"
        );
    }
}

/// Usually only the document is damaged, so that the damage gets further.
fn damaged_answer(rng: &mut Rng) -> Vec<u8> {
    let mut document = whole_list(rng);
    let is_head_damaged = rng.below(8) == 0;
    if !is_head_damaged {
        if rng.below(3) == 0 {
            change(rng, &mut document);
        } else {
            change_texts(rng, &mut document);
        }
    }
    let mut bytes = Answer::new(207)
        .with("Date", "Sun, 31 Jan 2027 14:05:59 GMT")
        .content(document)
        .bytes();
    if is_head_damaged {
        let end = bytes.len().min(100);
        let mut head: Vec<u8> = bytes.drain(..end).collect();
        change(rng, &mut head);
        bytes.splice(0..0, head);
    }
    bytes
}
