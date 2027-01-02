//! The same version in two forms, one of which lacks what an older version of
//! the format cannot hold or what a program does not know (SYNC-16, KDBX-05).

use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    edit::delete_icons,
    merge::{Log, merge},
    model::{Database, Value},
    secret::SecretBytes,
};

use crate::{
    checks::{assert_same, merged},
    doc::{ENTRY, INNER, OTHER, TOP, content, read_with, write_with},
    example::at,
};

const ICON: &str = "aWNvbi1pY29uLWljb24tMQ==";
const ELSEWHERE: &str = "ZWxzZXdoZXJlLWdyb3VwMQ==";

/// The times of the versions in the document.
const CURRENT: i64 = 10;
const EARLIER: i64 = 5;

fn time(seconds: i64) -> String {
    STANDARD.encode(at(seconds).seconds().to_le_bytes())
}

/// An entry with the places at which a file can lack something. The names of
/// those in an earlier version begin with `earlier`.
fn version(prefix: &str, modified: i64) -> String {
    let (moved, modified) = (time(1), time(modified));
    format!(
        "<UUID>{ENTRY}</UUID><IconID{{ value}}>7</IconID>{{ version}}\
         <Times><LastModificationTime>{modified}</LastModificationTime>\
         <LocationChanged>{moved}</LocationChanged>{{ times}}</Times>\
         <String><Key>Password</Key><Value Protected=\"True\">[[invented]]</Value>{{ field}}</String>\
         <Binary><Key>note.txt</Key><Value Ref=\"0\"/>{{ file}}</Binary>\
         <AutoType><Enabled>True</Enabled>{{ auto-type}}\
         <Association><Window>w</Window>{{ association}}</Association></AutoType>\
         <CustomData>{{ data}}<Item><Key>k</Key><Value>v</Value>{{ item}}</Item></CustomData>"
    )
    .replace("{ ", &format!("{{{prefix}"))
}

/// The document with a text at some of the places. They are empty otherwise.
fn document(parts: &[(&str, &str)]) -> Database {
    let (current, earlier) = (version("", CURRENT), version("earlier ", EARLIER));
    let changed = time(CURRENT);
    let times = format!(
        "<LastModificationTime>{changed}</LastModificationTime>\
         <LocationChanged>{changed}</LocationChanged>"
    );
    let document = format!(
        "<KeePassFile{{file attribute}}><Meta><DatabaseName{{meta value}}>n</DatabaseName>\
         <DatabaseNameChanged>{changed}</DatabaseNameChanged>\
         <SettingsChanged>{changed}</SettingsChanged>\
         <MemoryProtection><ProtectNotes>True</ProtectNotes>{{protection}}</MemoryProtection>\
         <CustomIcons>{{icons}}<Icon><UUID>{ICON}</UUID><Data>AAAA</Data>{{icon}}</Icon>\
         </CustomIcons><CustomData>{{meta data}}<Item><Key>k</Key><Value>v</Value>\
         {{meta item}}</Item></CustomData>{{meta}}</Meta>\
         <Root><Group><UUID>{TOP}</UUID><Times>{times}</Times>\
         <Entry>{current}<History>{{history}}<Entry>{earlier}</Entry></History></Entry>\
         <Group><UUID>{INNER}</UUID><Name{{group value}}>g</Name>{{group}}\
         <Times>{times}{{group times}}</Times><CustomData>{{group data}}\
         <Item><Key>k</Key><Value>v</Value>{{group item}}</Item></CustomData></Group></Group>\
         <DeletedObjects>{{deleted}}<DeletedObject><UUID>{OTHER}</UUID>\
         <DeletionTime>{changed}</DeletionTime>{{record}}</DeletedObject></DeletedObjects>\
         {{root}}</Root>{{document}}</KeePassFile>"
    );
    let mut rest = document.as_str();
    let mut filled = String::new();
    let mut used = 0;
    while let Some((before, behind)) = rest.split_once('{') {
        let (place, behind) = behind.split_once('}').unwrap();
        filled.push_str(before);
        for (_, text) in parts.iter().filter(|(name, _)| *name == place) {
            filled.push_str(text);
            used += 1;
        }
        rest = behind;
    }
    assert_eq!(used, parts.len(), "{parts:?}");
    let attachments = [content("invented", false)];
    read_with(&(filled + rest), &attachments).unwrap().0
}

const UNKNOWN: [&str; 2] = ["<New>1</New>", "<New>2</New>"];
const ATTRIBUTE: [&str; 2] = [" note=\"1\"", " note=\"2\""];
const QUALITY: &str = "<QualityCheck>False</QualityCheck>";

/// What a file can lack: the place, and the text that stands there. If there is
/// a second one, it is another value of the same thing.
fn parts() -> Vec<(&'static str, String, Option<String>)> {
    let mut parts = Vec::new();
    let elements = [
        "meta",
        "protection",
        "icons",
        "icon",
        "meta data",
        "meta item",
        "history",
        "group",
        "group times",
        "group data",
        "group item",
        "deleted",
        "record",
        "root",
        "document",
    ];
    let attributes = ["file attribute", "meta value", "group value"];
    let of_version = [
        "version",
        "times",
        "field",
        "file",
        "auto-type",
        "association",
        "data",
        "item",
    ];
    let earlier = |place: &str| -> &'static str { format!("earlier {place}").leak() };
    let pair = |[one, other]: [&str; 2]| (one.to_owned(), Some(other.to_owned()));
    let all = elements
        .into_iter()
        .chain(of_version)
        .chain(of_version.map(earlier));
    let attributes = attributes.into_iter().chain(["value", "earlier value"]);
    for (place, texts) in all
        .map(|place| (place, UNKNOWN))
        .chain(attributes.map(|place| (place, ATTRIBUTE)))
    {
        let (one, other) = pair(texts);
        parts.push((place, one, other));
    }
    let modified = |seconds| {
        format!(
            "<LastModificationTime>{}</LastModificationTime>",
            time(seconds)
        )
    };
    let previous = |group: &str| format!("<PreviousParentGroup>{group}</PreviousParentGroup>");
    for place in ["version", "earlier version"] {
        parts.push((place, QUALITY.into(), None));
        parts.push((place, previous(INNER), Some(previous(ELSEWHERE))));
    }
    for place in ["item", "earlier item", "group item"] {
        parts.push((place, modified(1), Some(modified(2))));
    }
    let tags = ["<Tags>one;two</Tags>", "<Tags>three</Tags>"];
    parts.push(("group", tags[0].into(), Some(tags[1].into())));
    parts.push(("group", previous(ELSEWHERE), Some(previous(TOP))));
    parts.push((
        "icon",
        "<Name>one</Name>".into(),
        Some("<Name>two</Name>".into()),
    ));
    // With another time an icon or an item is newer, and not another form.
    parts.push(("icon", modified(1), None));
    parts.push(("meta item", modified(1), None));
    parts
}

/// What one side has and the other one lacks is there afterwards, and neither the
/// history gets a second form of the version nor the user a conflict. A target
/// that lacks it does not have to be written.
#[test]
fn what_one_side_lacks_comes_from_the_other_one() {
    let poor = document(&[]);
    for (place, text, _) in parts() {
        let full = document(&[(place, &text)]);
        assert!(full != poor, "{place}");
        for (local, remote) in [(&poor, &full), (&full, &poor)] {
            let merged = merged(local, remote);
            assert_same(&merged.database, &full, &format!("{place}: {text}"));
            assert_eq!(merged.log, Log::default(), "{place}: {text}");
            assert!(merged.remote.is_empty(), "{place}: {text}");
            // If that file is the only one, it has to be written all the same. Only
            // where an earlier version was does not matter.
            let is_place = place == "earlier version" && text.contains("<PreviousParent");
            let has_all = core::ptr::eq(remote, &full) || is_place;
            assert_eq!(merged.is_remote_complete, has_all, "{place}: {text}");
        }
    }
}

/// A text that is no identifier says more than no group at all, and less than one.
#[test]
fn a_former_group_that_cannot_be_read() {
    let previous = |group: &str| format!("<PreviousParentGroup>{group}</PreviousParentGroup>");
    let [unreadable, known] = ["unreadable", INNER].map(previous);
    for place in ["version", "earlier version", "group"] {
        let steps = [("", &*unreadable), (&*unreadable, &*known)];
        for (poor, full) in steps {
            let [poor, full] = [poor, full].map(|text| document(&[(place, text)]));
            for (local, remote) in [(&poor, &full), (&full, &poor)] {
                let merged = merged(local, remote);
                assert_same(&merged.database, &full, place);
                assert_eq!(merged.log, Log::default(), "{place}");
                assert!(merged.remote.is_empty(), "{place}");
            }
        }
    }
}

/// Each side lacks something else. Both things are there afterwards.
#[test]
fn each_side_lacks_something_else() {
    let parts = parts();
    for (number, (place, text, _)) in parts.iter().enumerate() {
        for (other_place, other_text, _) in &parts[number + 1..] {
            let [one, other] = [(*place, text.as_str()), (*other_place, other_text.as_str())];
            // Two elements with the same name at one place are one that is
            // different.
            let both = document(&[one, other]);
            let merged = merge(&document(&[one]), &document(&[other])).unwrap();
            let what = format!("{one:?} {other:?}");
            // The order of the elements is not the point.
            let texts = [&merged.database, &both].map(|own| {
                let mut letters: Vec<char> = write_with(own).0.chars().collect();
                letters.sort_unstable();
                letters
            });
            assert!(texts[0] == texts[1], "{what}");
            assert_eq!(merged.log, Log::default(), "{what}");
            assert!(merged.remote.is_empty(), "{what}");
        }
    }
}

/// Really different values are no two forms of one version. An entry keeps both
/// of them.
#[test]
fn different_values_are_two_versions() {
    for (place, text, other) in parts() {
        let Some(other) = other else { continue };
        let [one, other] = [&text, &other].map(|text| document(&[(place, text)]));
        let merged = merge(&one, &other).unwrap();
        let entry = merged.database.entries().next().unwrap();
        let is_previous = text.contains("PreviousParentGroup");
        let earlier = match place.strip_prefix("earlier ") {
            Some(_) if !is_previous => 2,
            None if version("", 0).contains(&format!("{{{place}}}")) && !is_previous => 2,
            _ => 1,
        };
        assert_eq!(entry.earlier_versions().len(), earlier, "{place}: {text}");
    }
}

/// A side with both forms has them for a reason, and both stay. If the target
/// has one of them, that is enough.
#[test]
fn both_forms_of_one_side_stay() {
    let full = document(&[("earlier version", QUALITY)]);
    let poor = document(&[]);
    let mut both = full.clone();
    let entry = &mut both.root.entries[0];
    let other = poor.root.entries[0].earlier_versions()[0].clone();
    entry.history.as_mut().unwrap().versions.push(other);
    for remote in [&full, &poor] {
        let merged = merged(&both, remote);
        assert!(merged.database == both);
        assert!(merged.remote.is_empty());
    }
}

/// Versions of the same second compete for the places in a history. Which ones
/// stay must not depend on the form, or the next merge with the poorer side
/// would choose others.
#[test]
fn the_form_does_not_decide_which_versions_stay() {
    let example = document(&[("earlier version", QUALITY)]);
    for first in (0..100).step_by(10) {
        let mut full = example.clone();
        full.meta.history_max_items = 3.into();
        let history = full.root.entries[0].history.as_mut().unwrap();
        let version = |number: u32| {
            let mut version = history.versions[0].clone();
            version.set_field("Title", format!("Title {number}").into(), false);
            version
        };
        history.versions = (first..first + 6).map(version).collect();
        let mut poor = full.clone();
        let history = poor.root.entries[0].history.as_mut().unwrap();
        let versions = history.versions.iter_mut();
        versions.for_each(|version| version.quality_check = Value::Absent);
        // The other side has changed the entry, so the limits count.
        full.root.entries[0]
            .current
            .set_field("Title", "Changed".into(), false);
        let times = full.root.entries[0].current.times.as_mut().unwrap();
        times.last_modified = at(CURRENT + 5).into();
        merged(&full, &poor);
    }
}

/// The tags of a group that somebody has taken away do not come back: that is a
/// change with a time of its own.
#[test]
fn what_was_taken_away_later_stays_away() {
    let tagged = document(&[("group", "<Tags>one</Tags>")]);
    let mut without = tagged.clone();
    let group = &mut without.root.groups[0];
    group.tags = None;
    group.times.as_mut().unwrap().last_modified = at(CURRENT + 1).into();
    let merged = merged(&tagged, &without);
    assert!(merged.database == without);
    assert_eq!(merged.log, Log::default());
}

/// An icon of an entry or a group, with an attribute that goes with it.
fn icon(uuid: &str) -> String {
    format!("<CustomIconUUID note=\"{uuid}\">{uuid}</CustomIconUUID>")
}

/// The version of the target has another icon and lacks something. Its icon counts,
/// and what it lacks stays.
#[test]
fn the_fuller_form_with_the_icon_of_the_target() {
    let tags = "<Tags>one</Tags>";
    for (place, part) in [("earlier version", QUALITY), ("group", tags)] {
        let with = |icon: &str, part: &str| document(&[(place, icon), (place, part)]);
        let (one, other) = (icon(ICON), icon(OTHER));
        let merged = merged(&with(&one, part), &with(&other, ""));
        assert_same(&merged.database, &with(&other, part), place);
        assert!(merged.remote.is_empty());
        let is_group = place == "group";
        assert_eq!(merged.log.conflicts.len(), usize::from(is_group));
    }
}

/// Both sides have changed a group or an icon in the same second, and the target
/// lacks something as well, because an older program has written it. Its values
/// count, but that is no reason to give up the tags of a group or the name of an
/// icon.
#[test]
fn what_the_target_lacks_stays_after_a_tie() {
    let with = |place: &str, part: &str, value: u8| {
        let mut database = document(&[(place, part)]);
        if place == "group" {
            database.root.groups[0].name = Some(format!("Group {value}").into());
        } else {
            let icons = database.meta.custom_icons.as_mut().unwrap();
            icons.icons[0].data = Arc::new(SecretBytes::from(vec![value; 3])).into();
        }
        database
    };
    let parts = [
        ("group", "<Tags>one</Tags>", "<Tags>two</Tags>"),
        ("group", UNKNOWN[0], UNKNOWN[1]),
        ("icon", "<Name>one</Name>", "<Name>two</Name>"),
        ("icon", UNKNOWN[0], UNKNOWN[1]),
    ];
    for (place, part, other) in parts {
        for (target, expected) in [("", part), (other, other), (part, part)] {
            let result = merged(&with(place, part, 1), &with(place, target, 2));
            assert_same(&result.database, &with(place, expected, 2), part);
            assert_eq!(result.log.conflicts.len(), 1);
            assert!(result.remote.is_empty(), "{part}");
        }
    }
}

/// One side has a version with two icons. The poorer form at the target is the one
/// with the same icon, and not a third version.
#[test]
fn a_poorer_form_belongs_to_the_version_with_its_icon() {
    let place = "earlier version";
    let version = |icon: &str, part: &str| document(&[(place, icon), (place, part)]);
    let (one, other) = (icon(ICON), icon(OTHER));
    let mut both = version(&one, QUALITY);
    let more = version(&other, QUALITY).root.entries[0].earlier_versions()[0].clone();
    let history = both.root.entries[0].history.as_mut().unwrap();
    history.versions.push(more);
    for icon in [&one, &other] {
        let merged = merged(&both, &version(icon, ""));
        assert_same(&merged.database, &both, icon);
        assert!(merged.remote.is_empty());
    }
}

/// One side has deleted an icon, but the other one has used it since. The
/// references are back then, with their attributes.
#[test]
fn a_reference_that_is_back_has_its_attributes() {
    let own = icon(ICON);
    let used = document(&[("version", &own), ("earlier version", &own)]);
    let mut deleted = used.clone();
    let icon = deleted.meta.custom_icons.as_ref().unwrap().icons[0].uuid;
    delete_icons(&mut deleted, &[icon.unwrap()], None, at(CURRENT - 1)).unwrap();
    for (local, remote) in [(&used, &deleted), (&deleted, &used)] {
        let merged = merged(local, remote);
        assert!(merged.database.root == used.root);
    }
}

/// An object was moved on both sides in the same second, to different groups. The
/// group in which it was before belongs to its move and is not taken for a part
/// that the other file lacks, also if that one lacks something else.
#[test]
fn the_former_group_belongs_to_the_move() {
    let previous = format!("<PreviousParentGroup>{INNER}</PreviousParentGroup>");
    let local = document(&[("version", &previous), ("version", QUALITY)]);
    let mut remote = document(&[]);
    let entry = remote.root.entries.pop().unwrap();
    remote.root.groups[0].entries.push(entry);
    let merged = merged(&local, &remote).database;
    let entry = &merged.root.groups[0].entries[0];
    assert!(entry.current.previous_parent.is_absent());
    assert!(!entry.current.is_quality_checked());
}

/// Both sides have the same versions, and only the list of the earlier ones has another
/// unknown element on each side. It has no time.
#[test]
fn unknown_content_of_a_history_comes_from_the_target() {
    let [one, other] = UNKNOWN.map(|unknown| document(&[("history", unknown)]));
    for (own, target) in [(&one, &other), (&other, &one)] {
        let result = merged(own, target);
        assert_same(&result.database, target, "history");
        assert!(result.remote.is_empty() && !result.local.is_empty());
    }
}
