//! Writing a file.

use core::fmt;

use super::{
    blocks,
    compression::{PayloadWriter, as_u64},
    header,
    inner_header::{self, Attachment},
    keys::TransformedKey,
    limits::{Confirmed, LimitKind, Limits, check},
    settings::Settings,
};
use crate::{
    crypto::{Cipher, NewInnerKey, hmac_sha256, random_bytes, sha256},
    error::{Error, Result},
    stack::leave_no_trace,
};

/// What is written into a file.
pub struct Content<'a> {
    /// The XML document. Its protected values are encrypted with the stream
    /// of [`Content::inner_key`] and encoded in Base64.
    pub xml: &'a [u8],
    /// The attachments in the order in which the document refers to them.
    pub attachments: &'a [Attachment],
    /// The key with which the protected values were encrypted. It is used up:
    /// every save needs a new one.
    pub inner_key: NewInnerKey,
}

impl fmt::Debug for Content<'_> {
    /// Leaves out the document: only some of its values are encrypted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content")
            .field("attachments", &self.attachments)
            .field("inner_key", &self.inner_key)
            .finish_non_exhaustive()
    }
}

/// Writes a file of KDBX 4 with the minor version from the settings.
///
/// Master seed, initialisation vector and the key of the protected values are
/// new every time. The salt of the key derivation is the one in the settings.
/// An ordinary save reuses it together with the key that is at hand, so it
/// costs no derivation; the payload is encrypted with another key all the
/// same, because the master seed goes into it. When the master password, the
/// key file or the parameters of the key derivation change, the caller gets a
/// new salt and a new key from [`Settings::renew_key`] first.
///
/// # Errors
///
/// * [`Error::VersionNotWritable`] if the settings name another major version
///   than 4,
/// * [`Error::KeyDoesNotFit`] if the key does not belong to the settings, see
///   [`Settings::is_own_key`],
/// * [`Error::KdfParameter`] or [`Error::LimitExceeded`] if this program
///   could not open the file again with the same limits,
/// * [`Error::Damaged`] with the number of the field if the public custom
///   data in the settings could not be read again,
/// * [`Error::OutOfMemory`] and [`Error::NoRandomNumbers`].
pub fn save(
    content: Content<'_>,
    settings: &Settings,
    key: &TransformedKey,
    limits: &Limits,
) -> Result<Vec<u8>> {
    leave_no_trace(|| write(content, settings, key, limits))
}

fn write(
    content: Content<'_>,
    settings: &Settings,
    key: &TransformedKey,
    limits: &Limits,
) -> Result<Vec<u8>> {
    if !settings.is_own_key(key) {
        return Err(Error::KeyDoesNotFit);
    }
    settings.kdf.validate()?;
    // Whoever has chosen the values has agreed to them. Only what is never
    // accepted has to be refused here.
    match limits.check_kdf(&settings.kdf, &Confirmed::nothing()) {
        Err(Error::ConfirmationNeeded(_)) => {}
        other => other?,
    }

    let master_seed = random_bytes::<32>()?;
    let iv = random_iv(settings.cipher)?;
    let mut file = header::write(settings, &master_seed, &iv)?;

    let attachments = content.attachments.iter().map(|one| one.data().len());
    let len = attachments.fold(content.xml.len(), usize::saturating_add);
    let mut payload = PayloadWriter::new(settings.compression, len);
    let inner_key = content.inner_key.inner();
    inner_header::write(
        &mut payload,
        &settings.inner_layout,
        inner_key,
        content.attachments,
    )?;
    payload.write(content.xml)?;
    check(LimitKind::Payload, payload.unpacked(), limits.payload)?;
    let mut data = payload.finish()?;
    let payload_key = key.payload_key(&master_seed);
    settings.cipher.encrypt(&payload_key, &iv, &mut data)?;

    let hmac_keys = key.hmac_keys(&master_seed);
    let hash = sha256(&[&file]);
    let hmac = hmac_sha256(&hmac_keys.header(), &[&file]);
    file.extend(hash);
    file.extend(hmac);
    blocks::split_authenticated(&mut file, data.expose(), &hmac_keys, limits.file_size)?;
    debug_assert!(as_u64(file.len()) <= limits.file_size);
    Ok(file)
}

fn random_iv(cipher: Cipher) -> Result<Vec<u8>> {
    let mut iv = random_bytes::<16>()?.to_vec();
    iv.truncate(cipher.iv_len());
    Ok(iv)
}
