//! What happens to a file that somebody opens: everything that is shown is
//! computed, something is changed, it is saved and opened again.

use keemesh_core::{
    Error,
    crypto::NoControl,
    edit, file, icon,
    kdbx::{
        Confirmed, Limits, LockedFile, Payload, Settings, Threshold, TransformedKey, UnlockedFile,
    },
    model::{Database, EntryVersion, Group, Time, Times, Unknown, Uuid, Value},
    refs,
    search::{self, Query},
    secret::SecretBytes,
    totp::{self, SetupProblem},
    xml::{self as product, Remarks},
};

use crate::{
    example::{as_saved, at},
    forge,
    inventory::{self, Facts},
    maker::Maker,
    objects::DEEPEST,
    parts::Case,
    rules,
    support::PASSWORD,
    xml::{self, Node},
};

/// The limits of the program, except that a key derivation must be cheap:
/// other tests try the expensive ones.
pub(crate) const LIMITS: Limits = Limits {
    argon2_memory: Threshold {
        confirm_from: 4 << 20,
        maximum: 1 << 30,
    },
    argon2_iterations: Threshold {
        confirm_from: 8,
        maximum: 1 << 20,
    },
    argon2_work: Threshold {
        confirm_from: 32 << 20,
        maximum: u64::MAX,
    },
    aes_kdf_rounds: Threshold {
        confirm_from: 100_000,
        maximum: 1 << 40,
    },
    ..Limits::DESKTOP
};

/// Opens a file, uses and changes it, and returns the code of the error, or
/// `opened`. Panics if a rule is broken.
pub(crate) fn go(case: &Case, dice: &mut Maker) -> &'static str {
    let (file, key) = match open(case) {
        Ok(opened) => opened,
        Err(error) => return error.code(),
    };
    let (database, remarks) = match product::read(&file.payload, &LIMITS) {
        Ok(read) => read,
        Err(error) => return error.code(),
    };
    // Nobody can say who has written this header, so it is not taken over.
    if !file.settings.is_header_proven() {
        let error = file::save(&database, &file.settings, &key, &LIMITS).err();
        assert_eq!(error, Some(Error::HeaderNotProven));
        return "opened, header not proven";
    }
    // The first save brings the document into the form of this program.
    let Some(saved) = save(&database, &file.settings, &key) else {
        return "opened, too large to save";
    };
    let again = reopen(&saved, &key);
    assert_nothing_lost(&inventory::of(&file), &inventory::of(&again), &remarks);
    if case.is_forged {
        assert_same_header_fields(&case.data, &saved);
    }
    let (mut database, _) = product::read(&with_high_numbers(again.payload), &LIMITS).unwrap();
    use_everything(&database, dice);
    change(&mut database, dice);
    if let Some(saved) = save(&database, &again.settings, &key) {
        let last = reopen(&saved, &key);
        assert_same_after_saving(&database, &last, &key);
    }
    "opened"
}

fn open(case: &Case) -> Result<(UnlockedFile, TransformedKey), Error> {
    let locked = LockedFile::read(&case.data, &LIMITS)?;
    locked.unlock(&case.key.composite(), &Confirmed::nothing(), &NoControl)
}

/// A document whose numbers in unknown content that lead nowhere are so high
/// that no new attachment gets one of them.
///
/// Such a number says nothing, and the writer gives it up for another one if
/// an attachment takes it. The database in memory would still have the old one
/// then, and could not be compared with the file.
fn with_high_numbers(mut payload: Payload) -> Payload {
    const START: &str = " Ref=\"";
    let count = u64::try_from(payload.attachments.len()).unwrap();
    let text = String::from_utf8(payload.xml.expose().to_vec()).unwrap();
    let mut parts = text.split(START);
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        out.push_str(START);
        let number = part
            .split('"')
            .next()
            .and_then(|number| number.parse().ok());
        match number.filter(|number: &u64| (count..HIGH).contains(number)) {
            Some(number) => {
                out.push_str(&(number + HIGH).to_string());
                out.push_str(&part[part.find('"').unwrap()..]);
            }
            None => out.push_str(part),
        }
    }
    payload.xml = SecretBytes::from(out.into_bytes());
    payload
}

/// More than any file has attachments.
const HIGH: u64 = 1 << 40;

/// Saves a database, or nothing if a limit forbids it. Everything else has to
/// succeed: the user could not keep the changes.
fn save(database: &Database, settings: &Settings, key: &TransformedKey) -> Option<Vec<u8>> {
    match file::save(database, settings, key, &LIMITS) {
        Ok(data) => Some(data),
        Err(Error::LimitExceeded { .. }) => None,
        Err(error) => panic!("it cannot be saved: {error}"),
    }
}

fn reopen(data: &[u8], key: &TransformedKey) -> UnlockedFile {
    let locked = LockedFile::read(data, &LIMITS).unwrap();
    locked.open(key).unwrap()
}

fn assert_nothing_lost(before: &Facts, after: &Facts, remarks: &Remarks) {
    let lost = inventory::lost(before, after);
    assert!(
        lost.is_empty() || inventory::is_announced(remarks),
        "lost: {lost:#?}, {remarks:?}"
    );
}

/// The file has the database that was saved.
///
/// An earlier version of a damaged document can have a history of its own,
/// which is unknown content there. If it becomes the current version again,
/// the entry has two histories in the file. Every program reads them as one.
/// Another database is the right one then, but it has the same content.
fn assert_same_after_saving(database: &Database, file: &UnlockedFile, key: &TransformedKey) {
    let (saved, _) = product::read(&file.payload, &LIMITS).unwrap();
    let mut expected = as_saved(database);
    drop_what_has_no_place(&mut expected, &saved);
    if saved == expected {
        return;
    }
    let document = xml::parse(file.payload.xml.expose());
    assert!(
        has_two_histories(&document),
        "another database after saving"
    );
    let again = save(&saved, &file.settings, key).unwrap();
    let (before, after) = (inventory::of(file), inventory::of(&reopen(&again, key)));
    let (lost, new) = (
        inventory::lost(&before, &after),
        inventory::lost(&after, &before),
    );
    assert!(
        lost.is_empty() && new.is_empty(),
        "lost: {lost:#?}, new: {new:#?}"
    );
}

/// Whether an entry, not an earlier version of one, has two histories.
fn has_two_histories(node: &Node) -> bool {
    node.children.iter().any(|child| {
        let histories = child.children.iter().filter(|part| part.name == "History");
        let is_entry = node.name == "Group" && child.name == "Entry";
        is_entry && histories.count() > 1 || has_two_histories(child)
    })
}

/// Brings a database into the form of the file where a value is not there. An
/// unknown attribute of such a value has no place in the file; the database in
/// memory still has it, for a new value. Everything else has to be the same.
///
/// * A change can remove the reference to an icon, or set the one of zeros,
///   which means the same.
/// * A version that is restored gets the times of the entry, which can have
///   fewer of them.
fn drop_what_has_no_place(expected: &mut Database, saved: &Database) {
    let mut open = vec![(&mut expected.root, &saved.root)];
    while let Some((group, saved)) = open.pop() {
        let theirs = (&saved.custom_icon, &saved.unknown);
        without_icon(&mut group.custom_icon, &mut group.unknown, theirs);
        for (entry, saved) in group.entries.iter_mut().zip(&saved.entries) {
            let earlier = entry.history.iter_mut().flat_map(|all| &mut all.versions);
            let versions = [&mut entry.current].into_iter().chain(earlier);
            let saved = [&saved.current].into_iter().chain(saved.earlier_versions());
            for (version, saved) in versions.zip(saved) {
                let theirs = (&saved.custom_icon, &saved.unknown);
                without_icon(&mut version.custom_icon, &mut version.unknown, theirs);
                if let (Some(times), Some(saved)) = (&mut version.times, &saved.times)
                    && is_a_time_missing(times)
                {
                    drop_attributes(&mut times.unknown, &saved.unknown);
                }
            }
        }
        open.extend(group.groups.iter_mut().zip(&saved.groups));
    }
}

fn without_icon(icon: &mut Value<Uuid>, unknown: &mut Unknown, saved: (&Value<Uuid>, &Unknown)) {
    let is_none = icon.is_absent() || icon.get().is_some_and(|icon| icon.is_zero());
    if is_none && saved.0.is_absent() {
        *icon = Value::Absent;
        drop_attributes(unknown, saved.1);
    }
}

fn is_a_time_missing(times: &Times) -> bool {
    let all = [
        &times.created,
        &times.last_modified,
        &times.last_accessed,
        &times.expiry,
        &times.location_changed,
    ];
    all.into_iter().any(Value::is_absent)
        || times.expires.is_absent()
        || times.usage_count.is_absent()
}

/// Takes what is saved if only attributes are missing there.
fn drop_attributes(unknown: &mut Unknown, saved: &Unknown) {
    let (before, after) = (count(unknown), count(saved));
    if before.0 == after.0 && before.1 > after.1 {
        *unknown = saved.clone();
    }
}

/// How many unknown elements and attributes there are. Only the debug output
/// tells it.
fn count(unknown: &Unknown) -> (usize, usize) {
    let text = format!("{unknown:?}");
    let mut numbers = text
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok());
    (numbers.next().unwrap(), numbers.next().unwrap())
}

/// Unknown fields of both headers are still there, in their order.
fn assert_same_header_fields(before: &[u8], after: &[u8]) {
    let old = forge::read_header(before);
    if old.major != 4 {
        return;
    }
    let (old, new) = (forge::read(before, PASSWORD), forge::read(after, PASSWORD));
    let unknown = |fields: &[forge::Field], known: &[u8]| {
        let fields = fields.iter().filter(|(id, _)| !known.contains(id));
        fields.cloned().collect::<Vec<_>>()
    };
    // New in every file, or in another order.
    let outer = [4, 7, 11];
    assert_eq!(unknown(&old.outer, &outer), unknown(&new.outer, &outer));
    let inner = [1, 2, 3];
    assert_eq!(unknown(&old.inner, &inner), unknown(&new.inner, &inner));
}

/// Everything that the program computes from a database to show it.
fn use_everything(database: &Database, dice: &mut Maker) {
    let times = [0, 59, i64::MAX, i64::MIN, -1, 63_900_000_000].map(Time::from_seconds);
    for entry in database.entries().take(200) {
        for version in entry.versions().take(20) {
            for stored in totp::stored(version).unwrap() {
                let Ok(setup) = stored.setup else { continue };
                for time in times {
                    drop(setup.codes(time));
                }
                assert_same_codes(&setup, version);
            }
        }
        for field in entry.current.fields.iter().take(50) {
            let text = field.value.expose();
            if refs::has_references(text) {
                let resolved = refs::resolve_field(database, entry, field.name.expose());
                let resolved = resolved.unwrap();
                assert!(resolved.text.expose().len() <= refs::MAX_LENGTH.max(text.len()));
            }
        }
        let address = entry.current.text("URL");
        if dice.once_in(5) {
            search::by_address(database, address).unwrap();
        }
    }
    for query in ["example", "-a \"b c", "\u{e4}"] {
        search::search(database, &Query::parse(query).unwrap(), &[]).unwrap();
    }
    search::expired(database, at(0)).unwrap();
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    for image in icons.filter_map(|icon| icon.data.known()).take(20) {
        drop(icon::Picture::decode(image.expose()));
    }
    drop(edit::icon_uses(database));
}

/// However a setup is written, every form of it gives the same codes: as an
/// address, in the entry it comes from, and in a new one. Only an address for
/// codes with a counter stays as it is.
fn assert_same_codes(setup: &totp::Setup, version: &EntryVersion) {
    let address = setup.to_address().unwrap();
    let again = totp::Setup::from_address(address.expose()).unwrap();
    assert!(again.gives_same_codes_as(setup), "another address");
    let is_counter = |stored: &totp::Stored| stored.setup == Err(SetupProblem::CounterBased);
    for mut target in [version.clone(), EntryVersion::with_uuid(version.uuid)] {
        let before = target.clone();
        let is_occupied = totp::stored(&target).unwrap().iter().any(is_counter);
        match totp::store(&mut target, setup) {
            Err(Error::OneTimeCode(SetupProblem::CounterBased)) if is_occupied => {
                assert_eq!(target, before);
                continue;
            }
            result => result.unwrap(),
        }
        if is_occupied {
            assert_eq!(target.text("otp"), before.text("otp"));
        }
        let stored = totp::stored(&target).unwrap();
        for stored in stored.into_iter().filter(|stored| !is_counter(stored)) {
            let again = stored.setup.unwrap();
            assert!(again.gives_same_codes_as(setup), "{:?}", stored.storage);
        }
    }
}

fn depth(group: &Group) -> usize {
    1 + group.groups.iter().map(depth).max().unwrap_or_default()
}

/// Whether something has changed at the end of the calendar. No change can be
/// later than that.
fn has_last_time(database: &Database) -> bool {
    let groups = database.groups().filter_map(|group| group.times.as_ref());
    let entries = database.entries().flat_map(|entry| entry.versions());
    let times = groups.chain(entries.filter_map(|version| version.times.as_ref()));
    let times = times.flat_map(|times| [&times.last_modified, &times.location_changed]);
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut times = times.chain(icons.map(|icon| &icon.last_modified));
    times.any(|time| time.get().is_some_and(|time| time.calendar().year > 9998))
}

/// Whether the rules for changes can be checked. They look for objects by
/// their identifiers, which a damaged document can have twice, they know only
/// trees that are as deep as this program makes them, and they need a time
/// that is later than the last one.
fn is_regular(database: &Database) -> bool {
    if depth(&database.root) > DEEPEST || has_last_time(database) {
        return false;
    }
    let mut all: Vec<_> = database.groups().map(|group| Some(group.uuid)).collect();
    all.extend(database.entries().map(|entry| Some(entry.uuid())));
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    all.extend(icons.map(|icon| icon.uuid));
    let records = database.deleted_objects.iter().flat_map(|all| &all.objects);
    let mut records: Vec<_> = records.map(|record| record.uuid).collect();
    let (count, count_of_records) = (all.len(), records.len());
    all.sort();
    all.dedup();
    records.sort();
    records.dedup();
    all.len() == count && !all.contains(&None) && records.len() == count_of_records
}

fn change(database: &mut Database, dice: &mut Maker) {
    for number in 0..dice.below(6) {
        let is_regular = is_regular(database);
        let before = is_regular.then(|| database.clone());
        let now = at(i64::try_from(number).unwrap() * 10);
        let step = dice.step(database, now);
        match &step.result {
            Ok(_) | Err(Error::LimitExceeded { .. } | Error::Edit(_)) => {}
            Err(error) => panic!("{}: {error}", step.name),
        }
        if let Some(before) = before {
            rules::check(&before, database, &step, now);
        }
    }
}
