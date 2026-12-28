use keemesh_core::{edit, model::Time, secret::SecretBytes};

use super::*;

const NOW: Time = Time::from_seconds(100_000);

struct Utc;

impl LocalTime for Utc {
    fn offset_at(&self, _: i64) -> i32 {
        0
    }
}

fn text(text: &str) -> SharedText {
    SharedText::copy_of(text).unwrap()
}

/// A database with one entry that has a bit of everything.
fn database() -> (Database, Uuid) {
    let now = Time::from_seconds(1_000);
    let mut database = edit::new_database("Example", "Example", now).unwrap();
    let mut version = edit::new_entry(&database).unwrap();
    version.set_field("Before", text("1"), false);
    version.set_field(field_name::TITLE, text("Example"), false);
    version.set_field("Hidden", text("2"), true);
    version.set_tags(&["one", "two"]).unwrap();
    version.set_attachment(
        "note.txt",
        Attachment::new(SecretBytes::copy_of(b"x").unwrap(), false),
    );
    let times = version.times.get_or_insert_default();
    times.expiry = Value::Known(Time::from_seconds(12_345));
    times.expires = Value::Known(true);
    let root = database.root.uuid;
    let entry = edit::add_entry(&mut database, root, version, now).unwrap();
    (database, entry)
}

fn draft(database: &Database, entry: Uuid) -> Draft {
    let version = &database.entry(entry).unwrap().current;
    Draft::of_existing(database, version, DateForm::International, &Utc, NOW).unwrap()
}

#[test]
fn an_untouched_draft_is_the_version_it_came_from() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    let version = &database.entry(entry).unwrap().current;
    assert!(!draft.is_changed());
    assert_eq!(draft.obstacles(&Utc), []);
    assert_eq!(&draft.finish(&Utc).unwrap(), version);
    assert_eq!(&draft.finish_without_asking(&Utc).unwrap(), version);
}

#[test]
fn an_input_that_was_taken_back_is_no_change() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    draft.set_text(field_name::NOTES, "a").unwrap();
    assert!(draft.is_changed());
    draft.set_text(field_name::NOTES, "").unwrap();
    assert!(!draft.is_changed());
    draft.set_tags("one ; two,").unwrap();
    assert!(!draft.is_changed());
    draft.add_own_field();
    assert!(!draft.is_changed(), "an empty row holds nothing");
}

#[test]
fn own_fields_keep_their_place_and_their_protection() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    let names: Vec<_> = draft
        .own_fields()
        .iter()
        .map(|own| own.field.name.expose())
        .collect();
    assert_eq!(names, ["Before", "Hidden"]);
    draft.own_field_mut(0).unwrap().field.value = text("changed");
    draft.add_own_field();
    let new = draft.own_field_mut(2).unwrap();
    new.field.name = text("New");
    new.field.value = text("3");
    let version = draft.finish(&Utc).unwrap();
    let base = &database.entry(entry).unwrap().current;
    let order = |version: &EntryVersion| {
        version
            .fields
            .iter()
            .map(|field| field.name.expose().to_owned())
            .collect::<Vec<_>>()
    };
    let mut expected = order(base);
    expected.push("New".to_owned());
    assert_eq!(order(&version), expected);
    assert_eq!(version.text("Before"), "changed");
    assert!(version.field("Hidden").unwrap().protected);
}

#[test]
fn a_name_that_cannot_be_used_is_an_obstacle() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    for (name, code) in [
        ("Before", Some(problem::NAME_REPEATED)),
        ("Password", Some(problem::NAME_REPEATED)),
        ("", Some(problem::NAME_MISSING)),
        ("Other", None),
        ("a\u{1}b", None),
    ] {
        draft.own_field_mut(1).unwrap().field.name = text(name);
        assert_eq!(draft.name_problem(1), code, "{name}");
    }
    let found = draft.obstacles(&Utc);
    assert_eq!(
        found,
        [Obstacle {
            place: Place::Own(1),
            code: problem::CHARACTERS
        }]
    );
}

#[test]
fn the_exact_time_of_the_expiry_stays_until_the_date_is_changed() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    let expiry = |version: &EntryVersion| version.times.as_ref().unwrap().expiry.get();
    draft.set_text(field_name::NOTES, "a").unwrap();
    let exact = Some(Time::from_seconds(12_345));
    assert_eq!(expiry(&draft.finish(&Utc).unwrap()), exact);
    draft.set_expiry_text("2030-02-01");
    assert_eq!(
        expiry(&draft.finish(&Utc).unwrap()),
        date::parse("2030-02-01", &Utc)
    );
    draft.set_expiry_text("tomorrow");
    let expected = Obstacle {
        place: Place::Expiry,
        code: problem::DATE,
    };
    assert_eq!(draft.obstacles(&Utc), [expected]);
    // Back to what the field showed at first.
    draft.set_expiry_text("0001-01-01 03:25");
    assert_eq!(expiry(&draft.finish(&Utc).unwrap()), exact);
    draft.set_expiry_text("tomorrow");
    // Without expiry the date does not matter.
    draft.set_expires(false);
    assert_eq!(draft.obstacles(&Utc), []);
    let version = draft.finish(&Utc).unwrap();
    assert_eq!(version.times.as_ref().unwrap().expires.get(), Some(false));
    assert_eq!(expiry(&version), exact);
}

#[test]
fn a_date_that_is_over_is_not_offered_to_an_entry_without_expiry() {
    let (mut database, entry) = database();
    let version = &mut database.entry_mut(entry).unwrap().current;
    version.times.as_mut().unwrap().expires = Value::Known(false);
    let before = version.clone();
    let mut draft = draft(&database, entry);
    assert_eq!((draft.expires(), draft.expiry_text()), (false, ""));
    // The file keeps it.
    assert!(!draft.is_changed());
    assert_eq!(draft.finish(&Utc).unwrap(), before);
    // It does not come back behind an empty field either.
    draft.set_expires(true);
    let expected = Obstacle {
        place: Place::Expiry,
        code: problem::DATE,
    };
    assert_eq!(draft.obstacles(&Utc), [expected]);
    draft.set_expiry_text("2030-02-01");
    let times = draft.finish(&Utc).unwrap().times.unwrap();
    assert_eq!(times.expiry.get(), date::parse("2030-02-01", &Utc));
    // One that is still to come is offered again.
    let version = &mut database.entry_mut(entry).unwrap().current;
    let times = version.times.as_mut().unwrap();
    times.expiry = Value::Known(date::parse("2030-02-01", &Utc).unwrap());
    let draft = self::draft(&database, entry);
    assert_eq!(
        (draft.expires(), draft.expiry_text()),
        (false, "2030-02-01")
    );
}

#[test]
fn an_expiry_that_nobody_could_enter_stays_as_it_is() {
    // Other programs write the ends of what a file can hold for "never".
    for seconds in [None, Some(0), Some(1), Some(315_537_897_599)] {
        let (mut database, entry) = database();
        let version = &mut database.entry_mut(entry).unwrap().current;
        let times = version.times.as_mut().unwrap();
        times.expiry = seconds.map_or(Value::Absent, |seconds| {
            Value::Known(Time::from_seconds(seconds))
        });
        let before = times.expiry.clone();
        let mut draft = draft(&database, entry);
        assert!(!draft.is_changed());
        draft.set_text(field_name::TITLE, "Other").unwrap();
        assert_eq!(draft.obstacles(&Utc), []);
        for version in [
            draft.finish(&Utc).unwrap(),
            draft.finish_without_asking(&Utc).unwrap(),
        ] {
            let times = version.times.as_ref().unwrap();
            assert_eq!((&times.expiry, times.expires()), (&before, true));
        }
    }
}

#[test]
fn locking_takes_over_what_can_be_stored() {
    let (mut database, entry) = database();
    let mut draft = draft(&database, entry);
    draft.set_text(field_name::TITLE, "New\u{1} title").unwrap();
    draft.set_expiry_text("tomorrow");
    draft.code.set_text("not a key!");
    draft.own_field_mut(1).unwrap().field.name = text("Before");
    draft.add_own_field();
    draft.own_field_mut(2).unwrap().field.value = text("a value without a name");
    let version = draft.finish_without_asking(&Utc).unwrap();
    assert_eq!(version.title(), "New title");
    assert_eq!(
        version.times.as_ref().unwrap().expiry.get(),
        Some(Time::from_seconds(12_345))
    );
    assert_eq!(version.text("Before (2)"), "2");
    let mut values = version.fields.iter().map(|field| field.value.expose());
    assert!(values.any(|value| value == "a value without a name"));
    // The core accepts it.
    assert!(edit::change_entry(&mut database, entry, version, Time::now()).unwrap());
}

/// The names of the fields that a user has added.
fn own_names(draft: &Draft) -> Vec<&str> {
    let own = draft.own_fields().iter();
    own.map(|own| own.field.name.expose()).collect()
}

fn rename(draft: &mut Draft, index: usize, name: &str) {
    draft.own_field_mut(index).unwrap().field.name = text(name);
}

#[test]
fn a_name_that_other_programs_take_for_another_one_is_an_obstacle() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    rename(&mut draft, 0, "Straße");
    rename(&mut draft, 1, "Strasse");
    // Both are new, so the second one has to give way.
    assert_eq!(draft.name_problem(0), None);
    assert_eq!(draft.name_problem(1), Some(problem::NAME_SIMILAR));
    // A name from the file stays, whichever comes first.
    let name = own_names(&self::draft(&database, entry))[1].to_owned();
    rename(&mut draft, 0, &name);
    rename(&mut draft, 1, &name);
    assert_eq!(draft.name_problem(0), Some(problem::NAME_REPEATED));
    assert_eq!(draft.name_problem(1), None);
}

#[test]
fn similar_names_that_a_file_has_already_are_no_obstacle() {
    let (mut database, entry) = database();
    // Only another program can write this.
    let version = &mut database.entry_mut(entry).unwrap().current;
    for name in ["Straße", "Strasse", "Twice", "Twice"] {
        version.fields.push(Field {
            name: text(name),
            value: text("1"),
            protected: false,
            unknown: Unknown::default(),
        });
    }
    let mut draft = draft(&database, entry);
    draft.set_text(field_name::TITLE, "Other").unwrap();
    assert_eq!(draft.obstacles(&Utc), []);
    let version = draft.finish(&Utc).unwrap();
    assert_eq!(
        version
            .fields
            .iter()
            .filter(|field| field.name.expose() == "Twice")
            .count(),
        2
    );
    assert!(edit::change_entry(&mut database, entry, version, Time::now()).unwrap());
}

#[test]
fn locking_gives_a_number_to_a_similar_name() {
    let (mut database, entry) = database();
    for (names, expected) in [
        (["Straße", "Strasse"], ["Straße", "Strasse (2)"]),
        // Whatever follows, the original takes it for the beginning.
        (["Fuss", "Fußball"], ["Fuss", "(2) Fußball"]),
        (["Fußball", "Fuss"], ["Fußball", "Fuss (2)"]),
    ] {
        let mut draft = draft(&database, entry);
        rename(&mut draft, 0, names[0]);
        rename(&mut draft, 1, names[1]);
        let version = draft.finish_without_asking(&Utc).unwrap();
        assert_eq!(own_names(&draft), expected);
        // The core accepts it.
        edit::change_entry(&mut database, entry, version, Time::now()).unwrap();
        edit::restore_version(&mut database, entry, 0, Time::now()).unwrap();
    }
}

fn add_file(draft: &mut Draft, name: &str) {
    let content = SecretBytes::copy_of(b"new").unwrap();
    draft.add_attachment(name, content).unwrap();
}

#[test]
fn an_attachment_with_a_similar_name_gets_a_number() {
    let (mut database, entry) = database();
    let mut draft = draft(&database, entry);
    for name in [
        "Straße.pdf",
        "Strasse.pdf",
        "Fuss",
        "Fußball.pdf",
        "a\u{1}b",
        "\u{1}",
        "\u{1}.txt",
    ] {
        add_file(&mut draft, name);
    }
    let names: Vec<_> = draft.attachments().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        [
            "note.txt",
            "Straße.pdf",
            "Strasse (2).pdf",
            "Fuss",
            "(2) Fußball.pdf",
            "ab",
            "2",
            ".txt",
        ]
    );
    let version = draft.finish(&Utc).unwrap();
    assert!(edit::change_entry(&mut database, entry, version, Time::now()).unwrap());
}

#[test]
fn an_attachment_with_the_same_name_replaces_nothing() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    for name in ["note.txt", "note.txt", ".hidden"] {
        add_file(&mut draft, name);
    }
    let names: Vec<_> = draft.attachments().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        ["note.txt", "note (2).txt", "note (3).txt", ".hidden"]
    );
    draft.remove_attachment(0);
    assert_eq!(draft.attachments().count(), 3);
    draft.remove_attachment(9);
}

#[test]
fn a_one_time_code_is_added_changed_and_removed() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    draft.code.set_text("not a key!");
    assert!(draft.code.problem().is_some());
    draft.code.set_text("JBSW Y3DP EHPK 3PXP");
    assert_eq!(draft.obstacles(&Utc), []);
    let mut version = draft.finish(&Utc).unwrap();
    let stored = totp::stored(&version).unwrap();
    assert!(!stored.is_empty() && totp::agree(&stored));

    // Another program has more fields for it. None of them is an own field.
    let mut draft = Draft::of_existing(&database, &version, DateForm::German, &Utc, NOW).unwrap();
    assert_eq!(draft.own_fields().len(), 2);
    assert!(!draft.is_changed());
    draft
        .code
        .set_settings(totp::Algorithm::Sha256, totp::CodeForm::Digits(8), 60);
    version = draft.finish(&Utc).unwrap();
    let setup = totp::stored(&version).unwrap().remove(0).setup.unwrap();
    assert_eq!(
        (setup.period(), setup.form()),
        (60, totp::CodeForm::Digits(8))
    );

    let mut draft = Draft::of_existing(&database, &version, DateForm::German, &Utc, NOW).unwrap();
    draft.code.set_text("");
    assert!(draft.is_changed());
    let version = draft.finish(&Utc).unwrap();
    assert_eq!(totp::stored(&version).unwrap(), []);
    assert_eq!(version.text("Hidden"), "2");
}

#[test]
fn an_address_brings_its_settings_with_it() {
    let (database, entry) = database();
    let mut draft = draft(&database, entry);
    let address = "otpauth://totp/Example:user?secret=JBSWY3DPEHPK3PXP&issuer=Example&digits=8";
    draft.code.set_text(address);
    assert_eq!(draft.code.form(), totp::CodeForm::Digits(8));
    draft
        .code
        .set_settings(totp::Algorithm::Sha1, totp::CodeForm::Digits(6), 30);
    let setup = draft.code.setup().unwrap();
    assert_eq!(
        (setup.form(), setup.issuer().expose()),
        (totp::CodeForm::Digits(6), "Example")
    );
}

#[test]
fn a_new_entry_starts_unchanged() {
    let (database, _) = database();
    let draft = Draft::of_new(&database, database.root.uuid).unwrap();
    assert!(!draft.is_changed());
    assert!(!draft.expires());
}
