//! Random numbers, texts and databases. The same number at the start gives
//! the same ones in every run.
//!
//! The databases are read from documents, because only a file can have content
//! that this program does not know.

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    kdbx::Attachment,
    model::{Database, Uuid},
};

use crate::{
    doc::{self, read_with},
    example::at,
};

/// Pieces of text that are easily damaged.
const PIECES: [&str; 14] = [
    "a", "Z", " ", "\n", "\t", "0", "ä", "€", "😀", "&", "<", "\"", ";", ",",
];

pub(crate) struct Maker {
    state: u64,
    /// Whether the documents have unknown content, unreadable values and
    /// values that are missing. The schema does not allow all of that.
    is_unusual: bool,
    /// Whether an unusual document has unreadable values. Other programs
    /// refuse those.
    is_unreadable: bool,
    /// The texts of the identifiers of the custom icons.
    icons: Vec<String>,
}

impl Maker {
    pub(crate) fn new(seed: u64, is_unusual: bool) -> Self {
        Maker {
            state: seed,
            is_unusual,
            is_unreadable: is_unusual,
            icons: Vec::new(),
        }
    }

    /// The same without unreadable values.
    pub(crate) fn readable(self) -> Self {
        Maker {
            is_unreadable: false,
            ..self
        }
    }

    /// SplitMix64.
    pub(crate) fn number(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.number() % u64::try_from(end).unwrap()).unwrap()
    }

    /// True once in so many times.
    pub(crate) fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub(crate) fn one_of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }

    pub(crate) fn text(&mut self) -> String {
        (0..self.below(7)).map(|_| self.one_of(&PIECES)).collect()
    }

    pub(crate) fn uuid(&mut self) -> Uuid {
        let (left, right) = (self.number().to_le_bytes(), self.number().to_le_bytes());
        Uuid::from_bytes([left, right].concat().try_into().unwrap())
    }

    fn uuid_text(&mut self) -> String {
        STANDARD.encode(self.uuid().as_bytes())
    }

    /// Several texts one after the other.
    fn repeat(&mut self, most: usize, mut make: impl FnMut(&mut Self, usize) -> String) -> String {
        (0..self.below(most + 1))
            .map(|number| make(self, number))
            .collect()
    }

    /// An element that can be missing, and in an unusual document also
    /// unreadable.
    fn value(&mut self, name: &str, value: impl FnOnce(&mut Self) -> String) -> String {
        if self.is_unreadable && self.once_in(12) {
            format!("<{name}>unreadable</{name}>")
        } else if self.once_in(6) {
            String::new()
        } else {
            let attributes = self.attributes();
            format!("<{name}{attributes}>{}</{name}>", value(self))
        }
    }

    /// Attributes that nobody knows.
    fn attributes(&mut self) -> &'static str {
        if self.is_unusual {
            self.one_of(&["", "", "", "", "", "", " x=\"1\"", " y=\"2\" x=\"3\""])
        } else {
            ""
        }
    }

    /// An element with a text. In an unusual document it can be a secret with
    /// characters that XML cannot hold.
    fn written(&mut self, name: &str) -> String {
        let attributes = self.attributes();
        if self.is_unusual && self.once_in(8) {
            let text = self.text();
            return format!("<{name}{attributes} Protected=\"True\">[[\u{1}{text}]]</{name}>");
        }
        format!("<{name}{attributes}>{}</{name}>", self.escaped())
    }

    fn escaped(&mut self) -> String {
        let text = self.text().replace('&', "&amp;").replace('<', "&lt;");
        text.replace('"', "&quot;")
    }

    /// A text that can be missing. It is never unreadable.
    fn texts(&mut self, name: &str) -> String {
        if self.once_in(6) {
            return String::new();
        }
        self.written(name)
    }

    /// An element that nobody knows.
    fn unknown(&mut self) -> String {
        if !self.is_unusual || !self.once_in(5) {
            return String::new();
        }
        let number = self.below(1000);
        let content = self.below(CONTENTS.len());
        format!(
            "<New{number} a=\"1\">text<Deep Protected=\"True\">[[secret {number}]]</Deep>\
             <Value Ref=\"{content}\"/></New{number}>"
        )
    }

    fn boolean(&mut self) -> String {
        self.one_of(&["True", "False"]).into()
    }

    /// Mostly before the first change of the tests, sometimes behind it.
    fn time(&mut self) -> String {
        let seconds = i64::try_from(self.below(12_000)).unwrap() - 10_000;
        STANDARD.encode(at(seconds).seconds().to_le_bytes())
    }

    fn icon(&mut self) -> String {
        let icons = self.icons.clone();
        match icons.as_slice() {
            [] => doc::ZERO.into(),
            icons => self.one_of(icons),
        }
    }

    fn times(&mut self) -> String {
        if self.is_unusual && self.once_in(8) {
            return String::new();
        }
        format!(
            "<Times{}>{}{}{}{}{}{}{}{}</Times>",
            self.attributes(),
            self.value("CreationTime", Self::time),
            self.value("LastModificationTime", Self::time),
            self.value("LastAccessTime", Self::time),
            self.value("ExpiryTime", Self::time),
            self.value("Expires", Self::boolean),
            self.value("UsageCount", |maker| maker.below(9).to_string()),
            self.value("LocationChanged", Self::time),
            self.unknown(),
        )
    }

    fn custom_data(&mut self) -> String {
        if self.once_in(2) {
            return String::new();
        }
        let items = self.repeat(3, |maker, number| {
            format!(
                "<Item><Key>plugin {number}</Key>{}{}</Item>",
                maker.written("Value"),
                maker.unknown()
            )
        });
        format!("<CustomData>{items}{}</CustomData>", self.unknown())
    }

    fn field(&mut self, name: &str) -> String {
        let (start, end) = match self.below(3) {
            0 => (" Protected=\"True\">[[", "]]"),
            _ => (">", ""),
        };
        // Protected values are not XML.
        let value = if end.is_empty() {
            self.escaped()
        } else {
            self.text()
        };
        format!(
            "<String><Key>{name}</Key><Value{start}{value}{end}</Value>{}</String>",
            self.unknown()
        )
    }

    fn version(&mut self, uuid: &str, history: &str) -> String {
        let mut out = format!(
            "<Entry><UUID>{uuid}</UUID>{}{}{}{}{}{}{}{}{}",
            self.value("IconID", |maker| maker.below(69).to_string()),
            self.value("CustomIconUUID", Self::icon),
            self.value("ForegroundColor", |_| "#00FF10".into()),
            self.value("BackgroundColor", |_| String::new()),
            self.texts("OverrideURL"),
            self.value("QualityCheck", Self::boolean),
            self.texts("Tags"),
            self.value("PreviousParentGroup", Self::uuid_text),
            self.times(),
        );
        for name in ["Title", "UserName", "Password", "URL", "Notes"] {
            if !self.once_in(6) {
                out.push_str(&self.field(name));
            }
        }
        out.push_str(&self.repeat(2, |maker, number| maker.field(&format!("Own {number}"))));
        out.push_str(&self.repeat(2, |maker, number| {
            let content = maker.below(CONTENTS.len());
            format!(
                "<Binary><Key>file {number}</Key><Value Ref=\"{content}\"></Value>{}</Binary>",
                maker.unknown()
            )
        }));
        if self.once_in(2) {
            let associations = self.repeat(2, |maker, _| {
                format!(
                    "<Association>{}{}</Association>",
                    maker.written("Window"),
                    maker.written("KeystrokeSequence")
                )
            });
            out.push_str(&format!(
                "<AutoType>{}{}{associations}{}</AutoType>",
                self.value("Enabled", Self::boolean),
                self.texts("DefaultSequence"),
                self.unknown()
            ));
        }
        out.push_str(&self.custom_data());
        out.push_str(&self.unknown());
        out.push_str(history);
        out.push_str("</Entry>");
        out
    }

    fn entry(&mut self) -> String {
        let uuid = self.uuid_text();
        let history = if self.once_in(5) {
            String::new()
        } else {
            let versions = self.repeat(4, |maker, _| maker.version(&uuid, ""));
            format!("<History>{versions}{}</History>", self.unknown())
        };
        self.version(&uuid, &history)
    }

    /// A group with groups in it. `chain` is the number of groups in the
    /// first of them that have one group each.
    fn group(&mut self, depth: usize, chain: usize) -> String {
        let mut out = format!(
            "<Group><UUID>{}</UUID>{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
            self.uuid_text(),
            format_args!("<Name>{}</Name>", self.escaped()),
            self.texts("Notes"),
            self.value("IconID", |maker| maker.below(69).to_string()),
            self.value("CustomIconUUID", Self::icon),
            self.times(),
            self.value("IsExpanded", Self::boolean),
            self.texts("DefaultAutoTypeSequence"),
            self.value("EnableAutoType", |_| "Null".into()),
            self.value("EnableSearching", Self::boolean),
            self.value("LastTopVisibleEntry", Self::uuid_text),
            self.value("PreviousParentGroup", Self::uuid_text),
            self.texts("Tags"),
            self.custom_data(),
            self.unknown(),
        );
        if chain == 0 || self.once_in(12) {
            out.push_str(&self.repeat(3, |maker, _| maker.entry()));
        }
        if chain > 0 {
            out.push_str(&self.group(0, chain - 1));
        }
        if depth > 0 {
            out.push_str(&self.repeat(3, |maker, _| maker.group(depth - 1, 0)));
        }
        out.push_str("</Group>");
        out
    }

    fn meta(&mut self) -> String {
        let icons = self.icons.clone();
        let icons: String = icons
            .iter()
            .map(|uuid| {
                format!(
                    "<Icon><UUID>{uuid}</UUID><Data>AAAA</Data>{}{}{}</Icon>",
                    self.texts("Name"),
                    self.value("LastModificationTime", Self::time),
                    self.unknown()
                )
            })
            .collect();
        let limit = |maker: &mut Self, all: &[i64]| maker.one_of(all).to_string();
        format!(
            "<Meta><Generator>other</Generator>{}{}{}{}{}<CustomIcons>{icons}</CustomIcons>\
             {}{}{}{}{}{}{}</Meta>",
            self.value("SettingsChanged", Self::time),
            self.texts("DatabaseName"),
            self.value("DatabaseNameChanged", Self::time),
            self.texts("DefaultUserName"),
            self.one_of(&[
                "",
                "<MemoryProtection><ProtectNotes>True</ProtectNotes></MemoryProtection>",
            ]),
            self.value("RecycleBinEnabled", |_| "True".into()),
            self.value("RecycleBinUUID", Self::uuid_text),
            self.value("RecycleBinChanged", Self::time),
            self.value("HistoryMaxItems", |maker| limit(maker, &[-1, 0, 1, 3, 10])),
            self.value("HistoryMaxSize", |maker| {
                limit(maker, &[-1, 700, 1500, 6_291_456])
            }),
            self.custom_data(),
            self.unknown(),
        )
    }

    /// A database whose tree has a branch that is about so deep.
    pub(crate) fn database(&mut self, chain: usize) -> Database {
        self.icons = (0..self.below(4)).map(|_| self.uuid_text()).collect();
        let (meta, tree) = (self.meta(), self.group(2, chain));
        let deleted = self.repeat(3, |maker, _| {
            format!(
                "<DeletedObject><UUID>{}</UUID><DeletionTime>{}</DeletionTime></DeletedObject>",
                maker.uuid_text(),
                maker.time()
            )
        });
        let deleted = format!(
            "<DeletedObjects>{deleted}{}</DeletedObjects>",
            self.unknown()
        );
        let deleted = self.one_of(&[String::new(), deleted]);
        let document = format!(
            "<KeePassFile>{meta}<Root>{tree}{deleted}</Root>{}</KeePassFile>",
            self.unknown()
        );
        let (database, _) = read_with(&document, &contents()).unwrap();
        database
    }
}

const CONTENTS: [&str; 4] = ["", "one", "two", "a longer content"];

/// The contents that attachments can have.
pub(crate) fn contents() -> Vec<Attachment> {
    CONTENTS
        .iter()
        .enumerate()
        .map(|(number, text)| doc::content(text, number % 2 == 1))
        .collect()
}
