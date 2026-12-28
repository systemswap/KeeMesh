//! What counts as the content of an entry.

use crate::{
    model::{
        Association, AutoType, Colour, CustomData, CustomDataItem, EntryVersion, Field, Times,
        field_name,
    },
    secret::SharedText,
    xml::is_marked_in_file,
};

/// Whether two versions of an entry have the same content.
///
/// Content is everything a user or another program can enter: the fields,
/// attachments, tags, both kinds of icon, colours, the override of the
/// address, the check of the quality, the expiry, auto-type, custom data and
/// everything this program does not know.
/// Not content are the identifier, the previous group and the times and the
/// counter that a change or a move sets.
///
/// Whether a field is protected is content for the fields that a user has
/// added. A value with characters that XML cannot hold counts as protected
/// even without the mark, because a file can only hold it that way. The marks
/// of the five standard fields are no content: a save sets them where the
/// settings of the database ask for it. A version is therefore the same as
/// the one that is read from its file.
///
/// Compared is what a program makes of the values, not how they are written
/// down. An absent value is the same as its default, and an empty standard
/// field is the same as none. An editor may therefore fill in everything it
/// shows without that being a change (KDBX-10, TEST-26). The order of fields,
/// attachments, tags and custom data does not matter: the original sorts them
/// whenever it saves a file, and that is no change either.
#[must_use]
pub fn is_same_content(left: &EntryVersion, right: &EntryVersion) -> bool {
    // Names every part, so that a new one cannot be forgotten here.
    let EntryVersion {
        uuid: _,
        icon: _,
        custom_icon: _,
        foreground,
        background,
        override_url,
        quality_check: _,
        tags: _,
        previous_parent: _,
        times,
        fields,
        attachments,
        auto_type,
        custom_data,
        unknown,
    } = left;
    left.icon() == right.icon()
        && left.custom_icon() == right.custom_icon()
        && left.is_quality_checked() == right.is_quality_checked()
        && is_same_colour(foreground.as_ref(), right.foreground.as_ref())
        && is_same_colour(background.as_ref(), right.background.as_ref())
        && is_same_text(override_url.as_ref(), right.override_url.as_ref())
        && are_same_tags(left.tags(), right.tags())
        && is_same_expiry(times.as_ref(), right.times.as_ref())
        && are_same_fields(fields, &right.fields)
        && is_same_set(
            attachments,
            &right.attachments,
            |file| file.name.expose(),
            PartialEq::eq,
        )
        && is_same_auto_type(auto_type.as_ref(), right.auto_type.as_ref())
        && is_same_data(custom_data.as_ref(), right.custom_data.as_ref())
        && *unknown == right.unknown
}

/// An absent text is an empty one.
pub(super) fn is_same_text(left: Option<&SharedText>, right: Option<&SharedText>) -> bool {
    let is_empty = |text: Option<&SharedText>| text.is_none_or(SharedText::is_empty);
    left == right || (is_empty(left) && is_empty(right))
}

/// The original sorts the tags, so their order says nothing.
pub(super) fn are_same_tags(mut left: Vec<&str>, mut right: Vec<&str>) -> bool {
    left.sort_unstable();
    right.sort_unstable();
    left == right
}

fn is_same_colour(left: Option<&Colour>, right: Option<&Colour>) -> bool {
    let rgb = |colour: Option<&Colour>| colour.and_then(Colour::rgb);
    let is_same_rgb = rgb(left).is_some() && rgb(left) == rgb(right);
    is_same_rgb || is_same_text(left.map(Colour::text), right.map(Colour::text))
}

fn is_same_expiry(left: Option<&Times>, right: Option<&Times>) -> bool {
    let default = Times::default();
    let (left, right) = (left.unwrap_or(&default), right.unwrap_or(&default));
    left.expiry.get() == right.expiry.get()
        && left.expires() == right.expires()
        && left.unknown == right.unknown
}

/// Whether two lists have the same members, in any order. Of several with the
/// same name the order counts, because a program shows only one of them.
fn is_same_set<'m, T: 'm>(
    left: impl IntoIterator<Item = &'m T>,
    right: impl IntoIterator<Item = &'m T>,
    name: impl Fn(&T) -> &str,
    is_same: impl Fn(&T, &T) -> bool,
) -> bool {
    let sorted = |all: &mut Vec<&'m T>| all.sort_by(|left, right| name(left).cmp(name(right)));
    let mut left: Vec<&T> = left.into_iter().collect();
    let mut right: Vec<&T> = right.into_iter().collect();
    sorted(&mut left);
    sorted(&mut right);
    let mut pairs = left.iter().zip(&right);
    left.len() == right.len() && pairs.all(|(left, right)| is_same(left, right))
}

/// Whether the fields are the same, apart from empty standard fields that are
/// only on one side.
fn are_same_fields(left: &[Field], right: &[Field]) -> bool {
    fn counting<'f>(own: &'f [Field], other: &[Field]) -> impl Iterator<Item = &'f Field> {
        let missing = field_name::STANDARD.map(|name| {
            let mut other = other.iter();
            (name, !other.any(|field| field.name.expose() == name))
        });
        own.iter().filter(move |field| {
            let says_nothing = field.value.is_empty() && field.unknown.is_empty();
            !says_nothing || !missing.contains(&(field.name.expose(), true))
        })
    }
    is_same_set(
        counting(left, right),
        counting(right, left),
        |field| field.name.expose(),
        is_same_field,
    )
}

fn is_same_field(left: &Field, right: &Field) -> bool {
    let Field {
        name,
        value,
        protected: _,
        unknown,
    } = left;
    let is_standard = field_name::STANDARD.contains(&name.expose());
    *name == right.name
        && *value == right.value
        && *unknown == right.unknown
        && (is_standard || is_marked_in_file(left) == is_marked_in_file(right))
}

fn is_same_auto_type(left: Option<&AutoType>, right: Option<&AutoType>) -> bool {
    let default = AutoType::default();
    let (left, right) = (left.unwrap_or(&default), right.unwrap_or(&default));
    left.is_enabled() == right.is_enabled()
        && left.obfuscation() == right.obfuscation()
        && is_same_text(
            left.default_sequence.as_ref(),
            right.default_sequence.as_ref(),
        )
        && left.associations.len() == right.associations.len()
        && left
            .associations
            .iter()
            .zip(&right.associations)
            .all(|(left, right)| is_same_association(left, right))
        && left.unknown == right.unknown
}

fn is_same_association(left: &Association, right: &Association) -> bool {
    is_same_text(left.window.as_ref(), right.window.as_ref())
        && is_same_text(left.sequence.as_ref(), right.sequence.as_ref())
        && left.unknown == right.unknown
}

fn name_of_item(item: &CustomDataItem) -> &str {
    item.key.as_ref().map_or("", SharedText::expose)
}

fn is_same_data(left: Option<&CustomData>, right: Option<&CustomData>) -> bool {
    let default = CustomData::default();
    let (left, right) = (left.unwrap_or(&default), right.unwrap_or(&default));
    is_same_set(&left.items, &right.items, name_of_item, PartialEq::eq)
        && left.unknown == right.unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        kdbx::Attachment,
        model::{AttachedFile, Time, Uuid, Value},
        secret::SecretBytes,
    };

    fn version() -> EntryVersion {
        EntryVersion::with_uuid(Uuid::from_bytes([1; 16]))
    }

    fn with(change: impl Fn(&mut EntryVersion)) -> EntryVersion {
        let mut version = version();
        change(&mut version);
        version
    }

    fn times(change: impl Fn(&mut Times)) -> Option<Times> {
        let mut times = Times::default();
        change(&mut times);
        Some(times)
    }

    fn unknown() -> crate::model::Unknown {
        let mut unknown = crate::model::Unknown::default();
        unknown
            .add_attribute(crate::model::Attribute {
                name: "a".into(),
                value: "b".into(),
            })
            .unwrap();
        unknown
    }

    /// Every part that a user can change makes a difference, and every pair
    /// of them as well.
    #[test]
    fn everything_that_can_be_entered_is_content() {
        let time = || Value::from(Time::from_seconds(5));
        let file = |name: &str, data: &[u8], protected| AttachedFile {
            name: name.into(),
            content: Attachment::new(SecretBytes::from(data.to_vec()), protected),
            unknown: Default::default(),
        };
        let field = |(name, value): (&str, &str)| Field {
            name: name.into(),
            value: value.into(),
            protected: false,
            unknown: Default::default(),
        };
        let association = |window: &str, sequence: &str| Association {
            window: Some(window.into()),
            sequence: Some(sequence.into()),
            unknown: Default::default(),
        };
        let auto_type = |change: &dyn Fn(&mut AutoType)| {
            let mut auto_type = AutoType::default();
            change(&mut auto_type);
            Some(auto_type)
        };
        let different = [
            version(),
            with(|v| v.icon = 1.into()),
            with(|v| v.icon = 2.into()),
            with(|v| v.custom_icon = Uuid::from_bytes([2; 16]).into()),
            with(|v| v.foreground = Some(Colour::from_rgb([1, 2, 3]))),
            with(|v| v.foreground = Some(SharedText::from("no colour").into())),
            with(|v| v.background = Some(Colour::from_rgb([1, 2, 3]))),
            with(|v| v.override_url = Some("a".into())),
            with(|v| v.quality_check = false.into()),
            with(|v| v.tags = Some("a".into())),
            with(|v| v.tags = Some("a;b".into())),
            with(|v| v.times = times(|t| t.expires = true.into())),
            with(|v| v.times = times(|t| t.expiry = time())),
            with(|v| v.times = times(|t| t.unknown = unknown())),
            with(|v| v.set_field("Title", "a".into(), false)),
            with(|v| v.set_field("Title", "b".into(), false)),
            with(|v| v.set_field("Other", "".into(), false)),
            with(|v| v.set_field("Other", "".into(), true)),
            with(|v| {
                v.set_field("Title", "a".into(), false);
                v.set_field("Other", "".into(), false);
            }),
            with(|v| {
                v.set_field("Other", "a".into(), false);
                v.set_field("Title", "".into(), false);
            }),
            with(|v| v.fields = [("Other", "a"), ("Other", "b")].map(field).into()),
            with(|v| v.fields = [("Other", "b"), ("Other", "a")].map(field).into()),
            with(|v| {
                v.set_field("Notes", "".into(), false);
                v.fields[0].unknown = unknown();
            }),
            with(|v| v.attachments = vec![file("a", b"1", false)]),
            with(|v| v.attachments = vec![file("a", b"2", false)]),
            with(|v| v.attachments = vec![file("b", b"1", false)]),
            with(|v| v.attachments = vec![file("a", b"1", true)]),
            with(|v| v.auto_type = auto_type(&|a| a.enabled = false.into())),
            with(|v| v.auto_type = auto_type(&|a| a.obfuscation = 1.into())),
            with(|v| v.auto_type = auto_type(&|a| a.default_sequence = Some("a".into()))),
            with(|v| v.auto_type = auto_type(&|a| a.associations = vec![association("a", "")])),
            with(|v| v.auto_type = auto_type(&|a| a.associations = vec![association("", "a")])),
            with(|v| v.auto_type = auto_type(&|a| a.unknown = unknown())),
            with(|v| {
                v.auto_type = auto_type(&|a| {
                    a.associations = vec![Association {
                        unknown: unknown(),
                        ..Association::default()
                    }];
                });
            }),
            with(|v| {
                let mut data = CustomData::default();
                data.set(&"a".into(), "b".into(), Value::Absent);
                v.custom_data = Some(data);
            }),
            with(|v| {
                let items = vec![CustomDataItem::default()];
                let unknown = Default::default();
                v.custom_data = Some(CustomData { items, unknown });
            }),
            with(|v| v.unknown = unknown()),
        ];
        for (index, left) in different.iter().enumerate() {
            for (other, right) in different.iter().enumerate() {
                assert_eq!(
                    is_same_content(left, right),
                    index == other,
                    "{index} and {other}"
                );
            }
        }
    }

    /// The same content in another form, and what only a change or a move
    /// sets.
    #[test]
    fn a_value_that_says_the_same_makes_no_difference() {
        let plain = version();
        let time = || Value::from(Time::from_seconds(5));
        let empty = || Some(SharedText::new());
        let filled_in = with(|v| {
            v.uuid = Uuid::from_bytes([9; 16]);
            v.icon = 0.into();
            v.custom_icon = Uuid::ZERO.into();
            v.foreground = Some(Colour::default());
            v.background = Some(SharedText::new().into());
            v.override_url = empty();
            v.quality_check = true.into();
            v.tags = Some(" ; ,".into());
            v.previous_parent = Uuid::from_bytes([8; 16]).into();
            v.times = Some(Times {
                created: time(),
                last_modified: time(),
                last_accessed: time(),
                usage_count: 7.into(),
                location_changed: time(),
                expires: false.into(),
                ..Times::default()
            });
            for name in field_name::STANDARD {
                v.set_field(name, SharedText::new(), name == "Password");
            }
            v.auto_type = Some(AutoType {
                enabled: true.into(),
                obfuscation: 0.into(),
                default_sequence: empty(),
                ..AutoType::default()
            });
            v.custom_data = Some(CustomData::default());
        });
        assert!(is_same_content(&plain, &filled_in));
        assert!(is_same_content(&filled_in, &plain));

        let unreadable = with(|v| {
            v.icon = Value::Unreadable("x".into());
            v.custom_icon = Value::Unreadable("x".into());
            v.quality_check = Value::Unreadable("x".into());
            v.times = times(|t| t.expires = Value::Unreadable("x".into()));
        });
        assert!(is_same_content(&unreadable, &filled_in));

        let red = |text: &str| with(|v| v.foreground = Some(SharedText::from(text).into()));
        assert!(is_same_content(&red("Red"), &red("#ff0000")));
        assert!(!is_same_content(&red("Red"), &red("#ff0001")));
        assert!(!is_same_content(&red("rot"), &red("no")));
        let tags = |text: &str| with(|v| v.tags = Some(text.into()));
        assert!(is_same_content(&tags("b, a;b"), &tags("a;b")));
        let window = |window: Option<&str>| {
            with(|v| {
                let window = window.map(Into::into);
                let sequence = Some("s".into());
                let unknown = Default::default();
                v.auto_type = Some(AutoType {
                    associations: vec![Association {
                        window,
                        sequence,
                        unknown,
                    }],
                    ..AutoType::default()
                });
            })
        };
        assert!(is_same_content(&window(None), &window(Some(""))));
    }

    /// What the writer makes of the marks is not a change.
    #[test]
    fn only_marks_of_own_fields_that_a_file_can_leave_out_are_content() {
        let is_same = |name: &str, value: &str| {
            let marked = |mark| with(|v| v.set_field(name, value.into(), mark));
            is_same_content(&marked(true), &marked(false))
        };
        for name in field_name::STANDARD {
            assert!(is_same(name, "a"), "{name}");
        }
        assert!(!is_same("Other", "a"));
        assert!(!is_same("Other", ""));
        assert!(!is_same("title", "a"));
        assert!(is_same("Other", "a\u{B}"));
    }

    /// The original sorts these lists when it saves a file.
    #[test]
    fn the_order_of_the_lists_makes_no_difference() {
        let mut version = version();
        for name in ["Title", "Other", "Another"] {
            version.set_field(name, name.into(), false);
            version.attachments.push(AttachedFile {
                name: name.into(),
                content: Attachment::new(SecretBytes::from(name.as_bytes().to_vec()), false),
                unknown: Default::default(),
            });
            let data = version.custom_data.get_or_insert_default();
            data.set(&name.into(), name.into(), Value::Absent);
        }
        let mut sorted = version.clone();
        sorted.fields.reverse();
        assert!(is_same_content(&version, &sorted));
        sorted.attachments.reverse();
        assert!(is_same_content(&version, &sorted));
        sorted.custom_data.as_mut().unwrap().items.reverse();
        assert!(is_same_content(&version, &sorted));
        // Sequences are tried one after the other.
        let associations = ["a", "b"].map(|window| Association {
            window: Some(window.into()),
            ..Association::default()
        });
        version.auto_type.get_or_insert_default().associations = associations.to_vec();
        let mut other = version.clone();
        assert!(is_same_content(&version, &other));
        other.auto_type.as_mut().unwrap().associations.reverse();
        assert!(!is_same_content(&version, &other));
    }
}
