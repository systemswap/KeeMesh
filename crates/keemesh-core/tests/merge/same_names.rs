//! Fields and attachments with the same name in one version. Programs do not write
//! that, but a file can hold it, and who saves it can leave all but one of them away
//! without another time. Whatever there is, the merge has a result (SYNC-25a).

use keemesh_core::{
    merge::{merge, repair},
    model::{AttachedFile, Database, EntryVersion, Field, Unknown, field_name},
    secret::SharedText,
};

use crate::example::{attachment, database, uuid};

/// What the members with the same name can hold.
const VALUES: [&[&str]; 11] = [
    &[],
    &[""],
    &["", ""],
    &["", "", ""],
    &["a"],
    &["b"],
    &["a", "a"],
    &["a", "b"],
    &["b", "a"],
    &["", "a"],
    &["a", ""],
];

/// Merges all of these with each other. Nothing is newer, and the same user sees the
/// last one of several.
fn all_can_be_merged(what: &str, make: impl Fn(&mut EntryVersion, &[&str])) {
    let with = |values: &[&str]| -> Database {
        let mut database = database();
        make(&mut database.entry_mut(uuid(10)).unwrap().current, values);
        assert_eq!(repair(&mut database), Ok(Vec::new()));
        database
    };
    for one in VALUES {
        for other in VALUES {
            let (local, remote) = (with(one), with(other));
            let merged = merge(&local, &remote).map(|merged| merged.database);
            let merged = merged.unwrap_or_else(|error| panic!("{what} {one:?} {other:?}: {error}"));
            for side in [&local, &remote] {
                let again = merge(&merged, side).map(|merged| merged.local.is_empty());
                assert_eq!(again, Ok(true), "{what} {one:?} {other:?}");
            }
        }
    }
}

#[test]
fn fields_with_the_same_name() {
    for name in field_name::STANDARD.into_iter().chain(["Own"]) {
        all_can_be_merged(name, |version, values| {
            version.fields.retain(|field| field.name.expose() != name);
            version.fields.extend(values.iter().map(|value| Field {
                name: SharedText::from(name),
                value: SharedText::from(*value),
                protected: false,
                unknown: Unknown::default(),
            }));
        });
    }
}

#[test]
fn attachments_with_the_same_name() {
    all_can_be_merged("attachment", |version, values| {
        version.attachments = values
            .iter()
            .map(|value| AttachedFile {
                name: SharedText::from("x"),
                content: attachment(value),
                unknown: Unknown::default(),
            })
            .collect();
    });
}
