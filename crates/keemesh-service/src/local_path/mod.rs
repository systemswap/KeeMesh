//! A folder of the file system as a sync target (NET-30).
//!
//! That is the folder of a sync client on the computer, a USB stick or a mounted
//! network drive. All files are written by the module `storage`, and what a
//! successful write means is said there: the medium has the content, and the
//! folder has the name.
//!
//! # What a folder can promise
//!
//! It checks no versions. The procedure therefore looks at the file immediately
//! before the new one takes its place in one step (SYNC-26), and what another
//! device writes exactly in between comes back with its next sync.
//!
//! # A drive that does not answer
//!
//! See [`worker`]. The user interface never waits for a target anyway, because a
//! sync runs in a thread of its own. With this one the sync does not wait for
//! ever either.

mod direct;
mod error;
#[cfg(test)]
mod tests;
mod worker;

use std::{fmt, path::PathBuf, sync::Arc};

use keemesh_sync::target::{
    Capabilities, Condition, Control, Existing, Folder, Listing, Look, Place, Result, Target,
};

use self::{
    direct::{Direct, Facts, OwnCondition, OwnPlace},
    worker::{Patience, Worker},
};
use crate::storage::StepWatch;

/// Which file a [`LocalPath`] stands for.
#[derive(Clone)]
pub(crate) struct Destination {
    /// The name that the user has given. It can be a link and stays one: the file
    /// behind it is replaced.
    pub(crate) path: PathBuf,
    /// The working copy of the database. It is never its own target.
    pub(crate) working_copy: PathBuf,
    /// Where the file system of the folder began when it was seen last. If the
    /// file is missing and this is different, the drive is not connected.
    pub(crate) mount_point: Option<PathBuf>,
    /// Whether the file is overwritten directly (SYNC-26b).
    pub(crate) overwrites_directly: bool,
}

/// A file in a folder of the file system, for one sync.
pub(crate) struct LocalPath {
    worker: Worker<Direct>,
    name: String,
    facts: Facts,
}

impl fmt::Debug for LocalPath {
    /// Without any name or path.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalPath").finish_non_exhaustive()
    }
}

impl LocalPath {
    /// Finds the way to a file. Blocks like every call to a target. If something
    /// is wrong, the calls that follow say what.
    pub(crate) fn find(
        destination: Destination,
        watch: &Arc<StepWatch>,
        control: &dyn Control,
    ) -> Self {
        Self::find_with(destination, watch, Patience::USUAL, control)
    }

    fn find_with(
        destination: Destination,
        watch: &Arc<StepWatch>,
        patience: Patience,
        control: &dyn Control,
    ) -> Self {
        let name = destination.path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let watch = Arc::clone(watch);
        let path = destination.path.clone();
        let mut worker = Worker::start(&path, patience, move || Direct::new(destination, watch));
        let facts = worker.call(control, false, |direct, _| Ok(direct.facts()));
        let facts = facts.unwrap_or_default();
        Self {
            worker,
            name: facts.name.clone().unwrap_or(name),
            facts,
        }
    }

    /// Whether the file has turned out to be the working copy itself. Nothing
    /// was or will be written then.
    pub(crate) fn is_working_copy(&self) -> bool {
        self.facts.is_working_copy
    }

    /// Where the file system of the folder begins, or what was known about that
    /// before. To be remembered for the next sync.
    pub(crate) fn mount_point(&self) -> Option<&PathBuf> {
        self.facts.mount_point.as_ref()
    }

    fn call<R: Send + 'static>(
        &mut self,
        control: &dyn Control,
        changes: bool,
        act: impl FnOnce(&mut Direct, &dyn Control) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let (result, facts) = self.worker.call(control, changes, |direct, control| {
            let result = act(direct, control);
            Ok((result, direct.facts()))
        })?;
        self.facts = facts;
        result
    }
}

impl Target for LocalPath {
    fn name(&self) -> &str {
        &self.name
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            checks_versions: false,
            writes_in_place: false,
            is_writable: !self.facts.is_read_only,
            needs_extension: false,
        }
    }

    fn look(&mut self, place: Place<'_>, control: &dyn Control) -> Result<Option<Look>> {
        let place = OwnPlace::from(place);
        self.call(control, false, move |direct, control| {
            direct.look(&place, control)
        })
    }

    fn load(&mut self, place: Place<'_>, limit: u64, control: &dyn Control) -> Result<Vec<u8>> {
        let place = OwnPlace::from(place);
        self.call(control, false, move |direct, control| {
            direct.load(&place, limit, control)
        })
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        let (place, condition) = (OwnPlace::from(place), OwnCondition::of(condition)?);
        let content = content.to_vec();
        self.call(control, true, move |direct, control| {
            direct.write(&place, &content, condition, control)
        })
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        let (from, to) = (OwnPlace::from(from), OwnPlace::from(to));
        self.call(control, true, move |direct, control| {
            direct.rename(&from, &to, existing, control)
        })
    }

    fn delete(&mut self, place: Place<'_>, control: &dyn Control) -> Result<()> {
        let place = OwnPlace::from(place);
        self.call(control, true, move |direct, control| {
            direct.delete(&place, control)
        })
    }

    fn list(&mut self, folder: Folder, control: &dyn Control) -> Result<Listing> {
        // There is no other one.
        let Folder::OfDatabase = folder else {
            return Err(keemesh_sync::target::TargetError::Refused);
        };
        self.call(control, false, Direct::list)
    }
}
