//! The credential manager of Windows.
//!
//! It keeps a secret encrypted with the password of the user, and only programs of the
//! same user can ask for it. An entry of this program is called "KeeMesh" and has a random
//! identifier. Whoever looks into the list sees neither the server nor the user it
//! belongs to.
//!
//! The store is open as long as the user is signed in, so nobody is ever asked for
//! anything.

use std::{ptr, slice};

use keemesh_core::{
    model::Uuid,
    secret::{SecretBytes, SecretText},
};
use windows::{
    Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
            CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
        },
    },
    core::{Error, PCWSTR, PWSTR},
};

use crate::{Asking, SecretStore, SecretStoreError};

/// What every entry of this program is called.
const LABEL: &str = "KeeMesh";

type Result<T> = core::result::Result<T, SecretStoreError>;

/// The credential manager.
#[derive(Debug)]
pub(crate) struct CredentialManager;

impl SecretStore for CredentialManager {
    /// The system refuses a secret of more than 2560 bytes.
    fn store(&self, id: Uuid, secret: &SecretText) -> Result<()> {
        let mut name = name(id);
        let secret = secret.expose().as_bytes();
        let size = u32::try_from(secret.len());
        let size = size.ok().filter(|it| *it <= CRED_MAX_CREDENTIAL_BLOB_SIZE);
        let size = size.ok_or(SecretStoreError::Unavailable)?;
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            CredentialBlobSize: size,
            CredentialBlob: secret.as_ptr().cast_mut(),
            // It stays on this computer, also if the user has a profile for several ones.
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..CREDENTIALW::default()
        };
        // SAFETY: The name ends with a zero, and the size is that of the secret. Both
        // live until the end of the call, which only reads them.
        #[allow(unsafe_code)]
        unsafe { CredWriteW(&raw const credential, 0) }.map_err(|_| SecretStoreError::Unavailable)
    }

    fn fetch(&self, id: Uuid, _: Asking) -> Result<Option<SecretText>> {
        let name = name(id);
        let mut found = ptr::null_mut();
        // SAFETY: The name ends with a zero, and there is a place for the answer.
        #[allow(unsafe_code)]
        let result = unsafe {
            CredReadW(
                PCWSTR(name.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &raw mut found,
            )
        };
        if let Err(error) = result {
            return if is_missing(&error) {
                Ok(None)
            } else {
                Err(SecretStoreError::Unavailable)
            };
        }
        // SAFETY: After success there is a structure that belongs to the caller. Its
        // secret has this size, or there is none. Nobody uses it after the end.
        #[allow(unsafe_code)]
        let secret = unsafe {
            let secret = (*found).CredentialBlob;
            let size = usize::try_from((*found).CredentialBlobSize).unwrap_or_default();
            let copy = if secret.is_null() {
                SecretBytes::copy_of(&[])
            } else {
                let copy = SecretBytes::copy_of(slice::from_raw_parts(secret, size));
                // The system does not overwrite what it gets back.
                for at in 0..size {
                    secret.add(at).write_volatile(0);
                }
                copy
            };
            CredFree(found.cast_const().cast());
            copy
        };
        let secret = secret.map_err(|_| SecretStoreError::Unavailable)?;
        Ok(SecretText::from_utf8(secret))
    }

    fn delete(&self, id: Uuid) -> Result<()> {
        let name = name(id);
        // SAFETY: The name ends with a zero and lives until the end of the call.
        #[allow(unsafe_code)]
        match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Err(error) if !is_missing(&error) => Err(SecretStoreError::Unavailable),
            _ => Ok(()),
        }
    }
}

fn is_missing(error: &Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

/// The name of an entry, with a zero at the end.
fn name(id: Uuid) -> Vec<u16> {
    let id: String = id.as_bytes().iter().map(|it| format!("{it:02x}")).collect();
    format!("{LABEL}:{id}\0").encode_utf16().collect()
}

/// The entries are those of the user who runs the tests, so they are taken away again.
#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Uuid = Uuid::from_bytes([0xE1; 16]);
    const TWO: Uuid = Uuid::from_bytes([0xE2; 16]);

    struct TakeAway;

    impl Drop for TakeAway {
        fn drop(&mut self) {
            for id in [ONE, TWO] {
                let _ = CredentialManager.delete(id);
            }
        }
    }

    fn fetch(id: Uuid) -> Option<String> {
        let found = CredentialManager.fetch(id, Asking::Never).unwrap();
        found.map(|secret| secret.expose().to_owned())
    }

    #[test]
    fn a_secret_is_kept_until_it_is_deleted() {
        let _take_away = TakeAway;
        let secret = |text: &str| SecretText::from(text.to_owned());
        assert_eq!(fetch(ONE), None);
        CredentialManager.delete(ONE).unwrap();
        for text in ["invented", "\u{E9}\u{1F511} \0 \"", ""] {
            CredentialManager.store(ONE, &secret(text)).unwrap();
            assert_eq!(fetch(ONE).as_deref(), Some(text));
        }
        CredentialManager.store(TWO, &secret("other")).unwrap();
        CredentialManager.delete(ONE).unwrap();
        assert_eq!((fetch(ONE), fetch(TWO)), (None, Some("other".to_owned())));
        // The old one stays if the new one is not possible.
        let long = CredentialManager.store(TWO, &secret(&"a".repeat(3000)));
        assert_eq!(long, Err(SecretStoreError::Unavailable));
        assert_eq!(fetch(TWO).as_deref(), Some("other"));
    }

    #[test]
    #[allow(unsafe_code)]
    fn an_entry_says_nothing_and_stays_on_the_computer() {
        const ID: Uuid = Uuid::from_bytes([0xE3; 16]);
        let secret = SecretText::from("invented".to_owned());
        CredentialManager.store(ID, &secret).unwrap();
        let name = name(ID);
        let mut found = ptr::null_mut();
        // SAFETY: As in `fetch`. All texts end with a zero, or there is none.
        unsafe {
            CredReadW(
                PCWSTR(name.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &raw mut found,
            )
            .unwrap();
            let entry = &*found;
            let text = |text: PWSTR| {
                if text.is_null() {
                    String::new()
                } else {
                    text.to_string().unwrap()
                }
            };
            let texts = [entry.Comment, entry.TargetAlias, entry.UserName].map(text);
            let (name, persist) = (text(entry.TargetName), entry.Persist);
            CredFree(found.cast_const().cast());
            CredentialManager.delete(ID).unwrap();
            assert_eq!(name, format!("KeeMesh:{}", "e3".repeat(16)));
            assert_eq!(texts, ["", "", ""]);
            assert_eq!(persist, CRED_PERSIST_LOCAL_MACHINE);
        }
    }
}
