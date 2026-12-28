//! The error type of the core.
//!
//! Every error has a stable code ([`Error::code`]) that the user interface
//! translates into a text. The text from `Display` is meant for the
//! diagnostic log. Neither of them carries a secret, content of a database or
//! a text from a library (ARC-06, SEC-43).

use core::fmt;

use crate::{
    generator::GeneratorProblem,
    icon::IconProblem,
    kdbx::{Cost, LimitKind},
    key::ComponentKind,
    merge::MergeProblem,
    totp::SetupProblem,
};

/// Result of an operation of the core.
pub type Result<T> = core::result::Result<T, Error>;

/// Everything that can go wrong in the core.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The data does not start like a KDBX file.
    NotKdbx,
    /// The file is a database of KeePass 1.x (KDB), which is another format.
    KeePass1File,
    /// The file has a version of the format that this program cannot read.
    UnsupportedVersion {
        /// Major version from the file.
        major: u16,
        /// Minor version from the file.
        minor: u16,
    },
    /// The settings ask for a version of the format that this program does
    /// not write. It writes only the major version 4.
    VersionNotWritable {
        /// Major version from the settings.
        major: u16,
        /// Minor version from the settings.
        minor: u16,
    },
    /// The key does not belong to this file: wrong password, wrong key file
    /// or a component too many or too few.
    WrongKey,
    /// The file is damaged.
    Damaged(Damage),
    /// The payload is encrypted with a cipher this program does not know.
    /// Carries the identifier from the file.
    UnknownCipher([u8; 16]),
    /// The payload is compressed with a method this program does not know.
    UnknownCompression(u32),
    /// The file uses a key derivation this program does not know. Carries
    /// the identifier from the file.
    UnknownKdf([u8; 16]),
    /// A parameter of the key derivation cannot be used as it is.
    KdfParameter {
        /// The parameter.
        parameter: KdfParameter,
        /// What is wrong with it.
        problem: ParameterProblem,
    },
    /// The protected values are encrypted with an algorithm this program does
    /// not know.
    UnknownInnerStream(u32),
    /// A value lies beyond a limit that protects against manipulated files
    /// (KDBX-07).
    LimitExceeded {
        /// The limit.
        limit: LimitKind,
        /// The value found. For content that is unpacked piece by piece this
        /// is the amount at which unpacking stopped.
        value: u64,
        /// The largest value allowed.
        maximum: u64,
    },
    /// The key derivation of the file is so expensive that the user has to
    /// agree first (KDBX-07). Carries every value to be shown.
    ConfirmationNeeded(Vec<Cost>),
    /// The caller has cancelled the operation.
    Cancelled,
    /// The memory for the operation is not available.
    OutOfMemory,
    /// The key file cannot be used.
    KeyFile(KeyFileProblem),
    /// A composite key without any component.
    NoKey,
    /// A component of the key is not at hand, for example a hardware key that
    /// is not plugged in.
    KeyComponentMissing(ComponentKind),
    /// A component of the key waits for the user. The operation can be
    /// repeated when the answer is there.
    KeyComponentPending(ComponentKind),
    /// The derived key belongs to another salt or to other parameters of the
    /// key derivation than the file or the settings at hand. When saving, it
    /// can also be a key that has never opened the file.
    KeyDoesNotFit,
    /// The operating system gave no random numbers.
    NoRandomNumbers,
    /// The document in the file is XML, but not a database, or it leaves open
    /// what is meant. The file is refused instead of guessing: a guess would
    /// become permanent with the next save.
    Document(DocumentProblem),
    /// The database comes from a file of version 3 that does not contain
    /// the hash of its header. Somebody could have changed the header so that
    /// the protected values are wrong now. The database can be read, but
    /// saving it would make that permanent.
    HeaderNotProven,
    /// The new file could not be opened again, or it did not hold the content
    /// that was to be saved. It is not handed out. The database in memory and
    /// the file from which it comes are as they were.
    SaveNotProven,
    /// A change to the database is not possible. Nothing was changed.
    Edit(EditProblem),
    /// Two versions of a database cannot be merged. Nothing was changed.
    Merge(MergeProblem),
    /// No password can be made with the settings of the generator.
    Generator(GeneratorProblem),
    /// The setup of a one-time code cannot be used.
    OneTimeCode(SetupProblem),
    /// A picture cannot be used as an icon, or an icon cannot be shown.
    Icon(IconProblem),
}

/// Why a database cannot be changed in this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditProblem {
    /// There is no group, no entry or no custom icon with this identifier.
    UnknownObject,
    /// The entry has no earlier version with this number.
    UnknownVersion,
    /// Several objects of the database have this identifier, so it is not
    /// known which one is meant.
    RepeatedIdentifier,
    /// The identifier for a new entry belongs to another object, or to one
    /// that was deleted.
    IdentifierInUse,
    /// The topmost group cannot be moved or deleted, and it cannot be the
    /// recycle bin.
    TopmostGroup,
    /// A group cannot be in itself or in a group that is in it.
    IntoItself,
    /// A text that cannot be encrypted has characters that the format has no
    /// way to write. They would be gone in the file.
    Characters,
    /// Two fields, two attachments or two items of custom data of an entry
    /// would have the same name. Of attachments this includes names that only
    /// the original takes for the same, see [`crate::names`].
    RepeatedName,
    /// Two fields or two items of custom data of an entry would have names that
    /// the original takes for the same, for example "Straße" and "Strasse", see
    /// [`crate::names`]. It would lose one of them.
    SimilarName,
    /// The name of a custom icon is too long or has a control character.
    IconName,
}

/// What is wrong with the document of a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DocumentProblem {
    /// The outermost element is not the one of a database.
    NoDatabase,
    /// There is no topmost group.
    NoGroups,
    /// There are two sets of settings, two trees or two topmost groups.
    Repeated,
    /// A field, an attachment or a deleted object has no name or no value.
    Incomplete,
    /// The identifier of a group, an entry, an icon or a deleted object does
    /// not have the right length or is not Base64.
    Uuid,
    /// The mark for a protected value is neither `True` nor `False`, so it is
    /// not known whether the value is encrypted.
    ProtectedMark,
    /// A protected value is not Base64 or, where a text is expected, not one.
    ProtectedValue,
    /// The content of an attachment cannot be read, or there are two for one
    /// number.
    Attachment,
    /// There is an element where only a value can stand.
    ElementInValue,
}

/// The place at which a file is damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Damage {
    /// The outer header cannot be read.
    Header(FieldProblem),
    /// The outer header was changed: its hash does not match.
    HeaderHash,
    /// A block of the payload is broken off or has an impossible size or
    /// number. Carries the number of the block, counted from zero.
    BlockFrame(u64),
    /// The content of a block was changed: its hash or HMAC does not match.
    /// Carries the number of the block, counted from zero.
    BlockHash(u64),
    /// The encrypted payload has an impossible length or a wrong padding.
    Padding,
    /// The payload cannot be unpacked.
    Compression,
    /// The inner header cannot be read.
    InnerHeader(FieldProblem),
    /// The XML document is not well-formed.
    Xml,
    /// The protected values are longer than their encryption allows.
    InnerStream,
}

/// What is wrong with a header or one of its fields. The number is the ID of
/// the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldProblem {
    /// The data ends inside the header.
    Truncated,
    /// The size of the field is negative or goes beyond the end of the data.
    SizeOutOfRange(u8),
    /// The value of the field does not have the size the format demands.
    WrongSize(u8),
    /// A mandatory field is not there.
    Missing(u8),
    /// A field that may occur only once occurs again.
    Duplicate(u8),
    /// The variant dictionary in the field cannot be read.
    Dictionary(u8),
}

/// The parameters of the key derivations, by their names in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KdfParameter {
    /// `$UUID`: which key derivation is used.
    Identifier,
    /// `S`: the salt.
    Salt,
    /// `R`: the rounds of AES-KDF.
    Rounds,
    /// `V`: the version of Argon2.
    Version,
    /// `I`: the iterations of Argon2.
    Iterations,
    /// `M`: the memory of Argon2.
    Memory,
    /// `P`: the parallelism of Argon2.
    Parallelism,
    /// `K`: the secret key of Argon2.
    SecretKey,
    /// `A`: the associated data of Argon2.
    AssociatedData,
    /// A parameter this program does not know. It could change the key, so it
    /// is never ignored.
    Unknown,
}

/// Why a parameter of the key derivation cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterProblem {
    /// The parameter is not there.
    Missing,
    /// The parameter occurs more than once.
    Duplicate,
    /// The value has another type than the format demands.
    WrongType,
    /// The value lies outside the range that the specification of the format
    /// allows. No confirmation can change that.
    OutOfRange,
    /// The format allows it, or could mean something by it, but this program
    /// cannot compute the key with it.
    NotSupported,
}

/// Why a key file cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyFileProblem {
    /// The file is larger than any sensible key file.
    TooLarge,
    /// The file is an XML key file, but its XML is damaged.
    NotWellFormed,
    /// The file is an XML key file of a version this program does not know.
    UnsupportedVersion,
    /// The XML key file contains no key.
    NoKey,
    /// The key in the XML key file is not written correctly.
    MalformedKey,
    /// The XML key file contains a hash of the key that is not written
    /// correctly.
    MalformedHash,
    /// The key does not match the hash in the key file: the file was damaged
    /// or changed.
    HashMismatch,
    /// The file is a database and cannot lock another one. It changes with
    /// every save, so the other one could never be opened again.
    IsDatabase,
}

impl Error {
    /// The stable code of the error. The user interface uses it to choose the
    /// text; it never changes its meaning (ARC-06).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotKdbx => "not-kdbx",
            Error::KeePass1File => "keepass1-file",
            Error::UnsupportedVersion { .. } => "unsupported-version",
            Error::VersionNotWritable { .. } => "version-not-writable",
            Error::WrongKey => "wrong-key",
            Error::Damaged(damage) => match damage {
                Damage::Header(_) => "damaged-header",
                Damage::HeaderHash => "damaged-header-hash",
                Damage::BlockFrame(_) => "damaged-block-frame",
                Damage::BlockHash(_) => "damaged-block-hash",
                Damage::Padding => "damaged-padding",
                Damage::Compression => "damaged-compression",
                Damage::InnerHeader(_) => "damaged-inner-header",
                Damage::Xml => "damaged-xml",
                Damage::InnerStream => "damaged-inner-stream",
            },
            Error::UnknownCipher(_) => "unknown-cipher",
            Error::UnknownCompression(_) => "unknown-compression",
            Error::UnknownKdf(_) => "unknown-kdf",
            Error::KdfParameter { problem, .. } => match problem {
                ParameterProblem::Missing => "kdf-parameter-missing",
                ParameterProblem::Duplicate => "kdf-parameter-duplicate",
                ParameterProblem::WrongType => "kdf-parameter-wrong-type",
                ParameterProblem::OutOfRange => "kdf-parameter-out-of-range",
                ParameterProblem::NotSupported => "kdf-parameter-not-supported",
            },
            Error::UnknownInnerStream(_) => "unknown-inner-stream",
            Error::LimitExceeded { .. } => "limit-exceeded",
            Error::ConfirmationNeeded(_) => "confirmation-needed",
            Error::Cancelled => "cancelled",
            Error::OutOfMemory => "out-of-memory",
            Error::KeyFile(problem) => match problem {
                KeyFileProblem::TooLarge => "key-file-too-large",
                KeyFileProblem::NotWellFormed => "key-file-not-well-formed",
                KeyFileProblem::UnsupportedVersion => "key-file-unsupported-version",
                KeyFileProblem::NoKey => "key-file-no-key",
                KeyFileProblem::MalformedKey => "key-file-malformed-key",
                KeyFileProblem::MalformedHash => "key-file-malformed-hash",
                KeyFileProblem::HashMismatch => "key-file-hash-mismatch",
                KeyFileProblem::IsDatabase => "key-file-is-database",
            },
            Error::NoKey => "no-key",
            Error::KeyComponentMissing(_) => "key-component-missing",
            Error::KeyComponentPending(_) => "key-component-pending",
            Error::KeyDoesNotFit => "key-does-not-fit",
            Error::NoRandomNumbers => "no-random-numbers",
            Error::Document(problem) => match problem {
                DocumentProblem::NoDatabase => "document-no-database",
                DocumentProblem::NoGroups => "document-no-groups",
                DocumentProblem::Repeated => "document-repeated",
                DocumentProblem::Incomplete => "document-incomplete",
                DocumentProblem::Uuid => "document-uuid",
                DocumentProblem::ProtectedMark => "document-protected-mark",
                DocumentProblem::ProtectedValue => "document-protected-value",
                DocumentProblem::Attachment => "document-attachment",
                DocumentProblem::ElementInValue => "document-element-in-value",
            },
            Error::HeaderNotProven => "header-not-proven",
            Error::SaveNotProven => "save-not-proven",
            Error::Edit(problem) => match problem {
                EditProblem::UnknownObject => "edit-unknown-object",
                EditProblem::UnknownVersion => "edit-unknown-version",
                EditProblem::RepeatedIdentifier => "edit-repeated-identifier",
                EditProblem::IdentifierInUse => "edit-identifier-in-use",
                EditProblem::TopmostGroup => "edit-topmost-group",
                EditProblem::IntoItself => "edit-into-itself",
                EditProblem::Characters => "edit-characters",
                EditProblem::RepeatedName => "edit-repeated-name",
                EditProblem::SimilarName => "edit-similar-name",
                EditProblem::IconName => "edit-icon-name",
            },
            Error::Merge(problem) => problem.code(),
            Error::Generator(problem) => problem.code(),
            Error::OneTimeCode(problem) => problem.code(),
            Error::Icon(problem) => problem.code(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())?;
        match self {
            Error::UnsupportedVersion { major, minor }
            | Error::VersionNotWritable { major, minor } => write!(f, ": {major}.{minor}"),
            Error::Damaged(Damage::Header(problem) | Damage::InnerHeader(problem)) => {
                write!(f, ": {problem:?}")
            }
            Error::Damaged(Damage::BlockFrame(index) | Damage::BlockHash(index)) => {
                write!(f, ": block {index}")
            }
            Error::UnknownCipher(id) | Error::UnknownKdf(id) => {
                f.write_str(": ")?;
                id.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
            Error::UnknownCompression(id) | Error::UnknownInnerStream(id) => write!(f, ": {id}"),
            Error::KdfParameter { parameter, problem } => write!(f, ": {parameter:?}, {problem:?}"),
            Error::LimitExceeded {
                limit,
                value,
                maximum,
            } => write!(f, ": {limit:?}, {value} of at most {maximum}"),
            Error::ConfirmationNeeded(costs) => costs
                .iter()
                .try_for_each(|cost| write!(f, ": {:?} {}", cost.kind, cost.value)),
            Error::KeyComponentMissing(kind) | Error::KeyComponentPending(kind) => {
                write!(f, ": {kind:?}")
            }
            _ => Ok(()),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The codes are part of the interface to the translations. A code that
    /// changes would silently lose its text.
    #[test]
    fn codes_are_stable_and_distinct() {
        let field = FieldProblem::Truncated;
        let (major, minor) = (5, 0);
        let kdf = |problem| Error::KdfParameter {
            parameter: KdfParameter::Salt,
            problem,
        };
        let expected = [
            (Error::NotKdbx, "not-kdbx"),
            (Error::KeePass1File, "keepass1-file"),
            (
                Error::UnsupportedVersion { major, minor },
                "unsupported-version",
            ),
            (
                Error::VersionNotWritable { major, minor },
                "version-not-writable",
            ),
            (Error::WrongKey, "wrong-key"),
            (Error::Damaged(Damage::Header(field)), "damaged-header"),
            (Error::Damaged(Damage::HeaderHash), "damaged-header-hash"),
            (Error::Damaged(Damage::BlockFrame(0)), "damaged-block-frame"),
            (Error::Damaged(Damage::BlockHash(0)), "damaged-block-hash"),
            (Error::Damaged(Damage::Padding), "damaged-padding"),
            (Error::Damaged(Damage::Compression), "damaged-compression"),
            (
                Error::Damaged(Damage::InnerHeader(field)),
                "damaged-inner-header",
            ),
            (Error::Damaged(Damage::Xml), "damaged-xml"),
            (Error::Damaged(Damage::InnerStream), "damaged-inner-stream"),
            (Error::UnknownCipher([0; 16]), "unknown-cipher"),
            (Error::UnknownCompression(2), "unknown-compression"),
            (Error::UnknownKdf([0; 16]), "unknown-kdf"),
            (kdf(ParameterProblem::Missing), "kdf-parameter-missing"),
            (kdf(ParameterProblem::Duplicate), "kdf-parameter-duplicate"),
            (kdf(ParameterProblem::WrongType), "kdf-parameter-wrong-type"),
            (
                kdf(ParameterProblem::OutOfRange),
                "kdf-parameter-out-of-range",
            ),
            (
                kdf(ParameterProblem::NotSupported),
                "kdf-parameter-not-supported",
            ),
            (Error::UnknownInnerStream(1), "unknown-inner-stream"),
            (
                Error::LimitExceeded {
                    limit: LimitKind::FileSize,
                    value: 2,
                    maximum: 1,
                },
                "limit-exceeded",
            ),
            (Error::ConfirmationNeeded(Vec::new()), "confirmation-needed"),
            (Error::Cancelled, "cancelled"),
            (Error::OutOfMemory, "out-of-memory"),
            (
                Error::KeyFile(KeyFileProblem::TooLarge),
                "key-file-too-large",
            ),
            (
                Error::KeyFile(KeyFileProblem::NotWellFormed),
                "key-file-not-well-formed",
            ),
            (
                Error::KeyFile(KeyFileProblem::UnsupportedVersion),
                "key-file-unsupported-version",
            ),
            (Error::KeyFile(KeyFileProblem::NoKey), "key-file-no-key"),
            (
                Error::KeyFile(KeyFileProblem::MalformedKey),
                "key-file-malformed-key",
            ),
            (
                Error::KeyFile(KeyFileProblem::MalformedHash),
                "key-file-malformed-hash",
            ),
            (
                Error::KeyFile(KeyFileProblem::HashMismatch),
                "key-file-hash-mismatch",
            ),
            (
                Error::KeyFile(KeyFileProblem::IsDatabase),
                "key-file-is-database",
            ),
            (Error::NoKey, "no-key"),
            (
                Error::KeyComponentMissing(ComponentKind::KeyFile),
                "key-component-missing",
            ),
            (
                Error::KeyComponentPending(ComponentKind::Provider),
                "key-component-pending",
            ),
            (Error::KeyDoesNotFit, "key-does-not-fit"),
            (Error::NoRandomNumbers, "no-random-numbers"),
            (
                Error::Document(DocumentProblem::NoDatabase),
                "document-no-database",
            ),
            (
                Error::Document(DocumentProblem::NoGroups),
                "document-no-groups",
            ),
            (
                Error::Document(DocumentProblem::Repeated),
                "document-repeated",
            ),
            (
                Error::Document(DocumentProblem::Incomplete),
                "document-incomplete",
            ),
            (Error::Document(DocumentProblem::Uuid), "document-uuid"),
            (
                Error::Document(DocumentProblem::ProtectedMark),
                "document-protected-mark",
            ),
            (
                Error::Document(DocumentProblem::ProtectedValue),
                "document-protected-value",
            ),
            (
                Error::Document(DocumentProblem::Attachment),
                "document-attachment",
            ),
            (
                Error::Document(DocumentProblem::ElementInValue),
                "document-element-in-value",
            ),
            (Error::HeaderNotProven, "header-not-proven"),
            (Error::SaveNotProven, "save-not-proven"),
            (
                Error::Edit(EditProblem::UnknownObject),
                "edit-unknown-object",
            ),
            (
                Error::Edit(EditProblem::UnknownVersion),
                "edit-unknown-version",
            ),
            (
                Error::Edit(EditProblem::RepeatedIdentifier),
                "edit-repeated-identifier",
            ),
            (
                Error::Edit(EditProblem::IdentifierInUse),
                "edit-identifier-in-use",
            ),
            (Error::Edit(EditProblem::TopmostGroup), "edit-topmost-group"),
            (Error::Edit(EditProblem::IntoItself), "edit-into-itself"),
            (Error::Edit(EditProblem::Characters), "edit-characters"),
            (Error::Edit(EditProblem::RepeatedName), "edit-repeated-name"),
            (Error::Edit(EditProblem::SimilarName), "edit-similar-name"),
            (Error::Edit(EditProblem::IconName), "edit-icon-name"),
            (
                Error::Merge(MergeProblem::DifferentDatabases),
                "merge-different-databases",
            ),
            (
                Error::Merge(MergeProblem::RepeatedIdentifier),
                "merge-repeated-identifier",
            ),
            (Error::Merge(MergeProblem::MixedKinds), "merge-mixed-kinds"),
            (Error::Merge(MergeProblem::NotProven), "merge-not-proven"),
        ];
        for (error, code) in &expected {
            assert_eq!(error.code(), *code);
            assert!(error.to_string().starts_with(code), "{error}");
        }
        let codes: BTreeSet<&str> = expected.iter().map(|(_, code)| *code).collect();
        assert_eq!(codes.len(), expected.len(), "a code is used twice");
    }
}
