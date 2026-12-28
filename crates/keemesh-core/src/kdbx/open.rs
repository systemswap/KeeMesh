//! Opening a file.

use core::fmt;

use super::{
    blocks,
    compression::PayloadReader,
    header::{FileHeader, Legacy, RawHeader},
    header_hash,
    inner_header::{self, Attachment},
    keys::TransformedKey,
    limits::{Confirmed, LimitKind, Limits, check},
    reader::ByteReader,
    settings::Settings,
};
use crate::{
    crypto::{Control, InnerKey, NoControl, hmac_sha256_matches, sha256},
    error::{Damage, Error, FieldProblem, Result},
    key::CompositeKey,
    secret::SecretBytes,
    stack::leave_no_trace,
};

/// A file of which only the outer header has been read.
///
/// It borrows the bytes of the file, which the caller has read completely.
pub struct LockedFile<'a> {
    header: FileHeader,
    limits: Limits,
    /// The outer header as it stands in the file.
    header_bytes: &'a [u8],
    /// The HMAC of the outer header. KDBX 3.1 has none.
    header_hmac: Option<[u8; 32]>,
    /// Everything behind the header and its hashes.
    body: &'a [u8],
}

impl fmt::Debug for LockedFile<'_> {
    /// Leaves out the bytes of the file, which can be hundreds of megabytes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockedFile")
            .field("header", &self.header)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// A file that was opened.
#[derive(Debug)]
pub struct UnlockedFile {
    /// The settings for writing the file again.
    pub settings: Settings,
    /// The content.
    pub payload: Payload,
    /// What the user or the caller should know about the file.
    pub remarks: Remarks,
}

/// The content of a file.
#[derive(Debug)]
pub struct Payload {
    /// The XML document. The protected values in it are still encrypted with
    /// [`Payload::inner_key`] and encoded in Base64.
    pub xml: SecretBytes,
    /// The attachments in the order in which the document refers to them.
    /// Empty in KDBX 3.1, where they are part of the document.
    pub attachments: Vec<Attachment>,
    /// The key for the protected values.
    pub inner_key: InnerKey,
}

/// Observations that are no errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Remarks {
    /// The minor version is newer than those this program knows (KDBX-01).
    pub newer_version: bool,
    /// One of the headers contains something that this program does not know.
    /// It is kept and written back (KDBX-04).
    pub unknown_parts: bool,
    /// A file of version 3 does not contain the hash of its header, so a
    /// change of the header by somebody else would not be noticed. No file of
    /// 3.0 has one, and it can be missing in one of 3.1. Such a
    /// file should not be written over without asking (KDBX-19).
    pub header_hash_missing: bool,
    /// There is data behind the end of the content or in the closing field of
    /// the inner header. Nothing refers to it, and it is gone after the next
    /// save.
    pub trailing_data: bool,
}

impl<'a> LockedFile<'a> {
    /// Reads the outer header.
    ///
    /// In KDBX 4 the hash of the header is checked as well, so accidental
    /// damage is noticed before the user enters a password. This proves
    /// nothing about its origin.
    ///
    /// # Errors
    ///
    /// * [`Error::NotKdbx`], [`Error::KeePass1File`] or
    ///   [`Error::UnsupportedVersion`] if this is not a file for this
    ///   program,
    /// * [`Error::LimitExceeded`] if the file is too large,
    /// * [`Error::Damaged`] if the header is damaged,
    /// * [`Error::UnknownCipher`], [`Error::UnknownCompression`],
    ///   [`Error::UnknownKdf`], [`Error::KdfParameter`] or
    ///   [`Error::UnknownInnerStream`] if the file needs something that this
    ///   program cannot do.
    pub fn read(data: &'a [u8], limits: &Limits) -> Result<Self> {
        let size = super::compression::as_u64(data.len());
        check(LimitKind::FileSize, size, limits.file_size)?;
        let raw = RawHeader::split(data)?;
        let mut reader = ByteReader::new(data);
        let truncated = Error::Damaged(Damage::Header(FieldProblem::Truncated));
        let header_bytes = reader.bytes(raw.len()).ok_or(truncated.clone())?;
        let header_hmac = if raw.version().major == 3 {
            None
        } else {
            let hash = reader.array::<32>().ok_or(truncated.clone())?;
            if hash != sha256(&[header_bytes]) {
                return Err(Error::Damaged(Damage::HeaderHash));
            }
            Some(reader.array().ok_or(truncated)?)
        };
        Ok(Self {
            header: raw.interpret()?,
            limits: *limits,
            header_bytes,
            header_hmac,
            body: reader.rest(),
        })
    }

    /// The outer header.
    #[must_use]
    pub fn header(&self) -> &FileHeader {
        &self.header
    }

    /// Checks whether the cost of the key derivation is acceptable, without
    /// starting it.
    ///
    /// # Errors
    ///
    /// * [`Error::LimitExceeded`] if the cost is never accepted,
    /// * [`Error::ConfirmationNeeded`] if the user has to agree to a value
    ///   that `confirmed` does not contain.
    pub fn check(&self, confirmed: &Confirmed) -> Result<()> {
        self.limits.check_kdf(self.header.kdf(), confirmed)
    }

    /// Derives the key for this file. This is the expensive step, see
    /// [`crate::crypto::derive_key`] for progress and cancellation.
    ///
    /// # Errors
    ///
    /// The errors of [`LockedFile::check`] and [`TransformedKey::derive`]. A
    /// wrong key is not noticed here.
    pub fn derive_key(
        &self,
        key: &CompositeKey,
        confirmed: &Confirmed,
        control: &dyn Control,
    ) -> Result<TransformedKey> {
        self.check(confirmed)?;
        TransformedKey::derive(self.header.kdf(), key, control)
    }

    /// Derives the key and opens the file.
    ///
    /// # Errors
    ///
    /// The errors of [`LockedFile::derive_key`] and [`LockedFile::open`].
    pub fn unlock(
        &self,
        key: &CompositeKey,
        confirmed: &Confirmed,
        control: &dyn Control,
    ) -> Result<(UnlockedFile, TransformedKey)> {
        let key = self.derive_key(key, confirmed, control)?;
        Ok((self.open_with(&key, control)?, key))
    }

    /// Opens the file with a key that has been derived before.
    ///
    /// # Errors
    ///
    /// * [`Error::KeyDoesNotFit`] if the key was derived with another salt or
    ///   other parameters,
    /// * [`Error::WrongKey`] if it is not the key of this file,
    /// * [`Error::Damaged`] if the file is damaged,
    /// * [`Error::LimitExceeded`] if the content is too large,
    /// * [`Error::UnknownInnerStream`] if the protected values cannot be
    ///   read,
    /// * [`Error::OutOfMemory`].
    pub fn open(&self, key: &TransformedKey) -> Result<UnlockedFile> {
        self.open_with(key, &NoControl)
    }

    /// Like [`LockedFile::open`], and can be cancelled. A file that somebody
    /// with the key has made for this purpose can take minutes to unpack.
    /// Nothing is said about the progress.
    ///
    /// # Errors
    ///
    /// Those of [`LockedFile::open`], and [`Error::Cancelled`].
    pub fn open_with(&self, key: &TransformedKey, control: &dyn Control) -> Result<UnlockedFile> {
        leave_no_trace(|| self.unlock_payload(key, &[], control))
    }

    /// Like [`LockedFile::open`], for a file that was just written from these
    /// attachments. They are compared with those of the file while it is
    /// unpacked, and the result shares them.
    ///
    /// # Errors
    ///
    /// Those of [`LockedFile::open`], and [`Error::SaveNotProven`] if the
    /// content of an attachment is another one. A different number, size or
    /// mark is no error here.
    pub(crate) fn open_again(
        &self,
        key: &TransformedKey,
        attachments: &[Attachment],
    ) -> Result<UnlockedFile> {
        leave_no_trace(|| self.unlock_payload(key, attachments, &NoControl))
    }

    fn unlock_payload(
        &self,
        key: &TransformedKey,
        known: &[Attachment],
        control: &dyn Control,
    ) -> Result<UnlockedFile> {
        if !key.fits(self.header.kdf()) {
            return Err(Error::KeyDoesNotFit);
        }
        let (mut file, trailing_data) = match (&self.header.legacy, &self.header_hmac) {
            (Some(legacy), _) => self.open_3(key, legacy, control)?,
            (None, Some(hmac)) => self.open_4(key, hmac, known, control)?,
            // `read` always sets one of them.
            (None, None) => return Err(Error::Damaged(Damage::HeaderHash)),
        };
        // The HMAC or the start bytes have proven the key.
        file.settings.own_key = Some(key.mark());
        file.remarks.newer_version = self.header.version().is_newer();
        file.remarks.unknown_parts |= self.header.has_unknown_parts();
        file.remarks.trailing_data = trailing_data;
        Ok(file)
    }

    /// KDBX 4: header, blocks, cipher, compression, inner header, in this
    /// order. Nothing is decrypted before all of the file is authenticated.
    fn open_4(
        &self,
        key: &TransformedKey,
        hmac: &[u8; 32],
        known: &[Attachment],
        control: &dyn Control,
    ) -> Result<(UnlockedFile, bool)> {
        let seed = &self.header.master_seed;
        let hmac_keys = key.hmac_keys(seed);
        if !hmac_sha256_matches(&hmac_keys.header(), &[self.header_bytes], hmac) {
            return Err(Error::WrongKey);
        }
        let (mut data, behind_blocks) = blocks::join_authenticated(self.body, &hmac_keys)?;
        let payload_key = key.payload_key(seed);
        self.header
            .cipher()
            .decrypt(&payload_key, &self.header.iv, &mut data)?;

        let mut payload = self.payload_reader(&data).asking(control);
        let inner = inner_header::read(&mut payload, known)?;
        let xml = payload.rest()?;
        let trailing =
            !behind_blocks.is_empty() || inner.has_trailing_data || payload.has_trailing_data();
        let mut settings = self.header.settings()?;
        let remarks = Remarks {
            unknown_parts: inner.layout.has_unknown(),
            ..Remarks::default()
        };
        settings.inner_layout = inner.layout;
        let payload = Payload {
            xml,
            attachments: inner.attachments,
            inner_key: inner.key,
        };
        let file = UnlockedFile {
            settings,
            payload,
            remarks,
        };
        Ok((file, trailing))
    }

    /// KDBX 3.1: the payload is decrypted first, because everything that
    /// proves the key and the content lies inside.
    fn open_3(
        &self,
        key: &TransformedKey,
        legacy: &Legacy,
        control: &dyn Control,
    ) -> Result<(UnlockedFile, bool)> {
        let payload_key = key.payload_key(&self.header.master_seed);
        let cipher = self.header.cipher();
        let start = cipher.decrypt_start(&payload_key, &self.header.iv, self.body)?;
        if start.expose() != legacy.start_bytes.expose() {
            return Err(Error::WrongKey);
        }
        let mut data = SecretBytes::copy_of(self.body)?;
        cipher.decrypt(&payload_key, &self.header.iv, &mut data)?;
        let behind_blocks = blocks::join_hashed(&mut data, start.expose().len())?;

        let mut payload = self.payload_reader(&data).asking(control);
        let xml = payload.rest()?;
        let trailing = behind_blocks || payload.has_trailing_data();
        let has_hash = header_hash::matches(xml.expose(), self.header_bytes)?;
        let mut settings = self.header.settings()?;
        settings.is_header_proven = has_hash;
        let inner_key = &legacy.inner_key;
        let file = UnlockedFile {
            settings,
            payload: Payload {
                xml,
                attachments: Vec::new(),
                inner_key: InnerKey::from_file(
                    inner_key.algorithm(),
                    SecretBytes::copy_of(inner_key.stored().expose())?,
                ),
            },
            remarks: Remarks {
                header_hash_missing: !has_hash,
                ..Remarks::default()
            },
        };
        Ok((file, trailing))
    }

    fn payload_reader<'b>(&self, data: &'b SecretBytes) -> PayloadReader<'b> {
        PayloadReader::new(
            self.header.compression(),
            data.expose(),
            self.limits.payload,
        )
    }
}
