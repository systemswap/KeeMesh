//! What the document says about a database that has moved.

use super::*;

const SUM: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

fn paths(formers: &[crate::Former]) -> Vec<&Path> {
    formers.iter().map(crate::Former::path).collect()
}

/// A program that does not know the field is one for which it is unknown, and
/// [`what_is_unknown_stays`]. The number of the document must not grow for it:
/// such a program would not write any more.
#[test]
fn former_files_are_a_new_field_of_the_same_document() {
    let place = Place::with(
        &json!({ "schema": 1, "databases": [ {
            "working_copy": "/example/new.kdbx", "name": "A",
            "former_files": [
                { "path": "/example/old.kdbx", "checksum": SUM },
                { "path": "/example/no sum.kdbx" },
                { "path": "/example/wrong sum.kdbx", "checksum": "9f86" },
                { "checksum": SUM },
                7,
            ],
        } ] })
        .to_string(),
    );
    let (mut store, mut config, notice) = place.open();
    assert_eq!(notice, ConfigNotice::Fine);
    // Without a content to compare with, a file is never one to delete.
    let formers = config.formers(Path::new("/example/new.kdbx"));
    assert_eq!(paths(&formers), [Path::new("/example/old.kdbx")]);
    store.save_job(&config).run().unwrap();
    let content = place.json();
    assert_eq!(content["schema"], 1);
    let written = &content["databases"][0]["former_files"];
    assert_eq!(written.as_array().unwrap().len(), 5);
    assert_eq!(written[0]["checksum"], SUM);

    config.forget_former(&formers[0]);
    store.save_job(&config).run().unwrap();
    assert_eq!(place.json()["databases"][0]["former_files"], json!([]));
    assert!(
        place
            .read()
            .formers(Path::new("/example/new.kdbx"))
            .is_empty()
    );
}

/// A database in the document of a newer program, and how it moves.
fn newer(name: &str) -> Value {
    json!({ "working_copy": format!("/example/{name}.kdbx"), "name": name, "counter": 42,
            "targets": [ { "kind": "webdav" } ] })
}

#[track_caller]
fn assert_kept(place: &Place, number: usize, path: &str) {
    let database = &place.json()["databases"][number];
    assert_eq!(database["working_copy"], path);
    assert_eq!(database["counter"], 42);
    assert_eq!(database["targets"], json!([{ "kind": "webdav" }]));
}

fn moved(from: &str, to: &str) -> crate::Former {
    let noted = FormerFile {
        path: from.into(),
        content: keemesh_sync::fingerprint::Checksum::of(from.as_bytes()),
    };
    crate::Former::noted(Path::new(to), &noted)
}

#[test]
fn what_is_unknown_of_a_database_moves_with_it() {
    let [old, new, newest] = ["/example/old.kdbx", "/example/new.kdbx", "/example/3.kdbx"];
    let document = json!({ "schema": 1, "databases": [ newer("old"), newer("other") ] });
    let place = Place::with(&document.to_string());
    let (mut store, mut config, _) = place.open();
    config.relocated(&moved(old, new));
    store.save_job(&config).run().unwrap();
    assert_kept(&place, 0, new);
    config.relocated(&moved(new, newest));
    store.save_job(&config).run().unwrap();
    assert_kept(&place, 0, newest);
    assert_kept(&place, 1, "/example/other.kdbx");
    assert_eq!(place.json()["databases"].as_array().unwrap().len(), 2);
    let formers = place.read().formers(Path::new(newest));
    assert_eq!(paths(&formers), [Path::new(old), Path::new(new)]);
}

#[test]
fn what_is_unknown_of_a_database_comes_back_with_it() {
    let [old, new] = ["/example/old.kdbx", "/example/new.kdbx"];
    let document = json!({ "schema": 1, "databases": [ newer("old") ] });
    let place = Place::with(&document.to_string());
    let (mut store, mut config, _) = place.open();
    let former = moved(old, new);
    config.relocated(&former);
    // This one is never written.
    drop(store.save_job(&config));
    config.back_to(&former);
    store.save_job(&config).run().unwrap();
    assert_kept(&place, 0, old);
    assert!(place.read().formers(Path::new(old)).is_empty());
}

#[test]
fn another_database_at_the_former_place_is_one_of_its_own() {
    let [old, new] = ["/example/old.kdbx", "/example/new.kdbx"];
    let document = json!({ "schema": 1, "databases": [ newer("old") ] });
    let place = Place::with(&document.to_string());
    let (mut store, mut config, _) = place.open();
    config.relocated(&moved(old, new));
    store.save_job(&config).run().unwrap();
    config.register(registered(old, "Again"));
    store.save_job(&config).run().unwrap();
    assert_kept(&place, 0, new);
    let again = &place.json()["databases"][1];
    assert_eq!(again["working_copy"], old);
    assert_eq!(again["counter"], Value::Null);
}
