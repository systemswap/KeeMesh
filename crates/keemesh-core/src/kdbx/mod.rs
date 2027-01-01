//! The file layer: the bytes of a KDBX file on one side, its settings, the
//! decrypted XML document and the attachments on the other.
//!
//! The layer follows the "KDBX File Format Specification" for version 4.1 by
//! the author of KeePass, and its predecessors for reading 4.0 and 3.1
//! (KDBX-01, KDBX-19). It knows nothing of what the XML says. The only
//! exception is the hash of the header, which KDBX 3.1 keeps there.
//!
//! # Opening
//!
//! 1. [`LockedFile::read`] reads the outer header. No key is needed and
//!    nothing costly happens; version, cipher, key derivation and public
//!    custom data are known afterwards.
//! 2. [`LockedFile::check`] compares the cost of the key derivation with the
//!    [`Limits`] and says whether the user has to agree first.
//! 3. [`LockedFile::unlock`] derives the key and opens the file, or
//!    [`LockedFile::open`] opens it with a key that was derived before.
//!
//! Until the key is proven, every value in the header may come from an
//! attacker. Every size is compared with the data that is there and with the
//! limits before memory is requested for it (KDBX-07).
//!
//! # Saving
//!
//! [`save()`] writes a file from the [`Settings`], the content and a derived
//! key. Every save draws a new master seed, a new initialisation vector and,
//! through [`crate::crypto::NewInnerKey`], a new key for the protected
//! values. The salt of the key derivation stays, and so does the derived key,
//! until the master key or the parameters of the derivation change:
//! [`Settings::renew_key`].

mod blocks;
mod compression;
mod dictionary;
mod extent;
mod header;
mod header_hash;
mod inner_header;
mod kdf_fields;
mod keys;
mod limits;
mod open;
mod reader;
mod save;
mod settings;

pub use compression::Compression;
pub(crate) use compression::PayloadReader;
pub use dictionary::{VariantDictionary, VariantValue};
pub use extent::is_cut_off;
pub use header::{FileHeader, FormatVersion, mark_of_save};
pub use inner_header::Attachment;
pub use keys::TransformedKey;
pub use limits::{Confirmed, Cost, CostKind, LimitKind, Limits, Threshold};
pub(crate) use limits::{MAX_ELEMENT_DEPTH, check, check_tag_name};
pub use open::{LockedFile, Payload, Remarks, UnlockedFile};
pub use save::{Content, save};
pub use settings::Settings;
pub(crate) use settings::UnknownFields;
