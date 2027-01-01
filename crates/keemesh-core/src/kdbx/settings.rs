//! Everything besides the content that is needed to write a file.

use super::{
    compression::Compression,
    dictionary::VariantDictionary,
    header::{FormatVersion, Layout},
    inner_header::InnerLayout,
    keys::{KeyMark, TransformedKey},
};
use crate::{
    crypto::{Argon2, Argon2Variant, Argon2Version, Cipher, Control, KdfParams},
    error::Result,
    key::CompositeKey,
};

/// Fields of a header that this program does not know, with their numbers, in
/// the order of the file.
pub(crate) type UnknownFields<'f> = Vec<(u8, &'f [u8])>;

/// The settings of a file.
///
/// They come from the file that was read, so that a save keeps what the user
/// or another program has chosen (KDBX-02), and can be changed before saving.
/// Fields of the headers that this program does not know are part of them and
/// are written back unchanged (KDBX-04).
#[derive(Debug, Clone)]
pub struct Settings {
    /// The version that is written. Only the major version 4 can be written;
    /// for a file that was read as 3.1 the caller sets 4.0 or 4.1 here.
    pub version: FormatVersion,
    /// The cipher of the payload.
    pub cipher: Cipher,
    /// The compression of the payload.
    pub compression: Compression,
    /// The key derivation with its salt. If it is changed, the key has to be
    /// derived again, see [`Settings::renew_key`].
    pub kdf: KdfParams,
    /// Data that other programs store readable without a key.
    pub public_custom_data: Option<VariantDictionary>,
    pub(super) layout: Layout,
    pub(super) inner_layout: InnerLayout,
    /// See [`Settings::is_header_proven`].
    pub(super) is_header_proven: bool,
    /// See [`Settings::is_own_key`].
    pub(super) own_key: Option<KeyMark>,
}

impl Settings {
    /// The settings for a new database (KDBX-06): AES-256, GZip, Argon2id
    /// with 64 MiB, two iterations and two lanes. The salt is new.
    ///
    /// The version is 4.0, which every program for KDBX 4 can read. The
    /// caller sets 4.1 if the content needs it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRandomNumbers`] if the operating system gives none.
    pub fn for_new_database() -> Result<Self> {
        let kdf = KdfParams::Argon2(Argon2 {
            variant: Argon2Variant::Id,
            version: Argon2Version::V13,
            salt: Vec::new(),
            memory: 64 << 20,
            iterations: 2,
            parallelism: 2,
            secret_key: None,
            associated_data: None,
        });
        Ok(Self {
            version: FormatVersion::V4_0,
            cipher: Cipher::Aes256,
            compression: Compression::GZip,
            kdf: kdf.with_new_salt()?,
            public_custom_data: None,
            layout: Layout::default(),
            inner_layout: InnerLayout::default(),
            is_header_proven: true,
            own_key: None,
        })
    }

    /// Whether the settings come from a header that somebody with the key
    /// has written.
    ///
    /// Only a file of version 3.1 can lack the proof, see
    /// [`super::Remarks::header_hash_missing`]. Its content may have been
    /// decrypted wrongly without anybody noticing, so [`crate::file::save`]
    /// does not write it.
    #[must_use]
    pub fn is_header_proven(&self) -> bool {
        self.is_header_proven
    }

    /// Whether this is the key that belongs to these settings: the one that
    /// has opened the file from which they come, or the last one from
    /// [`Settings::renew_key`].
    ///
    /// A key that was derived from a wrong password fits the salt and the
    /// parameters just as well. A file that was saved with it would be closed
    /// to everybody who has the right password, so [`super::save`] accepts no
    /// other key than this one.
    #[must_use]
    pub fn is_own_key(&self, key: &TransformedKey) -> bool {
        key.fits(&self.kdf) && self.own_key.as_ref() == Some(&key.mark())
    }

    /// The same settings for another version of the format.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`]: fields of the header can have hundreds of
    /// MiB.
    pub(crate) fn for_version(&self, version: FormatVersion) -> Result<Self> {
        let public_custom_data = self.public_custom_data.as_ref();
        Ok(Self {
            version,
            cipher: self.cipher,
            compression: self.compression,
            kdf: self.kdf.copy()?,
            public_custom_data: public_custom_data
                .map(VariantDictionary::copy)
                .transpose()?,
            layout: self.layout.copy()?,
            inner_layout: self.inner_layout.clone(),
            is_header_proven: self.is_header_proven,
            own_key: self.own_key.clone(),
        })
    }

    /// Takes over the key derivation of other settings, with its salt and with
    /// the mark of the key that belongs to it. The derived key of the other
    /// file is the right one from now on.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn take_key_derivation_of(&mut self, other: &Self) -> Result<()> {
        self.kdf = other.kdf.copy()?;
        self.own_key.clone_from(&other.own_key);
        Ok(())
    }

    /// The fields of the outer and the inner header that this program does not
    /// know, with their numbers.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn unknown_fields(&self) -> Result<[UnknownFields<'_>; 2]> {
        let outer = self.layout.unknown_fields()?;
        Ok([outer, self.inner_layout.unknown_fields()?])
    }

    /// Replaces the fields that this program does not know.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn set_unknown_fields(&mut self, fields: [&[(u8, &[u8])]; 2]) -> Result<()> {
        let [outer, inner] = fields;
        self.inner_layout.set_unknown_fields(inner)?;
        self.layout.set_unknown_fields(outer)
    }

    /// Draws a new salt and derives the key for it.
    ///
    /// This is needed when the master password, the key file or the
    /// parameters in [`Settings::kdf`] have changed, and only then: an
    /// ordinary save uses the key at hand and keeps the salt (KDBX-13a).
    ///
    /// The settings stay as they are if anything fails, so that the key at
    /// hand still belongs to them.
    ///
    /// # Errors
    ///
    /// The errors of [`TransformedKey::derive`] and
    /// [`crate::Error::NoRandomNumbers`].
    pub fn renew_key(
        &mut self,
        key: &CompositeKey,
        control: &dyn Control,
    ) -> Result<TransformedKey> {
        let kdf = self.kdf.with_new_salt()?;
        let transformed = TransformedKey::derive(&kdf, key, control)?;
        self.kdf = kdf;
        self.own_key = Some(transformed.mark());
        Ok(transformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        crypto::{AesKdf, NoControl},
        file,
        kdbx::{Limits, LockedFile, VariantValue},
        key::PasswordKey,
        merge::{FileSettings, merge_settings},
        model::{Database, Group, Meta, Time},
        secret::SecretText,
    };

    /// Nothing here is as in the settings of a new database. Every setting is
    /// named, so that a new one gets a value as well.
    fn unusual() -> (Settings, TransformedKey) {
        let mut public_custom_data = VariantDictionary::new();
        public_custom_data.set("Example", VariantValue::Bool(true));
        let mut settings = Settings {
            version: FormatVersion::V4_0,
            cipher: Cipher::ChaCha20,
            compression: Compression::None,
            kdf: KdfParams::Aes(AesKdf {
                salt: [0; 32],
                rounds: 1,
            }),
            public_custom_data: Some(public_custom_data),
            layout: Layout::default(),
            inner_layout: InnerLayout::default(),
            is_header_proven: true,
            own_key: None,
        };
        let password = PasswordKey::new(&SecretText::from("example".to_owned()));
        let key = CompositeKey::new(vec![Box::new(password)]).unwrap();
        let key = settings.renew_key(&key, &NoControl).unwrap();
        (settings, key)
    }

    /// All settings as a text, also those that this test does not know. The
    /// order of the fields in the file is none of them.
    fn shown(settings: &Settings) -> String {
        let mut settings = settings.clone();
        settings.layout = Layout::default();
        settings.inner_layout = InnerLayout::default();
        format!("{settings:?}")
    }

    /// A save, another version and a merge each put new settings together. A
    /// setting that is forgotten there would be gone without a word, because
    /// the proof of a save compares only the content (KDBX-02, SYNC-20a).
    #[test]
    fn no_setting_gets_lost_on_the_way() {
        let (settings, key) = unusual();
        let expected = shown(&settings);

        let database = Database::new(Group::new("Example").unwrap());
        let saved = file::save(&database, &settings, &key, &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&saved, &Limits::DESKTOP).unwrap();
        let opened = file::open(&locked, &key, &Limits::DESKTOP).unwrap();
        assert_eq!(shown(&opened.settings), expected);

        let same_version = settings.for_version(settings.version).unwrap();
        assert_eq!(shown(&same_version), expected);

        let (old, mut new) = (Meta::default(), Meta::default());
        new.settings_changed = Time::from_seconds(1).into();
        let local = FileSettings {
            settings: &Settings::for_new_database().unwrap(),
            meta: &old,
        };
        let remote = FileSettings {
            settings: &settings,
            meta: &new,
        };
        let merged = merge_settings(local, remote).unwrap();
        assert_eq!(shown(&merged.settings), expected);
        assert!(!merged.is_remote_changed);
    }
}
