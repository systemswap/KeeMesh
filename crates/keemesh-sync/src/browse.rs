//! The way through the folders of a server to the file that becomes a target (9.4).
//!
//! A [target](crate::target::Target) knows only its own folder. Before there is
//! one, the user has to find the file, and for that every kind of server fills this
//! small interface.

use crate::target::{Control, Listed, Result};

/// A server whose folders can be looked at.
///
/// What is true for the [calls to a target](crate::target) is true here as well.
/// All calls belong to the same login: after
/// [`TargetError::SignInRefused`](crate::target::TargetError::SignInRefused) nothing
/// is sent any more (NET-24), and a protocol with sessions signs in again only if
/// the session has ended.
pub trait Browse: Send {
    /// What is in a folder, in any order.
    ///
    /// Every piece of `path` is the name of one folder in the one before it, as an
    /// earlier list has named it. Without any piece it is the place where the
    /// server begins, which can be a list of shares.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NoFolder`](crate::target::TargetError::NoFolder),
    /// * [`TargetError::NotAllowed`](crate::target::TargetError::NotAllowed), also
    ///   if the server does not say what it has,
    /// * [`TargetError::TooLarge`](crate::target::TargetError::TooLarge),
    /// * [`TargetError::Refused`](crate::target::TargetError::Refused) if a piece is
    ///   no name, before anything is sent,
    /// * the errors of the connection and of the login.
    fn list(&mut self, path: &[String], control: &dyn Control) -> Result<Vec<Listed>>;
}
