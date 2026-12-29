//! What the user gives to unlock a database.

use std::{io, io::Read, path::Path};

use keemesh_core::{
    key::{CompositeKey, KeyComponent, KeyFile, MAX_KEY_FILE_SIZE, PasswordKey},
    secret::{SecretBytes, SecretText},
};

use crate::{
    error::{Error, Result},
    storage::open_only_file,
};

/// The content of a key file.
pub type KeyFileContent = SecretBytes;

/// What the user gives to unlock a database.
#[derive(Debug, Default)]
pub struct Credentials {
    /// The master password. `None` if the database has none, which is not the
    /// same as an empty one.
    pub password: Option<SecretText>,
    /// The content of the key file, see [`read_key_file`].
    pub key_file: Option<KeyFileContent>,
}

impl Credentials {
    /// Makes the composite key. The password and the key file are overwritten
    /// before the key is used for anything (SEC-45).
    pub(crate) fn into_key(self, is_new: bool) -> Result<CompositeKey> {
        let mut parts: Vec<Box<dyn KeyComponent>> = Vec::new();
        if let Some(password) = &self.password {
            parts.push(Box::new(PasswordKey::new(password)));
        }
        if let Some(content) = &self.key_file {
            let content = content.expose();
            parts.push(Box::new(if is_new {
                KeyFile::parse_for_new_key(content)?
            } else {
                KeyFile::parse(content)?
            }));
        }
        Ok(CompositeKey::new(parts)?)
    }
}

/// Reads a key file.
///
/// # Errors
///
/// [`Error::Read`], and [`Error::Core`] if there is no memory for it. A file
/// that is too large for a key file is not read to its end and refused when
/// the key is made.
pub fn read_key_file(path: &Path) -> Result<KeyFileContent> {
    let read = || {
        let file = open_only_file(path)?;
        let limit = MAX_KEY_FILE_SIZE + 1;
        let size = usize::try_from(file.metadata()?.len())
            .unwrap_or(limit)
            .min(limit);
        // The buffer never moves its content as long as the file does not
        // grow, and overwrites the old place if it has to.
        let mut content = SecretBytes::with_capacity(size)
            .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        let limit = u64::try_from(limit).unwrap_or(u64::MAX);
        io::copy(&mut file.take(limit), &mut content)?;
        Ok(content)
    };
    read().map_err(|error| Error::read(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keemesh_platform::testing::TestFolder;
    use std::fs::File;

    #[test]
    fn a_key_file_is_read() {
        let folder = TestFolder::new();
        let path = folder.path().join("key");
        for content in [&b""[..], b"invented key", &[7; 100_000]] {
            std::fs::write(&path, content).unwrap();
            assert_eq!(read_key_file(&path).unwrap().expose(), content);
        }
        let missing = read_key_file(&folder.path().join("missing"));
        assert_eq!(missing, Err(Error::Read(io::ErrorKind::NotFound)));
        let no_file = read_key_file(folder.path());
        assert_eq!(no_file, Err(Error::Read(io::ErrorKind::IsADirectory)));
    }

    #[test]
    fn a_huge_key_file_is_not_read_to_its_end() {
        let folder = TestFolder::new();
        let path = folder.path().join("key");
        let file = File::create(&path).unwrap();
        // Windows wants to have the space for it, although nothing is written.
        file.set_len(1 << 30).unwrap();
        let content = read_key_file(&path).unwrap();
        assert_eq!(content.len(), MAX_KEY_FILE_SIZE + 1);
        let credentials = Credentials {
            password: None,
            key_file: Some(content),
        };
        let error = credentials.into_key(false).unwrap_err();
        assert_eq!(error.code(), "key-file-too-large");
    }

    #[test]
    fn nothing_is_no_key() {
        let error = Credentials::default().into_key(false).unwrap_err();
        assert_eq!(error, Error::Core(keemesh_core::Error::NoKey));
        // An empty password is one.
        let empty = Credentials {
            password: Some(SecretText::default()),
            key_file: None,
        };
        assert!(empty.into_key(false).is_ok());
    }
}
