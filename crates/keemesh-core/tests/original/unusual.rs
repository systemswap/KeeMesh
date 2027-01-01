//! Files as other programs write them or could write them: the original and
//! `keepassxc-cli` read the same in such a file and in the one that this
//! program makes of it (KDBX-05, KDBX-12, TEST-03).

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{
    Result, file,
    kdbx::{Limits, LockedFile},
    model::Time,
};

use crate::{
    cli::Cli,
    compare,
    forge::{self, Forge, SALSA20, Stream},
    judge::{exported, set_time, time},
    support::{PASSWORD, default_key, unlock},
    tool::{Original, each},
    unusual_documents::{documents, usual},
    xml::{self, Node},
};

/// A file: the document as it is stored, with protected values in double
/// brackets, and what is unusual about the rest.
pub(crate) struct File {
    name: String,
    forge: Forge,
    inner: Vec<forge::Field>,
    document: String,
}

impl File {
    pub(crate) fn new(name: &str, document: String) -> Self {
        let forge = Forge::default();
        let inner = vec![
            (1, forge.stream.to_le_bytes().to_vec()),
            (2, vec![7; 64]),
            (3, b"\0first".to_vec()),
            (3, b"\x01second".to_vec()),
        ];
        File {
            name: name.into(),
            forge,
            inner,
            document,
        }
    }

    /// The usual content with something else around it.
    fn with(name: &str, change: impl FnOnce(&mut Self)) -> Self {
        let mut file = File::new(name, usual());
        change(&mut file);
        file
    }

    fn data(&self) -> Vec<u8> {
        let mut stream = Stream::new(self.forge.stream, &[7; 64]);
        let mut parts = self.document.split("[[");
        let mut xml = parts.next().unwrap().to_owned();
        for part in parts {
            let (secret, rest) = part.split_once("]]").unwrap();
            xml.push_str(&STANDARD.encode(stream.apply(secret.as_bytes())));
            xml.push_str(rest);
        }
        self.forge
            .file_from_parts(&self.inner, xml.as_bytes(), PASSWORD)
    }
}

/// Unusual headers, blocks and key derivations.
fn containers() -> Vec<File> {
    let minor = |minor: u16| {
        File::with(&format!("version 4.{minor}"), |file| {
            file.forge.minor = minor
        })
    };
    let mut files: Vec<File> = [0, 1, 2, 9, u16::MAX].map(minor).into();
    for size in [1, 15, 16, 17, 1 << 16] {
        files.push(File::with(&format!("blocks of {size} bytes"), |file| {
            file.forge.block_size = size;
        }));
    }
    let mut add = |name: &str, change: &dyn Fn(&mut File)| files.push(File::with(name, change));
    add("one block of 3 MiB", &|file| {
        file.forge.compress = false;
        file.forge.block_size = 4 << 20;
        file.inner[3].1 = vec![1; 3 << 20];
    });
    add("AES-KDF", &|file| {
        file.forge.kdf = forge::kdf_aes(forge::KDF_AES, 3);
    });
    add("the other number of AES-KDF", &|file| {
        file.forge.kdf = forge::kdf_aes(forge::KDF_AES_OTHER, 3);
    });
    add("Salsa20 for the values", &|file| {
        file.forge.stream = SALSA20;
        file.inner[0].1 = SALSA20.to_le_bytes().to_vec();
    });
    add("a comment in the outer header", &|file| {
        file.forge.extra_outer = vec![(0, (1, b"a comment".to_vec()))];
    });
    add("unknown fields in both headers", &|file| {
        file.forge.extra_outer = vec![(2, (200, b"new".to_vec())), (3, (201, Vec::new()))];
        file.inner.insert(1, (99, b"new".to_vec()));
    });
    add("fields of KDBX 3 in KDBX 4", &|file| {
        file.forge.extra_outer = vec![
            (1, (5, vec![1; 32])),
            (2, (6, vec![1; 8])),
            (3, (8, vec![1; 32])),
            (3, (9, vec![1; 32])),
            (3, (10, vec![2, 0, 0, 0])),
        ];
    });
    add("empty public data", &|file| {
        file.forge.extra_outer = vec![(1, (12, forge::write_dictionary(&[])))];
    });
    add("contents before the key of the values", &|file| {
        file.inner.rotate_right(2);
    });
    add("ChaCha20 without compression", &|file| {
        file.forge.cipher = forge::CHACHA20;
        file.forge.compress = false;
    });
    files
}

/// What becomes of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// The original reads the same before and after.
    Same,
    /// The original makes up another identifier at every opening. This
    /// program derives it from the content, and then it stays.
    Identifier,
    /// The original takes nothing but white space for layout. This program
    /// keeps it.
    Blank,
    /// The original stumbles over an element that is closed where it is
    /// opened: it does not see it, or misreads what follows. This program
    /// makes no difference between the two ways to write an empty element.
    Stumbles,
    /// This program refuses what the original reads: the content could be
    /// understood in more than one way, or a part is missing without which
    /// nothing can be merged.
    OnlyWeRefuse,
    /// Both refuse it.
    BothRefuse,
    /// The original refuses it, and reads what this program makes of it.
    Repaired,
    /// The original refuses it because of a value that nobody can read. This
    /// program keeps the value, so the original refuses the next file, too.
    StaysUnreadable,
}

/// Every file that is not the same to the original, by the start of its name.
const OTHERS: &[(&str, Outcome)] = &[
    ("another encoding in the declaration", Outcome::OnlyWeRefuse),
    ("the other number of AES-KDF", Outcome::Repaired),
    ("text \" \"", Outcome::Blank),
    ("field \" \"", Outcome::Blank),
    ("text \"&#32;\"", Outcome::Blank),
    ("field \"&#32;\"", Outcome::Blank),
    ("time \"2020-01-02T03:04:05", Outcome::Repaired),
    ("time \"2020-01-02\"", Outcome::StaysUnreadable),
    ("time \"gDzM1w4AAAA\"", Outcome::StaysUnreadable),
    ("time \"//////////8=\"", Outcome::StaysUnreadable),
    ("time \"/3839HUAAAA=\"", Outcome::StaysUnreadable),
    ("ForegroundColor \"#GGGGGG\"", Outcome::StaysUnreadable),
    ("ForegroundColor \"FF0000\"", Outcome::StaysUnreadable),
    ("RecycleBinUUID \"AAAA\"", Outcome::StaysUnreadable),
    ("RecycleBinUUID \"no uuid\"", Outcome::StaysUnreadable),
    ("UUID of an entry \"\"", Outcome::Identifier),
    (
        "UUID of an entry \"AAAAAAAAAAAAAAAAAAAAAA==\"",
        Outcome::Identifier,
    ),
    ("UUID of an entry \"AAAA\"", Outcome::BothRefuse),
    ("UUID of an entry \"no uuid\"", Outcome::BothRefuse),
    ("no UUID of", Outcome::Identifier),
    ("Protected true", Outcome::OnlyWeRefuse),
    ("Protected 1", Outcome::OnlyWeRefuse),
    ("Protected false", Outcome::OnlyWeRefuse),
    ("a field without a value", Outcome::BothRefuse),
    ("a field without a name", Outcome::BothRefuse),
    ("no value of an attachment", Outcome::BothRefuse),
    ("a compressed content in the entry", Outcome::BothRefuse),
    ("a list with a number that is there", Outcome::OnlyWeRefuse),
    ("a deleted object without", Outcome::OnlyWeRefuse),
    ("two groups at the top", Outcome::OnlyWeRefuse),
    ("two roots", Outcome::OnlyWeRefuse),
    ("two settings", Outcome::OnlyWeRefuse),
    ("no group", Outcome::OnlyWeRefuse),
    ("the hash of a header", Outcome::Repaired),
    ("an association without", Outcome::Repaired),
    ("<Group/> in Group", Outcome::Repaired),
    ("<Group></Group> in Group", Outcome::Identifier),
    ("<Entry/> in Group", Outcome::Identifier),
    ("<Entry></Entry> in Group", Outcome::Identifier),
    ("<String/> in Entry", Outcome::OnlyWeRefuse),
    ("<String></String> in Entry", Outcome::BothRefuse),
    ("<Binary/> in Entry", Outcome::OnlyWeRefuse),
    ("<Binary></Binary> in Entry", Outcome::BothRefuse),
    ("<AutoType><Association/></AutoType>", Outcome::Stumbles),
    (
        "<AutoType><Association></Association></AutoType>",
        Outcome::Repaired,
    ),
    ("<History><Entry/></History>", Outcome::Stumbles),
];

/// Files in which the other program reads something else than the original. It
/// reads the same as the original in what this program makes of them.
const MISREAD_BY_THE_OTHER: [&str; 3] = [
    // It does not expect white space around a time.
    "time \" gDzM1w4AAAA= \"",
    // Only the last one counts, the original puts them together.
    "twice in Entry: Times",
    "twice in Entry: History",
];

/// Files in which the other program makes up an identifier at every opening.
fn has_new_identifiers(name: &str) -> bool {
    expected(name) == Outcome::Identifier
        || ["an icon that is there twice", "<Group/> in Group"].contains(&name)
}

fn expected(name: &str) -> Outcome {
    let found = OTHERS.iter().find(|(start, _)| name.starts_with(start));
    found.map_or(Outcome::Same, |(_, outcome)| *outcome)
}

/// The file after it went through this program.
fn saved(data: &[u8]) -> Result<Vec<u8>> {
    let (_, key) = unlock(data, &default_key())?;
    let locked = LockedFile::read(data, &Limits::DESKTOP)?;
    let read = file::open(&locked, &key, &Limits::DESKTOP)?;
    file::save(&read.database, &read.settings, &key, &Limits::DESKTOP)
}

fn is_blank(text: &str) -> bool {
    text.trim_matches([' ', '\t', '\r', '\n']).is_empty()
}

fn outcome(original: &Original, file: &File, before: &[u8], saved: Result<Vec<u8>>) -> Outcome {
    let stumbles = expected(&file.name) == Outcome::Stumbles;
    let export = |data: &[u8]| {
        let made = original.export(data, &default_key()).ok()?;
        let mut tree = exported(&made.data);
        // Times that are missing are those of the call.
        set_time(&mut tree, made.span, Time::from_seconds(1));
        Some(tree)
    };
    let before = export(before);
    let Ok(saved) = saved else {
        return match before {
            Some(_) => Outcome::OnlyWeRefuse,
            None => Outcome::BothRefuse,
        };
    };
    let (mut before, mut after) = match (before, export(&saved)) {
        (Some(before), Some(after)) => (before, after),
        (None, Some(_)) => return Outcome::Repaired,
        (None, None) => return Outcome::StaysUnreadable,
        (Some(_), None) => panic!("the original cannot read our file any more"),
    };
    let same = |left: &Node, right: &Node| compare::first_difference(left, right);
    if same(&before, &after).is_none() {
        return Outcome::Same;
    }
    let change = |before: &mut Node, after: &mut Node, change: &dyn Fn(&mut Node)| {
        for tree in [before, after] {
            tree.visit_mut(&mut |node| change(node));
        }
    };
    change(&mut before, &mut after, &|node| {
        if is_blank(&node.text) {
            node.text.clear();
        }
    });
    if same(&before, &after).is_none() {
        return Outcome::Blank;
    }
    change(&mut before, &mut after, &|node| {
        node.children.retain(|child| child.name != "UUID");
    });
    let difference = same(&before, &after);
    match difference {
        None => Outcome::Identifier,
        Some(_) if stumbles => Outcome::Stumbles,
        Some(difference) => panic!("{difference}"),
    }
}

/// The other program reads every file after this program if it could read it
/// before, and finds the same.
fn by_the_other_program(cli: &Cli, file: &File, before: &[u8], saved: &[u8]) {
    let start = Time::now();
    let has_identifiers = !has_new_identifiers(&file.name);
    let export = |data: &[u8]| {
        let mut tree = compare::normalise(xml::parse(&cli.export_data(data, &default_key()).ok()?));
        tree.visit_mut(&mut |node| {
            node.children.retain(|child| {
                child.name != "Generator" && (child.name != "UUID" || has_identifiers)
            });
            if time(&node.text).is_some_and(|time| time >= start) {
                node.text = "the time of the call".into();
            }
        });
        Some(tree)
    };
    if let Some(before) = export(before) {
        let after = export(saved).expect("the other program cannot read our file any more");
        let difference = compare::first_difference(&before, &after);
        let is_misread = MISREAD_BY_THE_OTHER.contains(&&*file.name);
        assert_eq!(difference.is_some(), is_misread, "{difference:?}");
    }
}

#[test]
fn unusual_files_are_the_same_to_the_others() {
    let (Some(original), Some(cli)) = (Original::find(), Cli::find()) else {
        return;
    };
    let files: Vec<File> = containers().into_iter().chain(documents()).collect();
    for (start, _) in OTHERS {
        assert!(
            files.iter().any(|file| file.name.starts_with(start)),
            "{start}"
        );
    }
    let mut wrong = Vec::new();
    for files in files.chunks(40) {
        let found = each(files, |file| {
            let work = || {
                let data = file.data();
                let saved = saved(&data);
                if let Ok(saved) = &saved {
                    by_the_other_program(&cli, file, &data, saved);
                }
                outcome(&original, file, &data, saved)
            };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        });
        for (file, found) in files.iter().zip(found) {
            if found.as_ref().ok() != Some(&expected(&file.name)) {
                wrong.push((file.name.clone(), found.ok()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
