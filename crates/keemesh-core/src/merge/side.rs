//! The two versions that are merged.

use crate::error::Result;

/// One of the two versions that are merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// The first one, usually the one on this device.
    Local,
    /// The other one.
    Remote,
}

impl Side {
    pub(super) fn other(self) -> Self {
        match self {
            Side::Local => Side::Remote,
            Side::Remote => Side::Local,
        }
    }
}

/// Something of both sides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Both<T> {
    pub(super) local: T,
    pub(super) remote: T,
}

impl<T> Both<T> {
    pub(super) fn get(&self, side: Side) -> &T {
        match side {
            Side::Local => &self.local,
            Side::Remote => &self.remote,
        }
    }

    pub(super) fn as_ref(&self) -> Both<&T> {
        Both {
            local: &self.local,
            remote: &self.remote,
        }
    }

    pub(super) fn map<U>(self, mut change: impl FnMut(T) -> U) -> Both<U> {
        Both {
            local: change(self.local),
            remote: change(self.remote),
        }
    }

    pub(super) fn try_map<U>(self, mut change: impl FnMut(T) -> Result<U>) -> Result<Both<U>> {
        Ok(Both {
            local: change(self.local)?,
            remote: change(self.remote)?,
        })
    }

    pub(super) fn into_iter(self) -> impl Iterator<Item = T> {
        [self.local, self.remote].into_iter()
    }

    /// The side with the greater value. The local one if both are equal.
    pub(super) fn greater(&self) -> Side
    where
        T: Ord,
    {
        if self.remote > self.local {
            Side::Remote
        } else {
            Side::Local
        }
    }

    pub(super) fn is_same(&self) -> bool
    where
        T: PartialEq,
    {
        self.local == self.remote
    }
}
