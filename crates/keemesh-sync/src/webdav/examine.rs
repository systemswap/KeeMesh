//! Finds out what a server really does (NET-16, SYNC-26).

use std::time::Duration;

use super::{WebDav, version};
use crate::{
    address::Resource,
    connection::block_on,
    procedure,
    target::{Condition, Control, Existing, Place, Result, Target, TargetError, Version},
};

/// What [`WebDav::examine`] has found out. The setup of a target keeps it with the
/// address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Findings {
    /// The server refuses a write if there is a file and none is expected, and if
    /// the file has another version than expected. Only then a file may be written
    /// with a condition. This is the value for
    /// [`Route::checks_versions`](super::Route::checks_versions).
    pub checks_versions: bool,
    /// A file can take the place of another one. Without this, and without
    /// checked versions, the database can only be overwritten directly
    /// (SYNC-26b).
    pub renames: bool,
    /// A file does not take the place of another one if that is not wanted.
    pub keeps_existing: bool,
    /// The old file stays as it was if the connection breaks in the middle of a new
    /// one. Some servers write over it while the new one arrives, and keep the half
    /// of it. This is only tried out if the server checks versions: otherwise the
    /// database is not written in its place anyway. It is the value for
    /// [`Route::writes_in_place`](super::Route::writes_in_place).
    pub keeps_whole: bool,
}

/// How often it is tried to get a version that is not marked as weak. A server
/// that makes it from the time marks it as weak within the first second or two
/// after a write.
const ATTEMPTS: usize = 5;
const BETWEEN_ATTEMPTS: Duration = Duration::from_secs(1);

/// The size of the file that is sent only by half. A server usually writes larger
/// pieces than a few bytes, and would seem to keep the old file otherwise.
const BROKEN_OFF: usize = 128 * 1024;

/// So often it is looked whether the old file is still there after the connection
/// has ended. A server can need a moment to notice it.
const LOOKS: usize = 3;

/// The files for the examination all have the same size. A server could notice a
/// change only by the size otherwise.
const CONTENTS: [&[u8]; 4] = [b"KeeMesh 1", b"KeeMesh 2", b"KeeMesh 3", b"KeeMesh 4"];

impl WebDav {
    /// Tries out which conditions the server checks, whether it can rename files, and
    /// what it does if the connection breaks in the middle of a file. For the setup of
    /// a target, with one address at a time.
    ///
    /// A server that does not know a condition ignores it silently. This can only
    /// be seen from what it does, so files are written that must not be written.
    /// They are new ones with names that no other file has, beside the
    /// database, and they are deleted again. If that fails, the next syncs do it,
    /// since they have the names of temporary files. The database itself is not
    /// touched.
    ///
    /// Everything that is not certain counts as "no". A target works without any
    /// of it, only more slowly or with less protection against another device
    /// that writes in the same moment.
    ///
    /// # Errors
    ///
    /// Those of [`Target::write`], if the files for the examination cannot be
    /// written at all, and those of the connection.
    pub fn examine(&mut self, control: &dyn Control) -> Result<Findings> {
        let needs_extension = self.capabilities().needs_extension;
        let name = || procedure::temporary_name(&self.name, needs_extension);
        let name = || name().map_err(|_| TargetError::Refused);
        let (one, other) = (name()?, name()?);
        let findings = self.try_out(&one, &other, control);
        for name in [&one, &other] {
            // Whatever has happened: the files should go. An error here changes
            // nothing about what was found out.
            let _ = self.delete(Place::Beside(name), control);
        }
        findings
    }

    fn try_out(&mut self, one: &str, other: &str, control: &dyn Control) -> Result<Findings> {
        let [first, second, third, fourth] = CONTENTS;
        self.create(one, first, control)?;
        let keeps_file = self.refuses(one, second, Condition::IfMissing, control)?;
        // Not one more wrong write than necessary.
        let checks_versions = keeps_file && self.checks_version(one, [second, third], control)?;

        self.create(other, fourth, control)?;
        let is_refused =
            self.try_rename(one, other, Existing::Keep, control)? == Err(TargetError::Changed);
        let keeps_existing = is_refused && self.content(other, control)?.as_deref() == Some(fourth);
        // If the server has not listened, the file is there already.
        let _ = self.try_rename(one, other, Existing::Replace, control)?;
        let is_there = self.content(other, control)?.is_some_and(|it| it != fourth);
        let is_gone = self.content(one, control)?.is_none();
        // This comes last: the server can hold the file for a while afterwards.
        let keeps_whole = checks_versions && self.keeps_whole(other, control)?;
        Ok(Findings {
            checks_versions,
            renames: is_there && is_gone,
            keeps_existing,
            keeps_whole,
        })
    }

    /// Whether a file stays as it was if the connection breaks in the middle of a new
    /// one.
    fn keeps_whole(&mut self, name: &str, control: &dyn Control) -> Result<bool> {
        let Some(old) = self.content(name, control)? else {
            return Ok(false);
        };
        let Some(version) = self.strong_version(name, control)? else {
            return Ok(false);
        };
        let resource = Resource::Beside(name);
        let condition = Condition::IfVersion(&version);
        let content = vec![b'K'; BROKEN_OFF];
        block_on(self.write_half(resource, &content, condition, control))?;
        for _ in 0..LOOKS {
            control.pause(BETWEEN_ATTEMPTS);
            match self.content(name, control) {
                Ok(content) if content.as_ref() == Some(&old) => {}
                // Gone, cut off, or still held by the server.
                Ok(_)
                | Err(TargetError::TooLarge | TargetError::Busy(_) | TargetError::Refused) => {
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }

    fn try_rename(
        &mut self,
        from: &str,
        to: &str,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<Result<()>> {
        let (from, to) = (Place::Beside(from), Place::Beside(to));
        no_answer_is_an_error(self.rename(from, to, existing, control))
    }

    /// Whether a write goes through exactly if the version is right.
    fn checks_version(
        &mut self,
        name: &str,
        contents: [&[u8]; 2],
        control: &dyn Control,
    ) -> Result<bool> {
        let [next, last] = contents;
        let Some(old) = self.strong_version(name, control)? else {
            return Ok(false);
        };
        let resource = Resource::Beside(name);
        let condition = Condition::IfVersion(&old);
        let written = block_on(self.write_to(resource, next, condition, control));
        if no_answer_is_an_error(written)?.is_err() {
            return Ok(false);
        }
        // As long as the new version is weak, no condition holds, and a refusal
        // would say nothing about the old one.
        if self.strong_version(name, control)?.is_none() {
            return Ok(false);
        }
        self.refuses(name, last, condition, control)
    }

    /// Whether the server refuses a write because of its condition, and leaves the
    /// file as it is.
    fn refuses(
        &mut self,
        name: &str,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<bool> {
        let resource = Resource::Beside(name);
        let written = block_on(self.write_to(resource, content, condition, control));
        let is_refused = no_answer_is_an_error(written)? == Err(TargetError::Changed);
        // A server that refuses and writes anyway has been seen by nobody, but the
        // question is cheap.
        Ok(is_refused && self.content(name, control)?.is_some_and(|it| it != content))
    }

    /// Writes a new file and makes sure that it is there.
    fn create(&mut self, name: &str, content: &[u8], control: &dyn Control) -> Result<()> {
        let resource = Resource::Beside(name);
        let condition = Condition::IfMissing;
        let written = block_on(self.write_to(resource, content, condition, control));
        match written {
            // There is no file with this name.
            Err(TargetError::Changed) => return Err(TargetError::Refused),
            result => result?,
        }
        if self.content(name, control)?.as_deref() == Some(content) {
            Ok(())
        } else {
            Err(TargetError::Refused)
        }
    }

    fn content(&mut self, name: &str, control: &dyn Control) -> Result<Option<Vec<u8>>> {
        const LIMIT: u64 = 1024;
        match self.load(Place::Beside(name), LIMIT, control) {
            Ok(content) => Ok(Some(content)),
            Err(TargetError::Missing) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn strong_version(&mut self, name: &str, control: &dyn Control) -> Result<Option<Version>> {
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                control.pause(BETWEEN_ATTEMPTS);
            }
            let look = self.look(Place::Beside(name), control)?;
            let Some(version) = look.and_then(|look| look.attributes.version) else {
                return Ok(None);
            };
            if version::is_condition(&version) {
                return Ok(Some(version));
            }
        }
        Ok(None)
    }
}

/// Separates the errors after which nothing can be found out any more from those
/// that are a result.
fn no_answer_is_an_error(result: Result<()>) -> Result<Result<()>> {
    match result {
        Err(
            error @ (TargetError::NotReachable
            | TargetError::Busy(_)
            | TargetError::Cancelled
            | TargetError::Unknown
            | TargetError::SignInRefused
            | TargetError::Certificate),
        ) => Err(error),
        result => Ok(result),
    }
}
