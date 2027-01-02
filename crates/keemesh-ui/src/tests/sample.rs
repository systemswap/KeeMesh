//! Databases with invented content.

use std::path::Path;

use keemesh_core::{
    Result,
    crypto::NoControl,
    edit::{self, GroupProperties},
    kdbx::{Attachment, Confirmed},
    model::{Database, EntryVersion, Time, Uuid, Value, field_name},
    secret::{SecretBytes, SecretText, SharedText},
    totp::{self, Setup},
};
use keemesh_service::{CreateJob, Credentials, Session};

use super::pictograms::{self, Pictogram};

/// The master password of every database here.
pub(super) const PASSWORD: &str = "an invented password";

const DAY: i64 = 24 * 60 * 60;

fn credentials() -> Credentials {
    Credentials {
        password: Some(SecretText::from(PASSWORD.to_owned())),
        key_file: None,
    }
}

fn text(text: &str) -> SharedText {
    SharedText::copy_of(text).unwrap()
}

/// Writes a database into a new file.
pub(super) fn create(
    path: &Path,
    name: &str,
    fill: impl FnOnce(&mut Database, Time) -> Result<()>,
) {
    let job = CreateJob {
        path: path.to_owned(),
        name: name.to_owned(),
        credentials: credentials(),
    };
    let mut session = Session::new(path.to_owned());
    session.unlocked(job.run(&NoControl).unwrap());
    session.change(fill).unwrap();
    if let Some(job) = session.save_job().unwrap() {
        let saved = job.run().unwrap();
        session.saved(saved);
    }
    session.lock().unwrap();
}

/// Replaces a file by another valid database, as another program would.
pub(super) fn create_other(path: &Path) {
    let beside = path.with_extension("other");
    create(&beside, "Another", |_, _| Ok(()));
    std::fs::rename(beside, path).unwrap();
}

/// Adds an entry to a file, as another program would.
pub(super) fn add_outside(path: &Path, title: &str) {
    change_outside(path, |database, now| {
        let group = database.root.uuid;
        entry(database, group, &usual(title, "", "", 0), now, |_| Ok(()))
    });
}

/// Changes a file, as another program would.
pub(super) fn change_outside<T>(
    path: &Path,
    change: impl FnOnce(&mut Database, Time) -> Result<T>,
) {
    let mut session = open(path);
    session.change(change).unwrap();
    // KeeMesh can have saved in between. Then this one merges first, and nothing of it is in
    // the file before the next attempt.
    while !session.is_saved() {
        let saved = session.save_job().unwrap().unwrap().run().unwrap();
        session.saved(saved);
    }
}

/// Reads a file from the disk, as another program would.
pub(super) fn read<T>(path: &Path, look: impl FnOnce(&Database) -> T) -> T {
    look(open(path).database().unwrap())
}

fn open(path: &Path) -> Session {
    let mut session = Session::new(path.to_owned());
    let job = session.unlock_job(credentials(), Confirmed::nothing());
    session.unlocked(job.run(&NoControl).unwrap());
    session
}

/// The titles of the entries in the topmost group.
pub(super) fn titles(database: &Database) -> Vec<String> {
    let entries = database.root.entries.iter();
    entries
        .map(|entry| entry.current.title().to_owned())
        .collect()
}

pub(super) fn titles_in(path: &Path) -> Vec<String> {
    read(path, titles)
}

pub(super) fn group(
    database: &mut Database,
    parent: Uuid,
    name: &str,
    icon: u32,
    now: Time,
) -> Result<Uuid> {
    let properties = GroupProperties {
        name: text(name),
        icon,
        ..GroupProperties::default()
    };
    edit::add_group(database, parent, &properties, now)
}

/// The usual fields of an entry and its built-in icon.
pub(super) struct Usual<'a> {
    pub(super) title: &'a str,
    pub(super) user: &'a str,
    pub(super) address: &'a str,
    pub(super) icon: u32,
}

pub(super) fn entry(
    database: &mut Database,
    parent: Uuid,
    usual: &Usual<'_>,
    now: Time,
    change: impl FnOnce(&mut EntryVersion) -> Result<()>,
) -> Result<Uuid> {
    let mut version = edit::new_entry(database)?;
    version.set_field(field_name::TITLE, text(usual.title), false);
    version.set_field(field_name::USER_NAME, text(usual.user), false);
    version.set_field(field_name::URL, text(usual.address), false);
    version.set_field(field_name::PASSWORD, text("Kv7-invented-Rw2"), true);
    version.icon = Value::Known(usual.icon);
    change(&mut version)?;
    edit::add_entry(database, parent, version, now)
}

pub(super) fn usual<'a>(title: &'a str, user: &'a str, address: &'a str, icon: u32) -> Usual<'a> {
    Usual {
        title,
        user,
        address,
        icon,
    }
}

/// A database as a family could have it, with something of everything.
pub(super) fn family(path: &Path, is_german: bool) {
    let say =
        |english: &'static str, german: &'static str| if is_german { german } else { english };
    create(path, say("Family", "Familie"), |database, now| {
        let before = |days: i64| Time::from_seconds(now.seconds() - days * DAY);
        let nothing = |_: &mut EntryVersion| Ok(());
        let root = database.root.uuid;
        let icons = icons(database, say, before(300))?;
        let home = group(database, root, say("Home", "Zuhause"), 60, now)?;
        let money = group(database, root, say("Money", "Geld"), 66, now)?;
        let shops = group(database, root, say("Shopping", "Einkaufen"), 49, now)?;
        let school = group(database, root, say("School", "Schule"), 54, now)?;
        let library = group(database, school, say("Library", "Bücherei"), 54, now)?;

        let wireless = usual(
            say("Wireless at home", "WLAN zuhause"),
            "Example-Net",
            "",
            12,
        );
        entry(database, home, &wireless, before(40), nothing)?;
        let heating = usual(
            say("Heating", "Heizung"),
            "owner",
            "http://heating.example",
            61,
        );
        entry(database, home, &heating, before(200), nothing)?;
        bank(database, money, icons.bank, say, now)?;
        let card = usual(say("Credit card", "Kreditkarte"), "", "", 66);
        entry(database, money, &card, before(12), |version| {
            let times = version.times.get_or_insert_default();
            times.expires = Value::Known(true);
            times.expiry = Value::Known(before(3));
            Ok(())
        })?;
        let tax = usual(
            say("Tax office", "Finanzamt"),
            say("somebody", "jemand"),
            "https://tax.example",
            37,
        );
        entry(database, money, &tax, before(3), nothing)?;

        let mail = "family@mail.example";
        for (parent, title, address, icon, days) in [
            (
                home,
                say("Doorbell", "Türklingel"),
                "https://bell.example",
                3,
                120,
            ),
            (
                home,
                say("Television", "Fernseher"),
                "https://tv.example",
                42,
                15,
            ),
            (
                school,
                say("Timetable", "Stundenplan"),
                "https://school.example/plan",
                23,
                30,
            ),
            (
                school,
                say("School meals", "Schulessen"),
                "https://meals.example",
                1,
                18,
            ),
            (
                library,
                say("Reader's account", "Leserkonto"),
                "https://library.example",
                54,
                75,
            ),
            (
                shops,
                say("Book shop", "Buchladen"),
                "https://books.example",
                54,
                25,
            ),
            (
                shops,
                say("Train tickets", "Fahrkarten"),
                "https://trains.example",
                1,
                8,
            ),
            (
                shops,
                say("Garden centre", "Gärtnerei"),
                "https://garden.example/account",
                1,
                60,
            ),
        ] {
            let usual = usual(title, mail, address, icon);
            entry(database, parent, &usual, before(days), |version| {
                if parent == library {
                    version.custom_icon = Value::Known(icons.library);
                }
                if address.contains("garden") {
                    version.custom_icon = Value::Known(icons.garden);
                }
                Ok(())
            })?;
        }
        let letters = usual(say("Mail", "E-Mail"), mail, "https://mail.example", 19);
        entry(database, root, &letters, before(1), nothing)?;
        let old = usual(
            say("Old forum", "Altes Forum"),
            say("somebody", "jemand"),
            "https://forum.example",
            5,
        );
        let old = entry(database, root, &old, before(500), nothing)?;
        let _ = edit::delete(database, old, say("Recycle bin", "Papierkorb"), now)?;
        Ok(())
    });
}

/// The icons of the family that something uses.
struct Icons {
    bank: Uuid,
    library: Uuid,
    garden: Uuid,
}

fn icons(
    database: &mut Database,
    say: impl Fn(&'static str, &'static str) -> &'static str,
    now: Time,
) -> Result<Icons> {
    let mut add = |name: &str, picture: &Pictogram| {
        edit::add_icon(database, picture.file().into(), name, now)
    };
    let icons = Icons {
        bank: add(say("Bank", "Bank"), &pictograms::COLUMNS)?,
        library: add(say("City library", "Stadtbücherei"), &pictograms::BOOK)?,
        garden: add(say("Garden centre", "Gärtnerei"), &pictograms::LEAF)?,
    };
    add(say("Railway", "Eisenbahn"), &pictograms::RAILS)?;
    add(say("Electricity", "Strom"), &pictograms::FLASH)?;
    add(say("Television", "Fernsehen"), &pictograms::SCREEN)?;
    add(say("Doctor", "Arztpraxis"), &pictograms::PLUS)?;
    add(say("Sports club", "Sportverein"), &pictograms::RING)?;
    // Another program can have stored something that is no picture.
    let broken = b"no picture".to_vec();
    edit::add_icon(
        database,
        broken.into(),
        say("Old picture", "Altes Bild"),
        now,
    )?;
    Ok(icons)
}

/// An entry with everything that an entry can have.
fn bank(
    database: &mut Database,
    group: Uuid,
    icon: Uuid,
    say: impl Fn(&'static str, &'static str) -> &'static str,
    now: Time,
) -> Result<()> {
    let before = |days: i64| Time::from_seconds(now.seconds() - days * DAY);
    let name = say("Example Bank", "Beispielbank");
    let usual = usual(name, "104 233 7", "https://bank.example/login", 37);
    let uuid = entry(database, group, &usual, before(400), |version| {
        version.set_field(
            say("Customer number", "Kundennummer"),
            text("104 233 7"),
            false,
        );
        version.set_field(say("Telephone code", "Telefon-PIN"), text("8306"), true);
        let note = say(
            "Branch at the market square.\nThe card is valid for five years.",
            "Filiale am Marktplatz.\nDie Karte gilt fünf Jahre.",
        );
        version.set_field(field_name::NOTES, text(note), false);
        version.tags = Some(text(say("bank;important", "Bank;wichtig")));
        version.custom_icon = Value::Known(icon);
        totp::store(version, &Setup::from_key("JBSWY3DPEHPK3PXP")?)?;
        let content = Attachment::new(SecretBytes::from(vec![b'x'; 48_300]), false);
        version.set_attachment(say("contract.pdf", "Vertrag.pdf"), content);
        Ok(())
    })?;
    for (days, password) in [(300, "Older-invented-1"), (90, "Kv7-invented-Rw2-now")] {
        let entry = database.entry(uuid).expect("it was just added");
        let mut version = entry.current.clone();
        version.set_field(field_name::PASSWORD, text(password), true);
        if days == 90 {
            version.set_field(field_name::USER_NAME, text("104 233 8"), false);
        }
        edit::change_entry(database, uuid, version, before(days))?;
    }
    Ok(())
}

/// A large database: `groups` groups with `entries` entries each.
pub(super) fn large(path: &Path, groups: usize, entries: usize) {
    create(path, "Large", |database, now| {
        let root = database.root.uuid;
        for number in 0..groups {
            let group = group(database, root, &format!("Group {number:03}"), 48, now)?;
            for place in 0..entries {
                let title = format!("Entry {number:03}-{place:04}");
                let address = format!("https://{number}-{place}.example");
                let usual = usual(&title, "somebody", &address, 1);
                entry(database, group, &usual, now, |_| Ok(()))?;
            }
        }
        Ok(())
    });
}
