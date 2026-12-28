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
