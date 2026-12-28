//! What an object in memory has and its file would not have.
//!
//! What is read from a file can always be written again without a loss. A
//! change can bring a text to a place that cannot hold it, or take a value
//! away whose element had attributes. Whoever changes an object asks here, so
//! that the object in memory is the one that comes back from the file: a merge
//! compares both.

use super::{
    can_hold,
    names::{CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, USAGE_COUNT},
    write::is_marked,
};
use crate::{
    model::{Colour, CustomData, EntryVersion, Group, Times, Unknown},
    secret::SharedText,
};

/// A text with the name of its element and the unknown content of the object
/// to which it belongs.
type Place<'o> = (&'o Unknown, &'static str, Option<&'o SharedText>);

/// The text, if it would lose characters in its element. One that was
/// encrypted in the file from which it comes is encrypted again and can hold
/// every character.
fn lossy<'o>((unknown, name, text): Place<'o>) -> Option<&'o str> {
    let text = text.map(SharedText::expose)?;
    let is_kept = can_hold(text) || is_marked(unknown.value_attributes(name));
    (!is_kept).then_some(text)
}

/// The texts of a version that would lose characters in a file. The values of
/// its fields are never among them.
pub(crate) fn lossy_texts(version: &EntryVersion) -> impl Iterator<Item = &str> {
    let unknown = &version.unknown;
    let foreground = version.foreground.as_ref().map(Colour::text);
    let background = version.background.as_ref().map(Colour::text);
    let own = [
        (unknown, "ForegroundColor", foreground),
        (unknown, "BackgroundColor", background),
        (unknown, "OverrideURL", version.override_url.as_ref()),
        (unknown, "Tags", version.tags.as_ref()),
    ];
    let fields = version.fields.iter();
    let fields = fields.map(|field| (&field.unknown, "Key", Some(&field.name)));
    let files = version.attachments.iter();
    let files = files.map(|file| (&file.unknown, "Key", Some(&file.name)));
    let auto_type = version.auto_type.iter().flat_map(|auto_type| {
        let sequence = auto_type.default_sequence.as_ref();
        let sequence: Place<'_> = (&auto_type.unknown, "DefaultSequence", sequence);
        let associations = auto_type.associations.iter().flat_map(|association| {
            let unknown = &association.unknown;
            let window: Place<'_> = (unknown, "Window", association.window.as_ref());
            [
                window,
                (unknown, "KeystrokeSequence", association.sequence.as_ref()),
            ]
        });
        associations.chain([sequence])
    });
    let data = version.custom_data.iter().flat_map(|data| &data.items);
    let data = data.flat_map(|item| {
        let key: Place<'_> = (&item.unknown, "Key", item.key.as_ref());
        [key, (&item.unknown, "Value", item.value.as_ref())]
    });
    let all = own.into_iter().chain(fields).chain(files);
    all.chain(auto_type).chain(data).filter_map(lossy)
}

/// The texts of a group itself that would lose characters in a file.
pub(crate) fn lossy_texts_of_group(group: &Group) -> impl Iterator<Item = &str> {
    let unknown = &group.unknown;
    let texts: [Place<'_>; 4] = [
        (unknown, "Name", group.name.as_ref()),
        (unknown, "Notes", group.notes.as_ref()),
        (
            unknown,
            "DefaultAutoTypeSequence",
            group.default_auto_type_sequence.as_ref(),
        ),
        (unknown, "Tags", group.tags.as_ref()),
    ];
    texts.into_iter().filter_map(lossy)
}

/// Forgets the attributes of values that the version does not have any more.
/// An absent value has no element in the file, so nothing could carry them.
pub(crate) fn forget_absent_values(version: &mut EntryVersion) {
    let absent = [
        ("IconID", version.icon.is_absent()),
        (CUSTOM_ICON, version.custom_icon.is_absent()),
        ("ForegroundColor", version.foreground.is_none()),
        ("BackgroundColor", version.background.is_none()),
        ("OverrideURL", version.override_url.is_none()),
        ("QualityCheck", version.quality_check.is_absent()),
        ("Tags", version.tags.is_none()),
        (PREVIOUS_PARENT, version.previous_parent.is_absent()),
    ];
    forget(&mut version.unknown, &absent);
    forget_times(version.times.as_mut());
    if let Some(auto_type) = &mut version.auto_type {
        let absent = [
            ("Enabled", auto_type.enabled.is_absent()),
            ("DataTransferObfuscation", auto_type.obfuscation.is_absent()),
            ("DefaultSequence", auto_type.default_sequence.is_none()),
        ];
        forget(&mut auto_type.unknown, &absent);
        for association in &mut auto_type.associations {
            let absent = [
                ("Window", association.window.is_none()),
                ("KeystrokeSequence", association.sequence.is_none()),
            ];
            forget(&mut association.unknown, &absent);
        }
    }
    forget_data(version.custom_data.as_mut());
}

/// As [`forget_absent_values`], for a group without the objects in it.
pub(crate) fn forget_absent_values_of_group(group: &mut Group) {
    let sequence = group.default_auto_type_sequence.is_none();
    let absent = [
        ("Name", group.name.is_none()),
        ("Notes", group.notes.is_none()),
        ("IconID", group.icon.is_absent()),
        (CUSTOM_ICON, group.custom_icon.is_absent()),
        ("IsExpanded", group.expanded.is_absent()),
        ("DefaultAutoTypeSequence", sequence),
        ("EnableAutoType", group.auto_type_enabled.is_absent()),
        ("EnableSearching", group.searching_enabled.is_absent()),
        (
            "LastTopVisibleEntry",
            group.last_top_visible_entry.is_absent(),
        ),
        (PREVIOUS_PARENT, group.previous_parent.is_absent()),
        ("Tags", group.tags.is_none()),
    ];
    forget(&mut group.unknown, &absent);
    forget_times(group.times.as_mut());
    forget_data(group.custom_data.as_mut());
}

fn forget_times(times: Option<&mut Times>) {
    let Some(times) = times else { return };
    let absent = [
        ("CreationTime", times.created.is_absent()),
        ("LastModificationTime", times.last_modified.is_absent()),
        (LAST_ACCESSED, times.last_accessed.is_absent()),
        ("ExpiryTime", times.expiry.is_absent()),
        ("Expires", times.expires.is_absent()),
        (USAGE_COUNT, times.usage_count.is_absent()),
        (LOCATION_CHANGED, times.location_changed.is_absent()),
    ];
    forget(&mut times.unknown, &absent);
}

fn forget_data(data: Option<&mut CustomData>) {
    for item in data.into_iter().flat_map(|data| &mut data.items) {
        let absent = [
            ("Key", item.key.is_none()),
            ("Value", item.value.is_none()),
            ("LastModificationTime", item.last_modified.is_absent()),
        ];
        forget(&mut item.unknown, &absent);
    }
}

fn forget(unknown: &mut Unknown, values: &[(&str, bool)]) {
    if unknown.is_empty() {
        return;
    }
    for (name, is_absent) in values {
        if *is_absent {
            unknown.remove_value_attributes(name);
        }
    }
}
