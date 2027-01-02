//! What counts as the content of an entry, and in which parts two versions of
//! it differ.

use std::collections::BTreeSet;

use crate::{
    error::Result,
    memory::{collect, push},
    model::{
        Association, AttachedFile, AutoType, Colour, CustomData, CustomDataItem, EntryVersion,
        Field, Times, field_name,
    },
    secret::SharedText,
    totp,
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
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn is_same_content(left: &EntryVersion, right: &EntryVersion) -> Result<bool> {
    // Names every value, so that a new one cannot be forgotten here: it belongs
    // to one of the parts, or it is no content.
    let EntryVersion {
        uuid: _,
        icon: _,
        custom_icon: _,
        foreground: _,
        background: _,
        override_url: _,
        quality_check: _,
        tags: _,
        previous_parent: _,
        times: _,
        fields,
        attachments,
        auto_type: _,
        custom_data: _,
        unknown: _,
    } = left;
    if !differing_fields(fields, &right.fields)?.is_empty()
        || !differing_attachments(attachments, &right.attachments)?.is_empty()
    {
        return Ok(false);
    }
    for part in EntryPart::SINGLE {
        if !part.is_same(left, right)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A part of the content of an entry, as a user knows it.
///
/// All parts together are the content that [`is_same_content`] compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryPart {
    /// The field with this name: its value and, for a field that a user has
    /// added, whether it is protected.
    Field(SharedText),
    /// All fields with the setup of a one-time code. Programs store it in
    /// several of them at once: if only one were taken back, they would
    /// contradict each other.
    ///
    /// They are one part only as long as this program can use the code in both
    /// versions. Otherwise each field is a part of its own.
    OneTimeCode,
    /// The attachment with this name.
    Attachment(SharedText),
    /// The tags.
    Tags,
    /// The built-in icon and the custom one that replaces it.
    Icon,
    /// The colour of the text.
    Foreground,
    /// The colour behind the text.
    Background,
    /// The address that is opened instead of the one in the entry.
    OverrideUrl,
    /// Whether the program tells the user about a weak password.
    QualityCheck,
    /// Whether and when the entry expires.
    Expiry,
    /// The settings for auto-type.
    AutoType,
    /// What plugins and other programs have stored.
    CustomData,
    /// What this program does not know, apart from what is in one of the other
    /// parts.
    Unknown,
}

impl EntryPart {
    /// The parts that every entry has exactly once.
    const SINGLE: [Self; 10] = [
        Self::Tags,
        Self::Icon,
        Self::Foreground,
        Self::Background,
        Self::OverrideUrl,
        Self::QualityCheck,
        Self::Expiry,
        Self::AutoType,
        Self::CustomData,
        Self::Unknown,
    ];

    /// Whether two versions have the same in this part.
    fn is_same(&self, left: &EntryVersion, right: &EntryVersion) -> Result<bool> {
        Ok(match self {
            Self::Field(name) => {
                let mut all = differing_fields(&left.fields, &right.fields)?.into_iter();
                !all.any(|field| field.name == *name)
            }
            Self::OneTimeCode => {
                let mut all = differing_fields(&left.fields, &right.fields)?.into_iter();
                !all.any(is_of_code)
            }
            Self::Attachment(name) => {
                let all = differing_attachments(&left.attachments, &right.attachments)?;
                !all.into_iter().any(|file| file.name == *name)
            }
            Self::Tags => are_same_tags(left, right)?,
            Self::Icon => left.icon() == right.icon() && left.custom_icon() == right.custom_icon(),
            Self::Foreground => is_same_colour(left.foreground.as_ref(), right.foreground.as_ref()),
            Self::Background => is_same_colour(left.background.as_ref(), right.background.as_ref()),
            Self::OverrideUrl => {
                is_same_text(left.override_url.as_ref(), right.override_url.as_ref())
            }
            Self::QualityCheck => left.is_quality_checked() == right.is_quality_checked(),
            Self::Expiry => is_same_expiry(left.times.as_ref(), right.times.as_ref()),
            Self::AutoType => is_same_auto_type(left.auto_type.as_ref(), right.auto_type.as_ref()),
            Self::CustomData => {
                is_same_data(left.custom_data.as_ref(), right.custom_data.as_ref())?
            }
            Self::Unknown => is_same_unknown(left, right),
        })
    }
}

/// Whether a field belongs to a one-time code.
pub(super) fn is_of_code(field: &Field) -> bool {
    totp::is_setup_field(field.name.expose())
}

/// Whether one of the versions has a one-time code, and none has one that this
/// program cannot use.
fn has_usable_code(versions: [&EntryVersion; 2]) -> Result<bool> {
    let mut has_code = false;
    for version in versions {
        let stored = totp::stored(version)?;
        if stored.iter().any(|stored| stored.setup.is_err()) {
            return Ok(false);
        }
        has_code |= !stored.is_empty();
    }
    Ok(has_code)
}

/// The fields and attachments that at least one of two versions has, each once:
/// first the fields, then the one-time code, then the attachments, in the order
/// of `first` and then of what only `second` has.
///
/// The parts are the same as in [`differences`], so a list of both versions side
/// by side can mark those that differ.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn members(first: &EntryVersion, second: &EntryVersion) -> Result<Vec<EntryPart>> {
    let has_code = has_usable_code([first, second])?;
    let mut parts = Vec::new();
    let mut names = BTreeSet::new();
    let fields = || first.fields.iter().chain(&second.fields);
    for field in fields().filter(|field| !(has_code && is_of_code(field))) {
        if names.insert(field.name.expose()) {
            push(&mut parts, EntryPart::Field(field.name.clone()))?;
        }
    }
    if has_code && fields().any(is_of_code) {
        push(&mut parts, EntryPart::OneTimeCode)?;
    }
    names.clear();
    for file in first.attachments.iter().chain(&second.attachments) {
        if names.insert(file.name.expose()) {
            push(&mut parts, EntryPart::Attachment(file.name.clone()))?;
        }
    }
    Ok(parts)
}

/// What differs between two versions of an entry: first the fields in the order
/// of their names, then the one-time code, then the attachments in the order of
/// their names, then the other parts.
///
/// The result is empty exactly if [`is_same_content`] says that both are the
/// same. A field or an attachment that only one of the versions has is a
/// difference; one that was given another name is two of them. The order of
/// the versions does not matter.
///
/// It names a password that has changed, but holds none of its values.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn differences(left: &EntryVersion, right: &EntryVersion) -> Result<Vec<EntryPart>> {
    let fields = differing_fields(&left.fields, &right.fields)?;
    let files = differing_attachments(&left.attachments, &right.attachments)?;
    let has_code = has_usable_code([left, right])?;
    let is_other_code = has_code && fields.iter().copied().any(is_of_code);
    let fields = fields.into_iter();
    let fields = fields.filter(|field| !(has_code && is_of_code(field)));
    let fields = fields.map(|field| EntryPart::Field(field.name.clone()));
    let code = is_other_code.then_some(EntryPart::OneTimeCode);
    let files = files.into_iter().map(|file| file.name.clone());
    let files = files.map(EntryPart::Attachment);
    let mut differing = collect(fields.chain(code).chain(files))?;
    for part in EntryPart::SINGLE {
        if !part.is_same(left, right)? {
            push(&mut differing, part)?;
        }
    }
    Ok(differing)
}

/// An absent text is an empty one.
pub(super) fn is_same_text(left: Option<&SharedText>, right: Option<&SharedText>) -> bool {
    let is_empty = |text: Option<&SharedText>| text.is_none_or(SharedText::is_empty);
    left == right || (is_empty(left) && is_empty(right))
}

/// The original sorts the tags, so their order says nothing.
fn are_same_tags(left: &EntryVersion, right: &EntryVersion) -> Result<bool> {
    if left.tags == right.tags {
        return Ok(true);
    }
    let (mut left, mut right) = (left.tags()?, right.tags()?);
    left.sort_unstable();
    right.sort_unstable();
    Ok(left == right)
}

fn is_same_colour(left: Option<&Colour>, right: Option<&Colour>) -> bool {
    let rgb = |colour: Option<&Colour>| colour.and_then(Colour::rgb);
    let is_same_rgb = rgb(left).is_some() && rgb(left) == rgb(right);
    is_same_rgb || is_same_text(left.map(Colour::text), right.map(Colour::text))
}

fn is_same_expiry(left: Option<&Times>, right: Option<&Times>) -> bool {
    let default = Times::default();
    let (left, right) = (left.unwrap_or(&default), right.unwrap_or(&default));
    left.expiry.get() == right.expiry.get() && left.expires() == right.expires()
}

/// What is unknown in the times belongs to no time that a user sees.
fn is_same_unknown(left: &EntryVersion, right: &EntryVersion) -> bool {
    let default = Times::default();
    let (own, other) = (left.times.as_ref(), right.times.as_ref());
    left.unknown == right.unknown
        && own.unwrap_or(&default).unknown == other.unwrap_or(&default).unknown
}

/// The members that are not the same in two lists, one for each name, in the
/// order of the names. The order of the lists does not matter. Of several
/// members with the same name it does, because a program shows only one of
/// them.
fn differing<'m, T>(
    left: impl IntoIterator<Item = &'m T>,
    right: impl IntoIterator<Item = &'m T>,
    name: impl Fn(&'m T) -> &'m str,
    is_same: impl Fn(&T, &T) -> bool,
) -> Result<Vec<&'m T>> {
    let mut left: Vec<&T> = collect(left)?;
    let mut right: Vec<&T> = collect(right)?;
    // Members with the same name stay in their order, which in a list is that
    // of their addresses. A sort that keeps it by itself needs memory and
    // cannot report that there is none.
    let key = |member: &&'m T| (name(member), core::ptr::from_ref::<T>(*member));
    left.sort_unstable_by_key(key);
    right.sort_unstable_by_key(key);
    let (mut left, mut right) = (left.as_slice(), right.as_slice());
    let mut differing = Vec::new();
    loop {
        let first = [left.first(), right.first()].into_iter().flatten();
        let Some(next) = first.min_by_key(|member| name(member)) else {
            return Ok(differing);
        };
        let next: &'m T = next;
        let own = take_named(&mut left, |member| name(member) == name(next));
        let other = take_named(&mut right, |member| name(member) == name(next));
        let mut pairs = own.iter().zip(other);
        if own.len() != other.len() || !pairs.all(|(own, other)| is_same(own, other)) {
            push(&mut differing, next)?;
        }
    }
}

/// Takes the members at the beginning of a sorted list that are meant.
fn take_named<'l, 'm, T>(list: &mut &'l [&'m T], is_meant: impl Fn(&'m T) -> bool) -> &'l [&'m T] {
    let count = list.iter().take_while(|member| is_meant(member)).count();
    let (taken, rest) = list.split_at(count);
    *list = rest;
    taken
}

/// The attachments that differ, one for each name.
fn differing_attachments<'f>(
    left: &'f [AttachedFile],
    right: &'f [AttachedFile],
) -> Result<Vec<&'f AttachedFile>> {
    differing(left, right, |file| file.name.expose(), PartialEq::eq)
}

/// The fields that differ, one for each name. A standard field does not if both sides
/// have only empty ones or none of it, however many: the checksum of a version leaves
/// them out in the same way. Otherwise a merge would take two versions for the same one
/// and then find that they are not (SYNC-25a).
fn differing_fields<'f>(left: &'f [Field], right: &'f [Field]) -> Result<Vec<&'f Field>> {
    let empty = field_name::STANDARD.map(|name| {
        let mut all = left.iter().chain(right);
        let says_nothing = |field: &Field| field.value.is_empty() && field.unknown.is_empty();
        (
            name,
            all.all(|field| field.name.expose() != name || says_nothing(field)),
        )
    });
    let counts = |field: &&Field| !empty.contains(&(field.name.expose(), true));
    differing(
        left.iter().filter(counts),
        right.iter().filter(counts),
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

fn is_same_data(left: Option<&CustomData>, right: Option<&CustomData>) -> Result<bool> {
    let default = CustomData::default();
    let (left, right) = (left.unwrap_or(&default), right.unwrap_or(&default));
    let items = differing(&left.items, &right.items, name_of_item, PartialEq::eq)?;
    Ok(items.is_empty() && left.unknown == right.unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        kdbx::Attachment,
        model::{Time, Unknown, Uuid, Value},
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
                let parts = differences(left, right).unwrap();
                assert_eq!(parts.is_empty(), index == other, "{index} and {other}");
                assert_eq!(is_same_content(left, right).unwrap(), index == other);
                assert_eq!(parts, differences(right, left).unwrap());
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
        assert!(is_same_content(&plain, &filled_in).unwrap());
        assert!(is_same_content(&filled_in, &plain).unwrap());

        // A file can have a field several times. What a program shows is the last one.
        let titles = |values: &[&str]| {
            with(|v| {
                v.fields.extend(values.iter().map(|value| Field {
                    name: field_name::TITLE.into(),
                    value: (*value).into(),
                    protected: false,
                    unknown: Unknown::default(),
                }));
            })
        };
        for (left, right, is_same) in [
            (&["", ""][..], &[""][..], true),
            (&["", "", ""], &["", ""], true),
            (&["", ""], &[], true),
            (&["", "a"], &["a"], false),
            (&["a", ""], &["a"], false),
            (&["a", ""], &[""], false),
        ] {
            let (left, right) = (titles(left), titles(right));
            assert_eq!(is_same_content(&left, &right).unwrap(), is_same);
            assert_eq!(is_same_content(&right, &left).unwrap(), is_same);
        }

        let unreadable = with(|v| {
            v.icon = Value::Unreadable("x".into());
            v.custom_icon = Value::Unreadable("x".into());
            v.quality_check = Value::Unreadable("x".into());
            v.times = times(|t| t.expires = Value::Unreadable("x".into()));
        });
        assert!(is_same_content(&unreadable, &filled_in).unwrap());

        let red = |text: &str| with(|v| v.foreground = Some(SharedText::from(text).into()));
        assert!(is_same_content(&red("Red"), &red("#ff0000")).unwrap());
        assert!(!is_same_content(&red("Red"), &red("#ff0001")).unwrap());
        assert!(!is_same_content(&red("rot"), &red("no")).unwrap());
        let tags = |text: &str| with(|v| v.tags = Some(text.into()));
        assert!(is_same_content(&tags("b, a;b"), &tags("a;b")).unwrap());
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
        assert!(is_same_content(&window(None), &window(Some(""))).unwrap());
    }

    /// What the writer makes of the marks is not a change.
    #[test]
    fn only_marks_of_own_fields_that_a_file_can_leave_out_are_content() {
        let is_same = |name: &str, value: &str| {
            let marked = |mark| with(|v| v.set_field(name, value.into(), mark));
            is_same_content(&marked(true), &marked(false)).unwrap()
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
        assert!(is_same_content(&version, &sorted).unwrap());
        sorted.attachments.reverse();
        assert!(is_same_content(&version, &sorted).unwrap());
        sorted.custom_data.as_mut().unwrap().items.reverse();
        assert!(is_same_content(&version, &sorted).unwrap());
        // Sequences are tried one after the other.
        let associations = ["a", "b"].map(|window| Association {
            window: Some(window.into()),
            ..Association::default()
        });
        version.auto_type.get_or_insert_default().associations = associations.to_vec();
        let mut other = version.clone();
        assert!(is_same_content(&version, &other).unwrap());
        other.auto_type.as_mut().unwrap().associations.reverse();
        assert!(!is_same_content(&version, &other).unwrap());
    }
}
