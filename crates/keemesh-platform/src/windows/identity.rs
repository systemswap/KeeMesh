//! Which user a program or a part of the system belongs to.
//!
//! Users are compared by the text of their security identifier, such as
//! `S-1-5-21-1004336348-1177238915-682003330-1001`.

use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL},
        Security::{
            Authorization::ConvertSidToStringSidW, GetSecurityDescriptorOwner, GetTokenInformation,
            OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER,
            TokenUser,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{BOOL, Owned, PWSTR},
};

use super::{access_list::security_of, system_error};

/// The user who runs this program.
///
/// # Errors
///
/// The errors of the system.
pub(super) fn own_user() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: The first handle stands for this process and needs not be closed. The second
    // one belongs to nobody else and is closed once, with `token`.
    #[allow(unsafe_code)]
    let token = unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token).map_err(system_error)?;
        OwnedHandle::from_raw_handle(token.0)
    };
    let token = HANDLE(token.as_raw_handle());
    let mut size = 0;
    // SAFETY: The handle is open. Without a place, the system only tells the size.
    #[allow(unsafe_code)]
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &raw mut size) };
    // In steps of eight bytes, because there is a pointer in the structure.
    let room = usize::try_from(size)
        .unwrap_or(0)
        .max(size_of::<TOKEN_USER>());
    let mut place = vec![0_u64; room.div_ceil(8)];
    let start = place.as_mut_ptr();
    // SAFETY: As above, and the place has room for `size` bytes. After a success there is the
    // structure of this class at its beginning, and its pointer leads into the same place,
    // which lives until the end of the function.
    #[allow(unsafe_code)]
    unsafe {
        GetTokenInformation(token, TokenUser, Some(start.cast()), size, &raw mut size)
            .map_err(system_error)?;
        text_of((*start.cast::<TOKEN_USER>()).User.Sid)
    }
}

/// The user to whom something in the system belongs, by its handle. Only the system and
/// administrators can make somebody the owner who is not.
///
/// # Errors
///
/// The errors of the system.
pub(super) fn owner_of(thing: &impl AsRawHandle) -> io::Result<String> {
    let mut descriptor = security_of(HANDLE(thing.as_raw_handle()), OWNER_SECURITY_INFORMATION)?;
    let (mut owner, mut is_default) = (PSID::default(), BOOL::default());
    let place = PSECURITY_DESCRIPTOR(descriptor.as_mut_ptr().cast());
    // SAFETY: The descriptor came from the system and nobody has changed it. The identifier is
    // in it, so it lives until the end of the function.
    #[allow(unsafe_code)]
    unsafe {
        GetSecurityDescriptorOwner(place, &raw mut owner, &raw mut is_default)
            .map_err(system_error)?;
        if owner.is_invalid() {
            return Err(io::ErrorKind::NotFound.into());
        }
        text_of(owner)
    }
}

/// The text of a security identifier.
///
/// # Safety
///
/// The pointer leads to a valid one.
#[allow(unsafe_code)]
unsafe fn text_of(user: PSID) -> io::Result<String> {
    let mut text = PWSTR(null_mut());
    // SAFETY: The identifier is valid. The system returns a text that ends with a zero and
    // belongs to the caller. It is copied and then given back once, by `_text`.
    unsafe {
        ConvertSidToStringSidW(user, &raw mut text).map_err(system_error)?;
        let _text = Owned::new(HLOCAL(text.0.cast()));
        text.to_string()
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::testing::TestFolder;

    #[test]
    fn a_user_has_an_identifier() {
        let user = own_user().unwrap();
        assert!(user.starts_with("S-1-5-"), "{user}");
        assert_eq!(own_user().unwrap(), user);
    }

    #[test]
    fn a_file_has_an_owner() {
        let folder = TestFolder::new();
        let file = File::create(folder.path().join("file")).unwrap();
        // For an administrator, this can be the group of them.
        assert!(owner_of(&file).unwrap().starts_with("S-1-5-"));
    }
}
