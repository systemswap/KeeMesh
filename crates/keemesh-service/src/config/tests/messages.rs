//! What the document says about a save that the user has not heard of (DB-09).

use super::*;

fn message(kind: MessageKind, file: &str) -> Message {
    Message {
        kind,
        file: file.into(),
    }
}

#[test]
fn a_message_stays_until_it_is_confirmed() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    let (original, beside) = (
        Path::new("/example/one.kdbx"),
        Path::new("/example/one (KeeMesh 1).kdbx"),
    );
    let told = message(MessageKind::SavedBeside, "/example/one.kdbx");
    config.register(registered(original, "One"));
    config.register_beside(original, beside);
    config.note_message(beside, told.clone());
    store.save_job(&config).run().unwrap();

    let (mut store, mut config, _) = place.open();
    assert_eq!(config.messages(beside), std::slice::from_ref(&told));
    assert!(config.messages(original).is_empty());
    // One that says something else is another one.
    config.confirm_message(
        beside,
        &message(MessageKind::SavedBeside, "/example/other.kdbx"),
    );
    config.confirm_message(original, &told);
    assert_eq!(config.messages(beside).len(), 1);
    config.confirm_message(beside, &told);
    store.save_job(&config).run().unwrap();
    assert!(place.read().messages(beside).is_empty());
}

/// Only what belongs to a database in the list is written. The user can have taken it
/// from there while it was open.
#[test]
fn a_message_brings_its_database_back_to_the_list() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    let path = Path::new("/example/one.kdbx");
    let told = message(MessageKind::Recreated, "/example/one.kdbx");
    config.note_message(path, told.clone());
    store.save_job(&config).run().unwrap();
    let config = place.read();
    assert_eq!(config.databases, [registered(path, "one")]);
    assert_eq!(config.messages(path), [told]);
}

#[test]
fn a_message_of_the_same_kind_takes_the_place_of_the_earlier_one() {
    let mut config = Config::default();
    let path = Path::new("/example/one.kdbx");
    config.note_message(path, message(MessageKind::Merged, "/example/one.kdbx"));
    config.note_message(path, message(MessageKind::Recreated, "/example/one.kdbx"));
    config.note_message(path, message(MessageKind::Merged, "/example/one.kdbx"));
    let kinds: Vec<_> = config
        .messages(path)
        .iter()
        .map(|noted| noted.kind)
        .collect();
    assert_eq!(kinds, [MessageKind::Recreated, MessageKind::Merged]);
}

/// The file beside it starts without the messages of the first one, and a database that
/// moves keeps its own.
#[test]
fn messages_belong_to_one_database() {
    let mut config = Config::default();
    let (one, two) = (
        Path::new("/example/one.kdbx"),
        Path::new("/example/two.kdbx"),
    );
    config.note_message(one, message(MessageKind::Merged, "/example/one.kdbx"));
    config.register_beside(one, two);
    assert!(config.messages(two).is_empty());
    config.remove(two);
    config.relocate(one, two);
    assert_eq!(config.messages(two).len(), 1);
    assert!(config.messages(one).is_empty());
}

/// A program that does not know a kind of message keeps it, like everything else that
/// it does not know.
#[test]
fn a_message_of_another_version_stays() {
    let place = Place::with(
        &json!({ "schema": 1, "databases": [ {
            "working_copy": "/example/one.kdbx", "name": "One",
            "messages": [
                { "kind": "something-new", "file": "/example/one.kdbx" },
                { "kind": "recreated", "file": "/example/one.kdbx" },
                { "kind": "merged" },
                7,
            ],
        } ] })
        .to_string(),
    );
    let (mut store, mut config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Fine);
    let path = Path::new("/example/one.kdbx");
    let told = message(MessageKind::Recreated, "/example/one.kdbx");
    assert_eq!(config.messages(path), [told]);
    config.settings.tree_lines = false;
    store.save_job(&config).run().unwrap();
    let written = &place.json()["databases"][0]["messages"];
    assert_eq!(written.as_array().unwrap().len(), 4);
}
