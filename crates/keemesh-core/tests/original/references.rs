//! Field references: both programs find the same value (KDBX-16).

use std::collections::BTreeMap;

use keemesh_core::{
    model::{Database, Entry, Group, Inheritable, Time, Times, Uuid},
    refs::resolve_field,
};

use crate::{
    example::{database, file},
    support::default_key,
    tool::Original,
};

/// References to the entries of [`targets`]: every field, every way to
/// write one, and what is no reference. Only a reference to a password is
/// missing: the original asks the user before it shows one.
const CASES: &[&str] = &[
    // How the target is found.
    "{REF:U@T:Target One}",
    "{ref:u@t:target one}",
    "{REF:U@T:arget}",
    "{REF:U@T:One Target}",
    "{REF:U@T:Target -One}",
    "{REF:U@T:-Target}",
    "{REF:U@T:\"get One\"}",
    "{REF:U@T:\"One Target\"}",
    "{REF:U@T:Target One }",
    "{REF:U@T:Dup}",
    "{REF:U@T:Expired}",
    "{REF:U@T:Offgroup}",
    "{REF:U@T:Accent}",
    "{REF:U@T:Äccent}",
    "{REF:U@T:strasse}",
    "{REF:U@T:Straße}",
    "{REF:U@T:nothing here}",
    "{REF:U@T:oldtitle}",
    "{REF:U@T:groupname}",
    "{REF:U@T:tagone}",
    // Every field, wanted and searched.
    "{REF:T@U:user-one}",
    "{REF:A@T:Target One}",
    "{REF:N@T:Target One}",
    "{REF:I@T:Target One}",
    "{REF:U@P:pw-one}",
    "{REF:U@A:example.org}",
    "{REF:U@N:note of one}",
    "{REF:T@I:00112233445566778899AABBCCDDEEFF}",
    "{REF:T@I:00112233445566778899aabbccddeeff}",
    "{REF:T@I:0011223344}",
    "{REF:T@I:8899AABB}",
    "{REF:T@I:00112233-4455-6677-8899-AABBCCDDEEFF}",
    "{REF:T@O:plainvalue}",
    "{REF:T@O:hiddenvalue}",
    "{REF:T@O:PlainName}",
    // No reference.
    "{REF:O@T:Target One}",
    "{REF:X@T:Target One}",
    "{REF:U@X:Target One}",
    "{REF:U@T:}",
    "{REF:U@T}",
    "{REF:U:Target}",
    "{REF:U@T:Target One",
    "{REF: U@T:Target One}",
    "{REF:U @T:Target One}",
    "{REF:UU@T:Target One}",
    // Several, and one in another.
    "a{REF:U@T:Target One}b{REF:U@T:Dup}c",
    "{REF:U@N:x{REF:U@T:Dup}}",
    "{REF:N@T:Chain8}",
];

/// Where the programs differ on purpose: the reference, what this program
/// shows, what the original shows.
const DIFFERENT: &[(&str, &str, &str)] = &[
    // White space says nothing about the target. The original takes the first
    // entry of all.
    ("{REF:U@T: }", "[{REF:U@T: }]", "[user-one]"),
    // This program goes ten levels deep and shows where it stops.
    (
        "{REF:N@T:Chain1.}",
        "[<1 <2 <3 <4 <5 <6 <7 <8 <9 <10 {REF:N@T:Chain11.}>>>>>>>>>>]",
        "[<1 <2 <3 <4 <5 <6 <7 <8 <9 <10 <11 >>>>>>>>>>>]",
    ),
    // This program shows a loop. The original shows nothing at all.
    ("{REF:N@T:Loop}", "[<{REF:N@T:Loop}>]", "[]"),
];

fn entry(title: &str, user_name: &str) -> Entry {
    let mut entry = Entry::new().unwrap();
    for (name, value) in [("Title", title), ("UserName", user_name), ("Password", "")] {
        entry
            .current
            .set_field(name, value.into(), name == "Password");
    }
    entry
}

fn group(name: &str, entries: Vec<Entry>) -> Group {
    let mut group = Group::new(name).unwrap();
    group.entries = entries;
    group
}

/// The entries that the references are looking for.
fn targets() -> Database {
    let mut target = entry("Target One", "user-one");
    let version = &mut target.current;
    version.uuid = Uuid::from_bytes(0x0011_2233_4455_6677_8899_AABB_CCDD_EEFF_u128.to_be_bytes());
    for (name, value, is_protected) in [
        ("Password", "pw-one", true),
        ("URL", "https://example.org", false),
        ("Notes", "note of one", false),
        ("PlainName", "plainvalue", false),
        ("Hid", "hiddenvalue", true),
    ] {
        version.set_field(name, value.into(), is_protected);
    }
    version.tags = Some("tagone".into());

    let mut changed = entry("Now", "now");
    let earlier = entry("oldtitle", "olduser").current;
    changed.history = Some(keemesh_core::model::History {
        versions: vec![earlier],
        ..Default::default()
    });
    let mut expired = entry("Expired", "expired-user");
    expired.current.times = Some(Times {
        expires: true.into(),
        expiry: Time::from_unix(1_000_000_000).unwrap().into(),
        ..Times::default()
    });
    let mut off = group("off", vec![entry("Offgroup", "off-user")]);
    off.searching_enabled = Inheritable::No.into();
    let chain = (1..=15).map(|number| {
        let mut entry = entry(&format!("Chain{number}."), "");
        let notes = format!("<{number} {{REF:N@T:Chain{}.}}>", number + 1);
        entry.current.set_field("Notes", notes.into(), false);
        entry
    });

    let mut database = database();
    let mut endless = entry("Loop", "");
    let notes = "<{REF:N@T:Loop}>".into();
    endless.current.set_field("Notes", notes, false);
    database.root.entries = vec![target, entry("Dup", "dup-in-root"), changed, endless];
    database.root.groups = vec![
        group(
            "groupname",
            vec![
                entry("Dup", "dup-in-group"),
                expired,
                entry("Straße", "street"),
                entry("Accént", "acc"),
            ],
        ),
        off,
        group("chain", chain.collect()),
    ];
    database
}

/// The values of a field with all references resolved.
fn ask(original: &Original, database: &Database, field: &str, which: &str) -> String {
    let field = format!("-Field:{field}");
    let arguments = [field.as_str(), which, "-Spr"];
    let key = default_key();
    let asked = original.ask(&file(database), &key, "GetEntryString", &arguments);
    asked.unwrap().0
}

#[test]
fn both_programs_resolve_references_in_the_same_way() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut database = targets();
    let cases = CASES.iter().copied();
    let cases = cases.chain(DIFFERENT.iter().map(|(case, ..)| *case));
    let questions = cases.clone().enumerate().map(|(number, case)| {
        let mut question = entry(&format!("Q{number}"), "");
        let text = format!("{number}:[{case}]");
        question.current.set_field("Notes", text.into(), false);
        question
    });
    let questions: Vec<Entry> = questions.collect();
    database
        .root
        .groups
        .push(group("questions", questions.clone()));

    let said = ask(&original, &database, "Notes", "-refx-All");
    let theirs: BTreeMap<&str, &str> = said
        .lines()
        .filter_map(|line| line.split_once(':'))
        .collect();

    let mut found = Vec::new();
    let mut resolved = 0;
    for (number, (question, case)) in questions.iter().zip(cases).enumerate() {
        let ours = resolve_field(&database, question, "Notes").unwrap();
        let ours = ours.text.expose().split_once(':').unwrap().1.to_owned();
        let theirs = theirs[number.to_string().as_str()];
        resolved += usize::from(theirs != format!("[{case}]"));
        if ours != theirs {
            found.push((case, ours, theirs));
        }
    }
    let found: Vec<_> = found
        .iter()
        .map(|(case, ours, theirs)| (*case, ours.as_str(), *theirs))
        .collect();
    assert_eq!(found, DIFFERENT);
    assert_eq!(resolved, 33);
}
