//! The configuration as a JSON document.
//!
//! Every field is read on its own. One that is missing or makes no sense gets
//! its default and takes nothing else with it. When writing, the document that
//! was read is the base: what this version does not know stays, and a value
//! that it did not understand stays as long as the user does not change it.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use keemesh_core::{
    generator::{self, CharacterGroup},
    model::Uuid,
};
use serde_json::{Map, Value};

use super::{
    Config, DayText, Language, Layout, Notes, Registered, RescueCopy, Settings, Theme, Window,
    moved::{FORMER_FILES, take_former_object},
    target_document,
};

/// The version of the document that this program writes. It grows when an
/// older program would misunderstand the document, not for a new field.
pub(super) const SCHEMA: u64 = 1;

const SCHEMA_FIELD: &str = "schema";
/// The field with the list of the databases.
pub(super) const DATABASES: &str = "databases";
/// The field of a database with the states that were rescued.
pub(super) const RESCUED: &str = "rescued";
/// The field of a database with the messages that the user has not confirmed yet.
pub(super) const MESSAGES: &str = "messages";

/// A JSON object.
pub(crate) type Object = Map<String, Value>;

/// The version of a document, or `None` if it is not a configuration.
pub(super) fn schema(document: &Object) -> Option<u64> {
    document
        .get(SCHEMA_FIELD)?
        .as_u64()
        .filter(|schema| *schema > 0)
}

/// How a value of the configuration looks in the document.
pub(crate) trait Field: PartialEq + Sized {
    /// `None` if the value makes no sense.
    fn read(value: &Value) -> Option<Self>;
    fn write(&self) -> Value;
}

/// The value of a field, or the default.
pub(super) fn get<T: Field>(object: &Object, name: &str, default: T) -> T {
    object.get(name).and_then(T::read).unwrap_or(default)
}

/// Sets a field, unless the document already means this value.
pub(super) fn set<T: Field>(object: &mut Object, name: &str, value: &T, default: T) {
    let is_there = object
        .get(name)
        .is_some_and(|found| T::read(found).unwrap_or(default) == *value);
    if !is_there {
        object.insert(name.to_owned(), value.write());
    }
}

/// Changes the object in a field. If there is something else, an empty object
/// takes its place.
fn change_in(object: &mut Object, name: &str, change: impl FnOnce(&mut Object)) {
    let mut inner = match object.remove(name) {
        Some(Value::Object(inner)) => inner,
        _ => Object::new(),
    };
    change(&mut inner);
    object.insert(name.to_owned(), Value::Object(inner));
}

/// The object in a field, or an empty one.
fn object_in<'a>(object: &'a Object, name: &str) -> Cow<'a, Object> {
    let inner = object.get(name).and_then(Value::as_object);
    inner.map_or_else(Cow::default, Cow::Borrowed)
}

/// Reads the configuration from a document.
pub(super) fn read(document: &Object) -> Config {
    let mut config = Config {
        settings: read_settings(&object_in(document, "settings")),
        knows_first_note: get(document, "knows_first_note", false),
        first_day: get(document, "first_day", None),
        no_invitation_before: get(document, "no_invitation_before", None),
        window: read_window(&object_in(document, "window")),
        generator: read_generator(&object_in(document, "generator")),
        ..Config::default()
    };
    for database in databases(document).filter_map(Value::as_object) {
        let Some(path) = path_of(database) else {
            continue;
        };
        let is_known = config.databases.iter().any(|known| known.path == path);
        if is_known {
            continue;
        }
        let notes = read_notes(database);
        if notes != Notes::default() {
            config.notes.insert(path.clone(), notes);
        }
        let name = get(database, "name", String::new());
        config.databases.push(Registered {
            name: if name.is_empty() {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into()
            } else {
                name
            },
            key_file: get(database, "key_file", None),
            path,
        });
    }
    config
}

/// Brings a document up to date.
pub(super) fn write(document: &mut Object, config: &Config) {
    document.insert(SCHEMA_FIELD.to_owned(), SCHEMA.into());
    set(
        document,
        "knows_first_note",
        &config.knows_first_note,
        false,
    );
    set(document, "first_day", &config.first_day, None);
    let not_before = &config.no_invitation_before;
    set(document, "no_invitation_before", not_before, None);
    change_in(document, "settings", |object| {
        write_settings(object, &config.settings)
    });
    change_in(document, "window", |object| {
        write_window(object, &config.window)
    });
    change_in(document, "generator", |object| {
        write_generator(object, &config.generator)
    });

    let mut old: Vec<Value> = databases(document).cloned().collect();
    let mut take = |registered: &Registered| {
        let is_it = |value: &Value| {
            let database = value.as_object();
            database.and_then(path_of).as_ref() == Some(&registered.path)
        };
        let found = old.iter().position(is_it);
        found.map(|place| old.remove(place))
    };
    let found: Vec<_> = config.databases.iter().map(&mut take).collect();
    let mut new = Vec::new();
    for (registered, found) in config.databases.iter().zip(found) {
        let notes = config.notes.get(&registered.path);
        let found = found.or_else(|| take_former_object(&mut old, &registered.path, notes));
        let mut database = match found {
            Some(Value::Object(database)) => database,
            _ => Object::new(),
        };
        write_database(&mut database, registered, config);
        new.push(Value::Object(database));
    }
    // What could not be read as a database was not on the start page, so
    // nobody has removed it.
    let is_unknown = |value: &Value| value.as_object().and_then(path_of).is_none();
    new.extend(old.into_iter().filter(is_unknown));
    document.insert(DATABASES.to_owned(), Value::Array(new));
}

/// The document as this program writes it, however it was written before. Nothing that it
/// means to this program changes.
pub(super) fn as_written_here(mut document: Object) -> Object {
    let config = read(&document);
    write(&mut document, &config);
    document
}

/// What tells a database in the document from the others.
pub(super) fn key_of_database(database: &Value) -> Option<Value> {
    path_of(database.as_object()?).map(|path| path.write())
}

fn databases(document: &Object) -> impl Iterator<Item = &Value> {
    let list = document.get(DATABASES).and_then(Value::as_array);
    list.into_iter().flatten()
}

fn path_of(database: &Object) -> Option<PathBuf> {
    database.get("working_copy").and_then(PathBuf::read)
}

fn write_database(database: &mut Object, registered: &Registered, config: &Config) {
    let default = String::new;
    set(database, "name", &registered.name, default());
    set(database, "working_copy", &registered.path, PathBuf::new());
    set(database, "key_file", &registered.key_file, None);
    let notes = config.notes.get(&registered.path);
    let notes = notes.cloned().unwrap_or_default();
    set(database, "expanded_groups", &notes.expanded, None);
    set(database, RESCUED, &notes.rescued, Vec::new());
    set(database, MESSAGES, &notes.messages, Vec::new());
    set(database, "finding", &notes.finding, None);
    target_document::write(database, &notes.targets);
    set(database, "pending_since", &notes.pending_since, None);
    set(database, FORMER_FILES, &notes.former, Vec::new());
    set(database, "allow_conversion", &notes.may_convert, false);
}

fn read_notes(database: &Object) -> Notes {
    Notes {
        expanded: get(database, "expanded_groups", None),
        rescued: get(database, RESCUED, Vec::new()),
        messages: get(database, MESSAGES, Vec::new()),
        finding: get(database, "finding", None),
        targets: target_document::read(database),
        pending_since: get(database, "pending_since", None),
        former: get(database, FORMER_FILES, Vec::new()),
        may_convert: get(database, "allow_conversion", false),
    }
}

fn read_settings(object: &Object) -> Settings {
    let default = Settings::default();
    let seconds = get(
        object,
        "clear_clipboard_s",
        default.clear_clipboard_after_seconds,
    );
    let minutes = get(object, "lock_min", default.lock_after_minutes);
    let text_size = get(object, "text_size_offset", default.text_size_offset);
    Settings {
        language: get(object, "language", default.language),
        theme: get(object, "theme", default.theme),
        colour_scheme: get(object, "colour_scheme", default.colour_scheme),
        layout: get(object, "layout", default.layout),
        lock_after_minutes: minutes.map(|minutes| within(minutes, Settings::LOCK_AFTER_MINUTES)),
        lock_with_screen: get(object, "lock_with_screen", default.lock_with_screen),
        clear_clipboard_after_seconds: within(seconds, Settings::CLEAR_CLIPBOARD_AFTER_SECONDS),
        save_automatically: get(object, "save_automatically", default.save_automatically),
        text_size_offset: within(text_size, Settings::TEXT_SIZE_OFFSET),
        tree_lines: get(object, "tree_lines", default.tree_lines),
        tree_entries: get(object, "tree_entries", default.tree_entries),
        sort_tree_by_title: get(object, "sort_tree_by_title", default.sort_tree_by_title),
    }
}

/// The nearest value in a range.
fn within<T: Copy + Ord>(value: T, range: std::ops::RangeInclusive<T>) -> T {
    value.clamp(*range.start(), *range.end())
}

fn write_settings(object: &mut Object, settings: &Settings) {
    let default = Settings::default();
    set(object, "language", &settings.language, default.language);
    set(object, "theme", &settings.theme, default.theme);
    set(
        object,
        "colour_scheme",
        &settings.colour_scheme,
        default.colour_scheme,
    );
    set(object, "layout", &settings.layout, default.layout);
    let minutes = settings.lock_after_minutes;
    set(object, "lock_min", &minutes, default.lock_after_minutes);
    let with_screen = settings.lock_with_screen;
    set(
        object,
        "lock_with_screen",
        &with_screen,
        default.lock_with_screen,
    );
    let seconds = settings.clear_clipboard_after_seconds;
    set(
        object,
        "clear_clipboard_s",
        &seconds,
        default.clear_clipboard_after_seconds,
    );
    let automatically = settings.save_automatically;
    set(
        object,
        "save_automatically",
        &automatically,
        default.save_automatically,
    );
    let text_size = settings.text_size_offset;
    set(
        object,
        "text_size_offset",
        &text_size,
        default.text_size_offset,
    );
    let lines = settings.tree_lines;
    set(object, "tree_lines", &lines, default.tree_lines);
    let entries = settings.tree_entries;
    set(object, "tree_entries", &entries, default.tree_entries);
    let by_title = settings.sort_tree_by_title;
    set(
        object,
        "sort_tree_by_title",
        &by_title,
        default.sort_tree_by_title,
    );
}

fn read_window(object: &Object) -> Window {
    Window {
        width: get(object, "width", None),
        height: get(object, "height", None),
        tree_width: get(object, "tree_width", None),
        list_height: get(object, "list_height", None),
    }
}

fn write_window(object: &mut Object, window: &Window) {
    set(object, "width", &window.width, None);
    set(object, "height", &window.height, None);
    set(object, "tree_width", &window.tree_width, None);
    set(object, "list_height", &window.list_height, None);
}

/// The names of the switches for the groups of characters.
fn switch(group: CharacterGroup) -> &'static str {
    match group {
        CharacterGroup::UpperCase => "upper_case",
        CharacterGroup::LowerCase => "lower_case",
        CharacterGroup::Digits => "digits",
        CharacterGroup::Minus => "minus",
        CharacterGroup::Underline => "underline",
        CharacterGroup::Space => "space",
        CharacterGroup::Special => "special",
        CharacterGroup::Brackets => "brackets",
        CharacterGroup::Latin1 => "latin1",
    }
}

fn read_generator(object: &Object) -> generator::Settings {
    let default = generator::Settings::default();
    let length = get(object, "length", u32::from(default.length));
    let length = u16::try_from(length).unwrap_or(generator::MAX_LENGTH);
    let mut groups = default.groups;
    for group in CharacterGroup::ALL {
        let selected = get(object, switch(group), groups.contains(group));
        groups.set(group, selected);
    }
    generator::Settings {
        length: length.clamp(1, generator::MAX_LENGTH),
        groups,
        also_include: get(object, "also_include", default.also_include),
        exclude: get(object, "exclude", default.exclude),
        exclude_look_alikes: get(object, "exclude_look_alikes", default.exclude_look_alikes),
        every_group: get(object, "every_group", default.every_group),
        no_repetition: get(object, "no_repetition", default.no_repetition),
    }
}

fn write_generator(object: &mut Object, settings: &generator::Settings) {
    let default = generator::Settings::default();
    set(
        object,
        "length",
        &u32::from(settings.length),
        u32::from(default.length),
    );
    for group in CharacterGroup::ALL {
        let selected = settings.groups.contains(group);
        set(
            object,
            switch(group),
            &selected,
            default.groups.contains(group),
        );
    }
    set(
        object,
        "also_include",
        &settings.also_include,
        default.also_include,
    );
    set(object, "exclude", &settings.exclude, default.exclude);
    let look_alikes = settings.exclude_look_alikes;
    set(
        object,
        "exclude_look_alikes",
        &look_alikes,
        default.exclude_look_alikes,
    );
    set(
        object,
        "every_group",
        &settings.every_group,
        default.every_group,
    );
    set(
        object,
        "no_repetition",
        &settings.no_repetition,
        default.no_repetition,
    );
}

impl Field for bool {
    fn read(value: &Value) -> Option<Self> {
        value.as_bool()
    }

    fn write(&self) -> Value {
        (*self).into()
    }
}

impl Field for u32 {
    fn read(value: &Value) -> Option<Self> {
        value.as_u64()?.try_into().ok()
    }

    fn write(&self) -> Value {
        (*self).into()
    }
}

impl Field for i32 {
    /// A whole number that is too large is the largest one.
    fn read(value: &Value) -> Option<Self> {
        if value.is_u64() {
            return Some(value.as_u64()?.try_into().unwrap_or(Self::MAX));
        }
        Some(value.as_i64()?.try_into().unwrap_or(Self::MIN))
    }

    fn write(&self) -> Value {
        (*self).into()
    }
}

impl Field for String {
    fn read(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_owned)
    }

    fn write(&self) -> Value {
        self.as_str().into()
    }
}

/// Whatever is there, also if it is no text: see [`DayText`].
impl Field for DayText {
    fn read(value: &Value) -> Option<Self> {
        let text = value.as_str().map(str::to_owned);
        Some(Self(text.unwrap_or_else(|| value.to_string())))
    }

    fn write(&self) -> Value {
        self.0.as_str().into()
    }
}

/// `null` stands for a value that is not there, in contrast to a field that is
/// missing.
impl<T: Field> Field for Option<T> {
    fn read(value: &Value) -> Option<Self> {
        if value.is_null() {
            return Some(None);
        }
        T::read(value).map(Some)
    }

    fn write(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::write)
    }
}

impl Field for Language {
    fn read(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "auto" => Some(Self::Automatic),
            "de" => Some(Self::German),
            "en" => Some(Self::English),
            _ => None,
        }
    }

    fn write(&self) -> Value {
        match self {
            Self::Automatic => "auto",
            Self::German => "de",
            Self::English => "en",
        }
        .into()
    }
}

impl Field for Theme {
    fn read(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    fn write(&self) -> Value {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
        .into()
    }
}

impl Field for Layout {
    fn read(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "auto" => Some(Self::Automatic),
            "compact" => Some(Self::Compact),
            "wide" => Some(Self::Wide),
            _ => None,
        }
    }

    fn write(&self) -> Value {
        match self {
            Self::Automatic => "auto",
            Self::Compact => "compact",
            Self::Wide => "wide",
        }
        .into()
    }
}

/// A path is a text. One that is no text, which Linux allows, is an object
/// with its bytes, so that the database is found again.
impl Field for PathBuf {
    fn read(value: &Value) -> Option<Self> {
        if let Some(text) = value.as_str() {
            return (!text.is_empty()).then(|| text.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bytes = value.get("bytes")?.as_str().and_then(from_hex)?;
            Some(std::ffi::OsString::from_vec(bytes).into())
        }
        #[cfg(not(unix))]
        None
    }

    fn write(&self) -> Value {
        match self.to_str() {
            Some(text) => text.into(),
            None => bytes_of(self),
        }
    }
}

fn bytes_of(path: &Path) -> Value {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = to_hex(path.as_os_str().as_bytes());
        Value::Object(Object::from_iter([("bytes".to_owned(), bytes.into())]))
    }
    #[cfg(not(unix))]
    path.to_string_lossy().into()
}

impl Field for Uuid {
    fn read(value: &Value) -> Option<Self> {
        let bytes = from_hex(value.as_str()?)?;
        Some(Self::from_bytes(bytes.try_into().ok()?))
    }

    fn write(&self) -> Value {
        to_hex(self.as_bytes()).into()
    }
}

/// Elements that make no sense are left out.
impl Field for BTreeSet<Uuid> {
    fn read(value: &Value) -> Option<Self> {
        Some(value.as_array()?.iter().filter_map(Uuid::read).collect())
    }

    fn write(&self) -> Value {
        self.iter().map(Uuid::write).collect()
    }
}

/// Elements that make no sense are left out.
impl<T: Field> Field for Vec<T> {
    fn read(value: &Value) -> Option<Self> {
        Some(value.as_array()?.iter().filter_map(T::read).collect())
    }

    fn write(&self) -> Value {
        self.iter().map(T::write).collect()
    }
}

/// A time is the number of seconds since the start of 1970.
impl Field for SystemTime {
    fn read(value: &Value) -> Option<Self> {
        UNIX_EPOCH.checked_add(Duration::from_secs(value.as_u64()?))
    }

    fn write(&self) -> Value {
        seconds(*self).into()
    }
}

impl Field for RescueCopy {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            path: PathBuf::read(value.get("path")?)?,
            time: match value.get("time") {
                Some(time) if time.is_u64() => SystemTime::read(time)?,
                _ => UNIX_EPOCH,
            },
        })
    }

    fn write(&self) -> Value {
        Value::Object(Object::from_iter([
            ("path".to_owned(), self.path.write()),
            ("time".to_owned(), self.time.write()),
        ]))
    }
}

/// Seconds since the start of 1970.
pub(super) fn seconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

pub(super) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let mut rest = text.bytes();
    while let Some(high) = rest.next() {
        let value = digit(high)? * 16 + digit(rest.next()?)?;
        bytes.push(u8::try_from(value).ok()?);
    }
    Some(bytes)
}
