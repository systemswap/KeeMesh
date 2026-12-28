//! Checksums must never change: devices with different versions of the program
//! compare them.

use std::sync::Arc;

use super::*;
use crate::{
    edit::is_same_content,
    kdbx::Attachment,
    model::{Association, AttachedFile, Attribute, Attributes, Part, Time, Unknown, Uuid, Value},
    secret::SecretBytes,
};

fn uuid(number: u8) -> Uuid {
    Uuid::from_bytes([number; 16])
}

fn bytes(text: &str) -> SecretBytes {
    SecretBytes::from(text.as_bytes().to_vec())
}

fn attributes(all: &[(&str, &str)]) -> Attributes {
    let all = all.iter().map(|(name, value)| Attribute {
        name: (*name).into(),
        value: (*value).into(),
    });
    Attributes::new(all.collect()).unwrap()
}

/// `<New b="2">text<Deep Protected="True">secret</Deep><Value Ref="…"/></New>`
/// and some attributes.
fn unknown() -> Unknown {
    let mut unknown = Unknown::default();
    for own in attributes(&[("a", "1")]).as_slice() {
        unknown.add_attribute(own.clone()).unwrap();
    }
    // The mark says how the file holds the value, and that is no content.
    let marked = attributes(&[("Protected", "True"), ("note", "x")]);
    unknown.set_value_attributes("Tags".into(), marked).unwrap();
    let marked = attributes(&[("Protected", "True")]);
    unknown.set_value_attributes("URL".into(), marked).unwrap();
    for part in [
        Part::Open {
            name: "New".into(),
            attributes: attributes(&[("b", "2")]),
        },
        Part::Text("text".into()),
        Part::Protected {
            name: "Deep".into(),
            attributes: attributes(&[("Protected", "True")]),
            value: Arc::new(bytes("secret")),
            content: None,
        },
        Part::Reference {
            attributes: Attributes::default(),
            content: Attachment::new(bytes("content"), true),
        },
        Part::Close,
        Part::Close,
    ] {
        unknown.add_content(part).unwrap();
    }
    unknown.settle().unwrap();
    unknown
}

/// A version with a value in every part.
fn version() -> EntryVersion {
    let mut version = EntryVersion::with_uuid(uuid(1));
    version.icon = 5.into();
    version.custom_icon = uuid(7).into();
    version.foreground = Some(Colour::from(SharedText::from("#FF0010")));
    version.background = Some(Colour::from(SharedText::from("sky")));
    version.override_url = Some("cmd://open".into());
    version.quality_check = false.into();
    version.tags = Some("b;a".into());
    version.times = Some(Times {
        last_modified: Time::from_seconds(77).into(),
        expiry: Time::from_seconds(1000).into(),
        expires: true.into(),
        ..Times::default()
    });
    version.set_field("Title", "Example ä".into(), false);
    version.set_field("Password", "invented".into(), true);
    version.set_field("Notes", "".into(), false);
    version.set_field("Own", "value".into(), false);
    version.attachments = vec![AttachedFile {
        name: "note.txt".into(),
        content: Attachment::new(bytes("content"), false),
        unknown: Unknown::default(),
    }];
    version.auto_type = Some(AutoType {
        enabled: false.into(),
        obfuscation: 1.into(),
        default_sequence: Some("{ENTER}".into()),
        associations: vec![Association {
            window: Some("Window".into()),
            ..Association::default()
        }],
        unknown: Unknown::default(),
    });
    version.custom_data = Some(CustomData {
        items: vec![
            CustomDataItem {
                key: Some("l".into()),
                last_modified: Value::Unreadable("then".into()),
                ..CustomDataItem::default()
            },
            CustomDataItem {
                key: Some("k".into()),
                value: Some("v".into()),
                last_modified: Time::from_seconds(5).into(),
                ..CustomDataItem::default()
            },
        ],
        unknown: Unknown::default(),
    });
    version.unknown = unknown();
    version
}

fn hex(checksum: Checksum) -> String {
    let bytes = checksum.as_bytes().iter();
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

/// The expected values come from another program that knows nothing but the
/// description of the encoding. If this test fails, the checksums are not the
/// ones of the devices out there any more.
#[test]
fn checksums_stay_the_same_for_ever() {
    assert_eq!(
        hex(checksum(&version()).unwrap()),
        "575d7bc33c106d9833bc30e73bf74b4b054d025e825147679a7049a6b0297502"
    );
    assert_eq!(
        hex(checksum(&EntryVersion::with_uuid(uuid(1))).unwrap()),
        "e33b5934e01f454d0f646d1e6662d97c4f3b875175d0f20eed127257dbf406ad"
    );
    let group = Group {
        name: Some("Name".into()),
        notes: Some("Notes".into()),
        default_auto_type_sequence: Some("{TAB}".into()),
        auto_type_enabled: Inheritable::No.into(),
        tags: Some("a".into()),
        ..Group::with_uuid(uuid(1))
    };
    assert_eq!(
        hex(Digester::default().group(&group).unwrap()),
        "ce24a3300767d93bbb02e2c56dfc1c5cff53e09b3da5eb2cf6b33d994247e53c"
    );
    let icon = CustomIcon {
        uuid: Some(uuid(1)),
        data: Arc::new(bytes("image")).into(),
        name: Some("Name".into()),
        last_modified: Time::from_seconds(5).into(),
        unknown: Unknown::default(),
    };
    assert_eq!(
        hex(Digester::default().icon(&icon).unwrap()),
        "86b938c0e3923d9bc2ef40804b85ca655336660237133defbe38736430cd03b1"
    );
}

/// An element can have a secret and refer to the content of an attachment.
/// Both of them count.
#[test]
fn a_secret_with_an_attachment_has_a_checksum_of_its_own() {
    let of = |content: Option<&str>| {
        let mut version = EntryVersion::with_uuid(uuid(1));
        let part = Part::Protected {
            name: "Value".into(),
            attributes: Attributes::default(),
            value: Arc::new(bytes("secret")),
            content: content.map(|content| Attachment::new(bytes(content), true)),
        };
        version.unknown.add_content(part).unwrap();
        checksum(&version).unwrap()
    };
    assert_eq!(
        hex(of(Some("content"))),
        "643d94be33f4d85f1511c74e6989daecac60e01e9bcc158a531e89fe0e7ab98c"
    );
    assert_ne!(of(Some("content")), of(Some("other")));
    assert_ne!(of(Some("content")), of(None));
}

/// Every part of the content changes the checksum, and what is no content does
/// not. The comparison of the editor says the same, apart from the marks for
/// protection.
#[test]
fn a_checksum_is_the_same_exactly_if_the_content_is() {
    type Change = fn(&mut EntryVersion);
    let of = |version: &EntryVersion| checksum(version).unwrap();
    let content: [Change; 19] = [
        |own| own.icon = 6.into(),
        |own| own.custom_icon = Value::Absent,
        |own| own.foreground = Some(Colour::from(SharedText::from("#FF0011"))),
        |own| own.background = None,
        |own| own.override_url = None,
        |own| own.quality_check = true.into(),
        |own| own.tags = Some("a".into()),
        |own| own.times.as_mut().unwrap().expiry = Time::from_seconds(1001).into(),
        |own| own.times.as_mut().unwrap().expires = false.into(),
        |own| own.times.as_mut().unwrap().unknown = unknown(),
        |own| own.set_field("Password", "other".into(), true),
        |own| own.set_field("New", "".into(), true),
        |own| own.fields[1].unknown = unknown(),
        |own| own.attachments[0].name = "other.txt".into(),
        |own| own.attachments[0].content = Attachment::new(bytes("contents"), false),
        |own| own.auto_type.as_mut().unwrap().enabled = true.into(),
        |own| own.auto_type.as_mut().unwrap().associations.clear(),
        |own| own.custom_data.as_mut().unwrap().items[0].value = Some("".into()),
        |own| own.unknown = Unknown::default(),
    ];
    let same: [Change; 10] = [
        |own| own.uuid = uuid(2),
        |own| own.previous_parent = uuid(2).into(),
        |own| own.times.as_mut().unwrap().last_modified = Value::Absent,
        |own| own.times.as_mut().unwrap().last_accessed = Time::from_seconds(9).into(),
        |own| own.times.as_mut().unwrap().location_changed = Time::from_seconds(9).into(),
        |own| own.times.as_mut().unwrap().usage_count = 9.into(),
        |own| own.fields.reverse(),
        |own| own.fields.retain(|field| field.name.expose() != "Notes"),
        |own| own.tags = Some("a;b".into()),
        |own| own.custom_data.as_mut().unwrap().items.reverse(),
    ];
    let mut checksums = vec![of(&version())];
    for (number, change) in content.iter().enumerate() {
        let mut changed = version();
        change(&mut changed);
        assert!(!is_same_content(&version(), &changed).unwrap(), "{number}");
        checksums.push(of(&changed));
    }
    for (number, change) in same.iter().enumerate() {
        let mut changed = version();
        change(&mut changed);
        assert!(is_same_content(&version(), &changed).unwrap(), "{number}");
        assert!(of(&version()) == of(&changed), "{number}");
    }
    let count = checksums.len();
    checksums.sort_unstable();
    checksums.dedup();
    assert_eq!(checksums.len(), count);

    // The attributes of values that are no content are none either.
    let attribute = || {
        let (name, value) = ("note".into(), "x".into());
        Attributes::new(vec![Attribute { name, value }]).unwrap()
    };
    let mut noted = version();
    let set = |unknown: &mut Unknown, name: &str| {
        let set = unknown.set_value_attributes(name.into(), attribute());
        set.unwrap();
    };
    set(&mut noted.unknown, PREVIOUS_PARENT);
    for name in [LOCATION_CHANGED, LAST_ACCESSED, USAGE_COUNT] {
        set(&mut noted.times.as_mut().unwrap().unknown, name);
    }
    assert!(of(&version()) == of(&noted));
    set(&mut noted.unknown, "QualityCheck");
    assert!(of(&version()) != of(&noted));

    let mut marked = version();
    marked.fields[3].protected = true;
    assert!(!is_same_content(&version(), &marked).unwrap());
    assert!(of(&version()) == of(&marked));
}

/// A text cannot be moved from one value to the next without another
/// checksum.
#[test]
fn neighbouring_values_do_not_run_into_each_other() {
    let of = |fields: &[(&str, &str)]| {
        let mut version = EntryVersion::with_uuid(uuid(1));
        for (name, value) in fields {
            version.set_field(name, (*value).into(), false);
        }
        checksum(&version).unwrap()
    };
    let all = [
        of(&[("ab", "c")]),
        of(&[("a", "bc")]),
        of(&[("a", "b"), ("c", "")]),
        of(&[("a", ""), ("b", "c")]),
    ];
    for (number, one) in all.iter().enumerate() {
        assert!(!all[number + 1..].contains(one), "{number}");
    }
}
