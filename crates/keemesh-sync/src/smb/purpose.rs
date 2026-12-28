//! What a file is opened for, and what that means for everybody else.

use smb2::{
    msg::create::{CreateDisposition, ShareAccess},
    types::flags::FileAccessMask,
};

/// Nobody may do anything with the file at the same time.
const NOBODY: u32 = 0;
/// Others may read, write, rename and delete it.
const EVERYBODY: u32 =
    ShareAccess::FILE_SHARE_READ | ShareAccess::FILE_SHARE_WRITE | ShareAccess::FILE_SHARE_DELETE;

/// What a file or folder is opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// To see how a file looks. This works whatever others do with it.
    Look,
    /// To read a file. Nobody can write it in the meantime, so that no mixture of
    /// two versions is read. It can be replaced, and what is read stays the old
    /// one then.
    Read,
    /// To write a new file. There must be none with this name.
    Create,
    /// To write a file whatever is there.
    Overwrite,
    /// To rename a file.
    Rename,
    /// To delete a file. Nobody else may have it open: then it would only vanish
    /// some time later, and an earlier request could still rename it.
    Delete,
    /// To see whether a folder is there.
    Folder,
    /// To see what is in a folder.
    List,
}

impl Purpose {
    /// What is done with the file.
    pub(super) fn access(self) -> u32 {
        use FileAccessMask as Access;
        Access::FILE_READ_ATTRIBUTES
            | match self {
                Self::Look | Self::Folder => 0,
                Self::Read | Self::List => Access::FILE_READ_DATA,
                // A new file can be taken back if there is no space for all of it.
                Self::Create => Access::FILE_WRITE_DATA | Access::FILE_APPEND_DATA | Access::DELETE,
                Self::Overwrite => Access::FILE_WRITE_DATA | Access::FILE_APPEND_DATA,
                Self::Rename | Self::Delete => Access::DELETE,
            }
    }

    /// What others may do with it at the same time.
    pub(super) fn sharing(self) -> u32 {
        match self {
            Self::Look | Self::Folder | Self::List | Self::Rename => EVERYBODY,
            Self::Read => ShareAccess::FILE_SHARE_READ | ShareAccess::FILE_SHARE_DELETE,
            Self::Create | Self::Overwrite | Self::Delete => NOBODY,
        }
    }

    pub(super) fn disposition(self) -> CreateDisposition {
        match self {
            Self::Create => CreateDisposition::FileCreate,
            Self::Overwrite => CreateDisposition::FileOpenIf,
            _ => CreateDisposition::FileOpen,
        }
    }

    /// Whether the request itself can change something.
    pub(super) fn changes(self) -> bool {
        matches!(self, Self::Create | Self::Overwrite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody writes a file while it is read, and nobody has one open that is
    /// deleted.
    #[test]
    fn what_others_may_do_at_the_same_time() {
        use Purpose::{Create, Delete, Look, Overwrite, Read, Rename};
        for (purpose, read, write, delete) in [
            (Look, true, true, true),
            (Read, true, false, true),
            (Rename, true, true, true),
            (Create, false, false, false),
            (Overwrite, false, false, false),
            (Delete, false, false, false),
        ] {
            let may = |what| purpose.sharing() & what != 0;
            assert_eq!(may(ShareAccess::FILE_SHARE_READ), read, "{purpose:?}");
            assert_eq!(may(ShareAccess::FILE_SHARE_WRITE), write, "{purpose:?}");
            assert_eq!(may(ShareAccess::FILE_SHARE_DELETE), delete, "{purpose:?}");
        }
    }
}
