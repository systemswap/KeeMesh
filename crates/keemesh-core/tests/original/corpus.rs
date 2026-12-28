//! Every file of the corpus that the original can open: what this program
//! reads is what the original exports, and what this program writes is
//! opened by the original with the same content (TEST-04).

use std::collections::BTreeSet;

use keemesh_core::{
    crypto::Cipher,
    file,
    kdbx::{Limits, LockedFile},
};

use crate::{
    compare,
    judge::{As, Judge, Rule, document, exported, take_settings_changed},
    samples::{CORPUS, Opened, folder},
    tool::{Original, Span, each},
    xml::Node,
};

/// The rules that these files need. Everything else is as we have it.
const RULES: [Rule; 7] = [
    Rule::Generator,
    Rule::Default,
    Rule::LeftOut,
    Rule::Protection,
    Rule::Order,
    Rule::Tags,
    Rule::AttachmentMark,
];

/// The original knows Twofish only through a plugin.
pub(crate) fn that_the_original_opens() -> Vec<&'static Opened> {
    let all = CORPUS.iter();
    all.filter(|opened| opened.file.settings.cipher != Cipher::Twofish)
        .collect()
}

/// The file after it went through the data model.
pub(crate) fn saved(opened: &Opened) -> Vec<u8> {
    let locked = LockedFile::read(&opened.sample.data, &Limits::DESKTOP).unwrap();
    let file = file::open(&locked, &opened.transformed, &Limits::DESKTOP).unwrap();
    let (database, settings) = (&file.database, &file.settings);
    file::save(database, settings, &opened.transformed, &Limits::DESKTOP).unwrap()
}

#[test]
fn every_file_is_read_and_written_as_the_original_does() {
    let Some(original) = Original::find() else {
        return;
    };
    let files = that_the_original_opens();
    assert!(files.len() > 35);
    let judged = each(&files, |opened| {
        let (name, key) = (&opened.sample.name, &opened.sample.key);
        let export = |data: &[u8]| {
            let made = original.export(data, key);
            made.unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        let saved = saved(opened);
        let (before, after) = (export(&opened.sample.data), export(&saved));

        // What we read, as we write it, against what the original reads.
        let mut judge = Judge::default();
        let ours = document(&saved, key);
        let theirs = exported(&before.data);
        judge.compare(name, &ours, (As::Export, &theirs), before.span);

        // What the original reads in our file against what it reads in the
        // one from before.
        let mut after = exported(&after.data);
        if ours
            .child("Meta")
            .unwrap()
            .child("SettingsChanged")
            .is_none()
        {
            without_settings_changed(&mut after);
            take_settings_changed(&mut after, &theirs);
        }
        compare::assert_same(name, &theirs, &after);
        judge.used
    });
    let used: BTreeSet<Rule> = judged.into_iter().flatten().collect();
    assert_eq!(used, BTreeSet::from(RULES));
}

fn without_settings_changed(tree: &mut Node) {
    tree.visit_mut(&mut |node| {
        node.children
            .retain(|child| child.name != "SettingsChanged")
    });
}

/// Files that the original has written, with what it exports from them. This
/// needs no tool.
#[test]
fn the_files_of_the_original_have_the_content_that_it_exports() {
    let files = CORPUS.iter();
    let files: Vec<_> = files
        .filter(|opened| opened.sample.is_from_the_original())
        .collect();
    assert_eq!(files.len(), 10);
    for opened in files {
        let name = &opened.sample.name;
        let export = folder().join("exports").join(name).with_extension("xml");
        let theirs = exported(&std::fs::read(export).unwrap());
        let mut ours = document(&opened.sample.data, &opened.sample.key);
        let is_missing = take_settings_changed(&mut ours, &theirs);
        assert_eq!(is_missing, name.contains("kdbx31"));
        let mut judge = Judge::default();
        judge.compare(name, &ours, (As::Export, &theirs), Span::never());
        // It has written both. Nothing else may be different.
        let marks = BTreeSet::from([Rule::AttachmentMark]);
        assert!(judge.used.is_subset(&marks), "{name}: {:?}", judge.used);
    }
}
