//! A folder does what every target has to do (NET-30), and nothing else happens
//! in it.

mod calls;
mod disks;
mod places;
mod steps;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_platform::testing::TestFolder;
use keemesh_sync::{
    procedure::temporary_name,
    target::{Condition, Existing, Place, Result, Target},
};

use super::{Destination, LocalPath};
use crate::{
    JobControl,
    storage::{Step, StepWatch, no_watch},
};

const NAME: &str = "Example.kdbx";
const OLD: &[u8] = b"the old content";
const NEW: &[u8] = b"a new content, which is longer";
const LIMIT: u64 = 1 << 20;

/// A folder with the working copy and one that is the target.
struct Example {
    folder: TestFolder,
    control: JobControl,
}

impl Example {
    /// Without a file at the target.
    fn empty() -> Self {
        let folder = TestFolder::new();
        fs::create_dir(folder.path().join("target")).unwrap();
        fs::write(folder.path().join("working copy.kdbx"), "local").unwrap();
        Self {
            folder,
            control: JobControl::default(),
        }
    }

    /// With the old content at the target.
    fn new() -> Self {
        let example = Self::empty();
        fs::write(example.path(NAME), OLD).unwrap();
        example
    }

    /// A file at the target.
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join("target").join(name)
    }

    fn working_copy(&self) -> PathBuf {
        self.folder.path().join("working copy.kdbx")
    }

    fn destination(&self, path: &Path) -> Destination {
        Destination {
            path: path.to_owned(),
            working_copy: self.working_copy(),
            mount_point: None,
            overwrites_directly: false,
        }
    }

    fn target(&self) -> LocalPath {
        self.target_at(&self.path(NAME))
    }

    fn target_at(&self, path: &Path) -> LocalPath {
        self.target_with(self.destination(path), no_watch)
    }

    fn target_with(
        &self,
        destination: Destination,
        watch: impl Fn(Step) -> io::Result<()> + Send + Sync + 'static,
    ) -> LocalPath {
        let watch: Arc<StepWatch> = Arc::new(watch);
        LocalPath::find(destination, &watch, &self.control)
    }

    /// All names in the folder of the target.
    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join("target")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name());
        let mut names: Vec<_> = names
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Writes a new content the way that the procedure does.
    fn send(&self, target: &mut LocalPath, content: &[u8], existing: Existing) -> Result<()> {
        let control = &self.control;
        let name = temporary_name(target.name(), false).unwrap();
        let temporary = Place::Beside(&name);
        target.write(temporary, content, Condition::IfMissing, control)?;
        let look = target.look(temporary, control)?.unwrap();
        assert_eq!(look.attributes.size, u64::try_from(content.len()).ok());
        target.rename(temporary, Place::Database, existing, control)
    }
}
