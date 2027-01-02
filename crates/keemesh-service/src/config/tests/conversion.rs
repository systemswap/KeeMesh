//! The consent to another version of the format (KDBX-02).

use super::{
    two_programs::{FIRST, SECOND, Two, both},
    *,
};

/// A document from before the field existed, and one in which somebody has written
/// nonsense. Both mean that nobody has agreed.
#[test]
fn a_document_that_says_nothing_is_no_consent() {
    for (addition, expected) in [
        ("", false),
        (r#", "allow_conversion": "yes""#, false),
        (r#", "allow_conversion": null"#, false),
        (r#", "allow_conversion": true"#, true),
    ] {
        let place = Place::with(&format!(
            r#"{{"schema": 1, "databases": [{{"working_copy": "{FIRST}"{addition}}}]}}"#
        ));
        let (_, config, notice) = place.open();
        assert_eq!(notice, ConfigNotice::Fine);
        assert_eq!(config.databases.len(), 1);
        let allows = config.allows_conversion(Path::new(FIRST));
        assert_eq!(allows, expected, "{addition}");
        assert!(!config.allows_conversion(Path::new(SECOND)));
    }
}

/// An older version of the program reads the document as before.
#[test]
fn the_consent_is_a_new_field_of_the_same_document() {
    let place = Place::new();
    let (mut store, mut config, _) = place.open();
    both(&mut config);
    store.save_job(&config).run().unwrap();
    assert!(!place.read().allows_conversion(Path::new(FIRST)));
    config.allow_conversion(Path::new(FIRST));
    store.save_job(&config).run().unwrap();
    let config = place.read();
    assert!(config.allows_conversion(Path::new(FIRST)));
    assert!(!config.allows_conversion(Path::new(SECOND)));
    let document = place.json();
    assert_eq!(document["schema"], 1);
    assert_eq!(document["databases"][0]["allow_conversion"], true);
}

/// The other program has asked nobody and knows nothing of the answer.
#[test]
fn a_consent_survives_another_program() {
    let first = Path::new(FIRST);
    let (found, mut two) = Two::with(both).change(
        |config| config.allow_conversion(first),
        |config| config.set_expanded_groups(first, BTreeSet::new()),
    );
    assert!(found.allows_conversion(first));
    assert!(found.expanded_groups(first).is_some());
    two.other
        .change(|config| config.settings.theme = Theme::Dark);
    assert!(two.place.read().allows_conversion(first));
}

/// It is one about the database and not about a place.
#[test]
fn a_consent_goes_with_the_database() {
    let (first, second) = (Path::new(FIRST), Path::new(SECOND));
    let (to, beside) = (Path::new("/home/user/to"), Path::new("/home/user/beside"));
    let mut config = Config::default();
    both(&mut config);
    config.allow_conversion(first);
    config.register_beside(first, beside);
    config.register_beside(second, Path::new("/home/user/other"));
    assert!(config.allows_conversion(beside));
    assert!(!config.allows_conversion(Path::new("/home/user/other")));
    config.relocate(first, to);
    assert!(config.allows_conversion(to) && !config.allows_conversion(first));
    // The one that is there from now on has a file that nobody was asked about.
    config.relocate(second, to);
    assert!(!config.allows_conversion(to));
    config.remove(beside);
    assert!(!config.allows_conversion(beside));
}
