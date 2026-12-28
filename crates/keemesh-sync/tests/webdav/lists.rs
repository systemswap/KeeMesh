//! Lists of a folder, in every form and size (NET-17).

use std::{fmt::Write as _, io::Write};

use keemesh_sync::target::{Folder, Listing, Target, TargetError};

use crate::{
    disk::list,
    server::Server,
    support::{control::User, http::Answer},
};

const FOLDER: &str = "<d:response><d:href>/my%20folder/</d:href><d:propstat><d:prop>\
    <d:resourcetype><d:collection/></d:resourcetype></d:prop>\
    <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>";

fn item(address: &str) -> String {
    format!("<d:response><d:href>{address}</d:href></d:response>")
}

fn list_from(answer: Answer) -> Result<Listing, TargetError> {
    let server = Server::answering(move |_| answer.clone());
    server.target().list(Folder::OfDatabase, &User::new())
}

fn names(listing: &Listing) -> Vec<&str> {
    let items = listing.items.iter();
    items.map(|item| item.name.as_str()).collect()
}

/// Only what lies in the folder counts, however its address is written.
#[test]
fn addresses_of_every_kind() {
    let addresses = [
        "/my%20folder/1",
        "/my folder/2",
        "http://127.0.0.1/my%20folder/3",
        "https://inner.example:8443/my%20folder/4",
        "5",
        "/my%20folder/6/",
        "/%6Dy%20f%6fl%64er/%37",
        "/my%20folder/M%C3%BCsli%26",
        // Not in it.
        "/other/x",
        "/my%20folder/sub/x",
        "/my%20folder/../x",
        "/my%20folder/%2e%2e",
        "/my%20folder/..%2Fx",
        "/x",
        "",
    ];
    let items: String = addresses.iter().map(|it| item(it)).collect();
    let listing = list_from(list(&(FOLDER.to_owned() + &items))).unwrap();
    assert_eq!(
        names(&listing),
        ["1", "2", "3", "4", "5", "6", "7", "Müsli&"]
    );
}

/// The folder has to be in its own list, as a folder. An empty list of something
/// else would mean that nothing is there.
#[test]
fn a_list_of_something_else() {
    assert_eq!(list_from(list(FOLDER)).unwrap().items.len(), 0);
    for items in [
        String::new(),
        item("/my%20folder/1"),
        item("/my%20folder/"),
        FOLDER.replace("folder", "other"),
        "<d:response><d:href>/my%20folder/</d:href>\
         <d:status>HTTP/1.1 200 OK</d:status></d:response>"
            .to_owned(),
    ] {
        let error = list_from(list(&items)).unwrap_err();
        assert_eq!(error, TargetError::Refused, "{items}");
    }
    // The right document with the status of something else.
    let mut answer = list(FOLDER);
    answer.status = 200;
    assert_eq!(list_from(answer).unwrap_err(), TargetError::Refused);
    // It can also come last, and other items can be broken.
    let gone = "<d:response><d:href>/my%20folder/gone</d:href>\
                <d:status>HTTP/1.1 404 Not Found</d:status></d:response>";
    let listing = list_from(list(&format!("{}{gone}{FOLDER}", item("1")))).unwrap();
    assert_eq!(names(&listing), ["1"]);
}

#[test]
fn a_document_with_entities_is_refused() {
    let growing = "<!DOCTYPE x [<!ENTITY a \"aaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>";
    let answer = list(&(FOLDER.to_owned() + &item("&b;")));
    let text = String::from_utf8(answer.content.clone()).unwrap();
    let text = text.replace("?>\n", &format!("?>\n{growing}"));
    assert_eq!(
        list_from(answer.content(text)).unwrap_err(),
        TargetError::Refused
    );
}

fn long_list(count: usize, length: usize) -> Answer {
    let mut items = FOLDER.to_owned();
    for number in 0..count {
        write!(items, "{}", item(&format!("{number:0length$}"))).unwrap();
    }
    list(&items)
}

/// As many as fit into the limit work. More is an error that says so, and not a
/// list in which something is missing.
#[test]
fn the_size_of_a_list_is_limited() {
    let answer = long_list(50_000, 10);
    assert!(answer.content.len() < 4 * 1024 * 1024);
    assert_eq!(list_from(answer).unwrap().items.len(), 50_000);

    let answer = long_list(100_000, 10);
    assert!(answer.content.len() > 4 * 1024 * 1024);
    assert_eq!(list_from(answer).unwrap_err(), TargetError::TooLarge);

    let size = |extra: usize| {
        let answer = list(FOLDER);
        let spaces = 4 * 1024 * 1024 + extra - answer.content.len();
        let content = [answer.content.clone(), vec![b' '; spaces]].concat();
        list_from(answer.content(content)).map(|listing| listing.items.len())
    };
    assert_eq!(size(0), Ok(0));
    assert_eq!(size(1), Err(TargetError::TooLarge));
}

/// Some servers close the connection at the end of a list. The document itself
/// says whether it is whole, but a server that does so is asked to be sure all the
/// same.
#[test]
fn a_list_that_is_cut_off() {
    let whole = list(&(FOLDER.to_owned() + &item("1"))).bytes();
    for end in (0..whole.len()).step_by(7).chain([whole.len() - 2]) {
        let part = whole[..end].to_vec();
        let server = Server::new(None, move |visit| {
            visit.request();
            let _ = visit.stream.write_all(&part);
        });
        let listing = server.target().list(Folder::OfDatabase, &User::new());
        assert_eq!(listing.unwrap_err(), TargetError::NotReachable, "{end}");
    }
}
