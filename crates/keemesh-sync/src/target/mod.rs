//! The common interface of all sync targets.
//!
//! A target is one file in one folder, wherever that is. It knows its address
//! and how to sign in, but nothing of databases. The procedure knows databases,
//! but nothing of protocols: it asks what the target can do and how the file
//! looks, and decides from that.
//!
//! # What an implementation has to guarantee
//!
//! * Every call blocks until its result is known, until nothing has moved for as
//!   long as the target allows (SYNC-05), or until [`Control::is_cancelled`] says
//!   so.
//! * **Before or after sending.** Every error but [`TargetError::Unknown`] means
//!   that the target is as before and stays so. If a request that changes
//!   something was sent and no answer to it came, the error is
//!   [`TargetError::Unknown`], also after a cancellation: the target can still
//!   carry it out, even much later (SYNC-29b).
//! * After [`TargetError::Unknown`] the next call uses a new connection. If the
//!   protocol can end the old session, it does so first.
//! * One call signs in once at most. A refused login is
//!   [`TargetError::SignInRefused`] and is never tried again (NET-24).
//! * No error, no name in a result and no `Debug` output contains an address or
//!   a text of a library.
//!
//! [`Control::is_cancelled`]: keemesh_core::crypto::Control::is_cancelled

mod attributes;
mod error;
mod moment;

use std::time::Duration;

pub use attributes::{
    Attributes, CLOCKS_MAY_PART, Look, RENAMED_WITHIN, SETTLED_AFTER, Version, WRITTEN_BEFORE,
};
pub use error::TargetError;
pub use moment::Moment;

/// The result of a call to a target.
pub type Result<T> = core::result::Result<T, TargetError>;

/// The connection of a sync to the rest of the program.
///
/// It is the one of a key derivation as well, because opening a file can need
/// one.
pub trait Control: keemesh_core::crypto::Control {
    /// The time by the clock of this device.
    fn now(&self) -> Moment;

    /// The time since any fixed moment, by a clock that nobody sets and that goes
    /// on while the device sleeps.
    ///
    /// The clock of the usual timers stands still during sleep on many systems.
    /// With it, a file could wait for hours without anybody noticing.
    fn uptime(&self) -> Duration;

    /// Waits. Returns early if the sync was cancelled.
    fn pause(&self, duration: Duration);
}

/// A file at a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place<'a> {
    /// The database.
    Database,
    /// The file with this name in the folder of the database.
    Beside(&'a str),
}

/// A folder at a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Folder {
    /// The one in which the database lies.
    OfDatabase,
}

/// What has to be so for a write to happen.
///
/// The target checks it itself, in one step with the write. An implementation
/// that cannot do that for a condition must not take a look first and then
/// write: the procedure does this where it is right, and knows about the gap.
#[derive(Debug, Clone, Copy)]
pub enum Condition<'a> {
    /// There is no file with this name. Every target can check this.
    IfMissing,
    /// The file still has this version. Only for a target that
    /// [checks versions](Capabilities::checks_versions).
    IfVersion(&'a Version),
    /// None: whatever is there is overwritten, even a version that nobody has
    /// seen. Only for a target that the user has set up to be overwritten
    /// directly, because it cannot rename files (SYNC-26b).
    OverwriteUnseen,
}

/// What happens to a file that has the new name already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    /// It stays, and the renaming ends with [`TargetError::Changed`].
    Keep,
    /// The renamed file takes its place, in one step.
    Replace,
}

/// What a target can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// Whether it carries out a write with [`Condition::IfVersion`] itself.
    /// Whether it also supplies a version is up to each [`Look`].
    pub checks_versions: bool,
    /// Whether the database may be written in its place, with a condition. This is
    /// right if the old file stays as it was when the connection breaks in the
    /// middle of the new one. It is also right if the target would lose something
    /// else with every new file that takes the place of the old one. If not, the
    /// new file is written beside the old one first (SYNC-26).
    pub writes_in_place: bool,
    /// Whether it can be written at all, as far as this is known beforehand.
    pub is_writable: bool,
    /// Whether every file beside the database has to have the same extension. Some
    /// servers allow no other ones, and some answer for a file with an extension
    /// that they do not know with another one of a similar name.
    pub needs_extension: bool,
}

/// The files and folders in a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// All of them, in any order.
    pub items: Vec<Listed>,
    /// The time by the clock of the target when the list was made.
    pub clock: Option<Moment>,
}

/// A file or a folder in a [`Listing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The name without the folder.
    pub name: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// The size in bytes.
    pub size: Option<u64>,
    /// When it was changed last, by the clock of the target.
    pub modified: Option<Moment>,
}

/// A file somewhere else with which the database is kept in sync.
///
/// The [documentation of the module](self) says what every implementation has to
/// guarantee.
pub trait Target {
    /// The name of the file, for the names of the files beside it. If the
    /// target allows names that are no text, it is similar and always the same.
    fn name(&self) -> &str;

    /// What the target can do.
    fn capabilities(&self) -> Capabilities;

    /// How a file looks from outside, or `None` if the folder is there but the
    /// file is not.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NoFolder`] if the folder is not there either, for
    ///   example because its drive is not connected. That must not look like a
    ///   file that somebody has deleted,
    /// * the errors of the connection.
    fn look(&mut self, place: Place<'_>, control: &dyn Control) -> Result<Option<Look>>;

    /// The content of a file.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Missing`],
    /// * [`TargetError::TooLarge`] as soon as it is known that the file has more
    ///   than `limit` bytes, whatever the target has said about its size before,
    /// * [`TargetError::NotReachable`] if less arrives than was announced,
    /// * the other errors of the connection.
    fn load(&mut self, place: Place<'_>, limit: u64, control: &dyn Control) -> Result<Vec<u8>>;

    /// Writes a whole file.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Changed`] if the condition does not hold,
    /// * [`TargetError::NotAllowed`], [`TargetError::Full`],
    /// * [`TargetError::Unknown`], also if a part of the content may have been
    ///   written,
    /// * the errors of the connection.
    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()>;

    /// Gives a file another name in the same folder, in one step.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Missing`] if there is no such file,
    /// * [`TargetError::Changed`] if there is a file with the new name and it is
    ///   to be kept,
    /// * [`TargetError::CannotRename`],
    /// * [`TargetError::NotAllowed`],
    /// * [`TargetError::Unknown`] and the errors of the connection.
    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()>;

    /// Deletes a file.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Missing`] if there is no such file. The procedure relies
    ///   on the difference between that and success,
    /// * [`TargetError::NotAllowed`],
    /// * [`TargetError::Unknown`] and the errors of the connection.
    fn delete(&mut self, place: Place<'_>, control: &dyn Control) -> Result<()>;

    /// What is in a folder.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NoFolder`],
    /// * the other errors of the connection.
    fn list(&mut self, folder: Folder, control: &dyn Control) -> Result<Listing>;
}
