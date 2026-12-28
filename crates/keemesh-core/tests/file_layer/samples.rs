//! The files of the corpus, opened, with their keys. See
//! `tests/corpus/README.md`.

use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

use keemesh_core::kdbx::{TransformedKey, UnlockedFile};

use crate::support::{Plain, TestKey, plain, unlock};

/// A document with everything that KDBX 4.1 knows.
pub(crate) const RICH: &str = include_str!("../../../../tests/corpus/source/rich.xml");

/// A file of the corpus.
pub(crate) struct Sample {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) data: Vec<u8>,
    pub(crate) key: TestKey,
}

impl Sample {
    /// Whether the original has written the file and its export. All others
    /// are from `keepassxc-cli`.
    pub(crate) fn is_from_the_original(&self) -> bool {
        self.name.starts_with("original-")
    }
}

/// A file of the corpus with what is inside.
pub(crate) struct Opened {
    pub(crate) sample: Sample,
    pub(crate) file: UnlockedFile,
    pub(crate) transformed: TransformedKey,
    pub(crate) content: Plain,
}

/// Every file of the corpus. The key derivations take most of the time of
/// these tests, so they run once and side by side.
pub(crate) static CORPUS: LazyLock<Vec<Opened>> = LazyLock::new(|| {
    std::thread::scope(|scope| {
        let threads: Vec<_> = samples()
            .into_iter()
            .map(|sample| scope.spawn(|| open(sample)))
            .collect();
        let results = threads.into_iter().map(|thread| thread.join().unwrap());
        results.collect()
    })
});

fn open(sample: Sample) -> Opened {
    let (file, transformed) = unlock(&sample.data, &sample.key)
        .unwrap_or_else(|error| panic!("{}: {error}", sample.name));
    let content = plain(&file);
    Opened {
        sample,
        file,
        transformed,
        content,
    }
}

/// Where the files are.
pub(crate) fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/files")
}

/// The lines of a table without its heading.
pub(crate) fn table(name: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(folder().join(name)).expect("a table of the corpus");
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

pub(crate) fn key_file(name: &str) -> Vec<u8> {
    std::fs::read(folder().join("keys").join(name)).expect("a key file of the corpus")
}

/// All files with their keys, still locked.
pub(crate) fn samples() -> Vec<Sample> {
    let some = |text: &String| Some(text.clone()).filter(|text| text != "-");
    let samples: Vec<Sample> = table("passwords.tsv")
        .iter()
        .map(|line| {
            let path = folder().join(&line[0]);
            Sample {
                name: line[0].clone(),
                data: std::fs::read(&path).expect("a file of the corpus"),
                path,
                key: TestKey {
                    password: some(&line[1]),
                    key_file: some(&line[2]).map(|name| key_file(&name)),
                },
            }
        })
        .collect();
    let files = std::fs::read_dir(folder()).expect("the corpus");
    let files = files.filter(|file| {
        let name = file.as_ref().expect("a file").file_name();
        name.to_string_lossy().ends_with(".kdbx")
    });
    assert_eq!(files.count(), samples.len(), "every file has its key");
    samples
}
