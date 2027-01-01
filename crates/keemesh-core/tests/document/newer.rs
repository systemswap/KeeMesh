//! A file of the next minor version of the format on its whole way: opened,
//! changed, saved and merged with the file of a device that still has an older
//! one (KDBX-04, KDBX-05).

use keemesh_core::{
    edit::change_entry,
    file,
    kdbx::{FormatVersion, Limits, Settings, TransformedKey},
    merge::{FileSettings, merge, merge_settings},
    model::{Database, Time, Uuid},
};

use crate::{
    forge::{self, Forge},
    roundtrip::open,
    support::PASSWORD,
};

/// What a later version could bring, at every kind of place.
const NEW: [&str; 6] = [
    "<NewSetting><Part Kind=\"a\">1</Part></NewSetting>",
    "<NewList></NewList>",
    "<NewOfGroup>2</NewOfGroup>",
    "<NewOfEntry>3</NewOfEntry>",
    "<NewOfField>4</NewOfField>",
    "<NewOfTimes>5</NewOfTimes>",
];

const MAIL: Uuid = Uuid::from_bytes([1; 16]);
const BANK: Uuid = Uuid::from_bytes([2; 16]);

fn time(seconds: i64) -> Time {
    Time::from_seconds(63_900_000_000 + seconds)
}

/// The same database in both files; the newer one has the new parts.
fn document(new: [&str; 6]) -> String {
    let [setting, list, group, entry, field, times] = new;
    let times = format!(
        "<Times><CreationTime>2025-01-01T00:00:00Z</CreationTime>\
         <LastModificationTime>2025-01-01T00:00:00Z</LastModificationTime>{times}</Times>"
    );
    let entry = |uuid: &str, title: &str| {
        format!(
            "<Entry><UUID>{uuid}</UUID>{times}<String><Key>Title</Key><Value>{title}</Value>\
             {field}</String><String><Key>Password</Key>\
             <Value ProtectInMemory=\"True\">secret of {title}</Value></String>{entry}</Entry>"
        )
    };
    let entries = [
        entry("AQEBAQEBAQEBAQEBAQEBAQ==", "Mail"),
        entry("AgICAgICAgICAgICAgICAg==", "Bank"),
    ];
    format!(
        "<KeePassFile><Meta><Generator>Later</Generator>{setting}</Meta><Root><Group>\
         <UUID>CQkJCQkJCQkJCQkJCQkJCQ==</UUID><Name>Top</Name>{group}{}</Group>{list}</Root>\
         </KeePassFile>",
        entries.concat()
    )
}

fn rename(database: &mut Database, entry: Uuid, title: &str, now: Time) {
    let mut version = database.entry(entry).unwrap().current.clone();
    version.set_field("Title", title.into(), false);
    assert_eq!(change_entry(database, entry, version, now), Ok(true));
}

fn saved(database: &Database, settings: &Settings, key: &TransformedKey) -> Vec<u8> {
    file::save(database, settings, key, &Limits::DESKTOP).unwrap()
}

/// The file has the number of the newer version, its new parts and the
/// titles.
fn assert_complete(data: &[u8], titles: [&str; 2]) {
    let raw = forge::read(data, PASSWORD);
    assert_eq!((raw.major, raw.minor), (4, 2));
    assert_eq!(raw.outer_field(13), b"new outside");
    assert_eq!(raw.inner_field(9), b"new inside");
    let document = str::from_utf8(&raw.xml).unwrap();
    for new in NEW {
        assert!(document.contains(new), "{new} in {document}");
    }
    // One entry has it in its current version and in the one before. The other
    // has it once: the version that an older program has changed never had it,
    // and the one that had it is in the history then.
    for new in &NEW[3..] {
        assert_eq!(document.matches(new).count(), 3, "{new} in {document}");
    }
    let (opened, _) = open(data).unwrap();
    assert!(opened.remarks.file.newer_version && opened.remarks.file.unknown_parts);
    for (entry, title) in [MAIL, BANK].into_iter().zip(titles) {
        let version = &opened.database.entry(entry).unwrap().current;
        assert_eq!(version.title(), title);
        let password = version.field("Password").unwrap();
        assert!(password.value.expose().starts_with("secret of "));
    }
}

#[test]
fn a_file_of_the_next_version_is_changed_and_merged_without_a_loss() {
    let later = Forge {
        minor: 2,
        extra_outer: vec![(5, (13, b"new outside".to_vec()))],
        extra_inner: vec![(2, (9, b"new inside".to_vec()))],
        ..Forge::default()
    };
    let older = Forge {
        minor: 0,
        ..Forge::default()
    };
    let (mut new, new_key) = open(&later.file(&document(NEW), PASSWORD)).unwrap();
    let (mut old, old_key) = open(&older.file(&document([""; 6]), PASSWORD)).unwrap();
    assert_eq!(old.settings.version, FormatVersion::V4_0);

    rename(&mut new.database, MAIL, "Post", time(10));
    let data = saved(&new.database, &new.settings, &new_key);
    assert_complete(&data, ["Post", "Bank"]);
    (new, _) = open(&data).unwrap();
    rename(&mut old.database, BANK, "Savings", time(20));
    (old, _) = open(&saved(&old.database, &old.settings, &old_key)).unwrap();

    for (local, remote, key) in [(&new, &old, &new_key), (&old, &new, &old_key)] {
        let [ours, theirs] = [local, remote].map(|file| FileSettings {
            settings: &file.settings,
            meta: &file.database.meta,
        });
        let settings = merge_settings(ours, theirs).unwrap().settings;
        let merged = merge(&local.database, &remote.database).unwrap().database;
        let data = saved(&merged, &settings, key);
        assert_complete(&data, ["Post", "Savings"]);
        // The next merge with either side has nothing to add.
        let again = open(&data).unwrap().0.database;
        for side in [local, remote] {
            let next = merge(&again, &side.database).unwrap();
            assert!(next.local.objects.is_empty());
        }
    }
}
