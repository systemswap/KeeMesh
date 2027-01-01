//! The XML document of a database: reading and writing it.
//!
//! The document follows the schema for version 4.1 by the author of KeePass.
//! Where the schema leaves a question open, the behaviour of the original
//! applies (KDBX-12), with one exception: nothing that is in the file is
//! dropped or replaced without a word (KDBX-05). Comments, processing
//! instructions, a document type and the white space between elements are no
//! content; no program keeps them.
//!
//! # Reading
//!
//! [`read`] turns the decrypted payload of a file into a [`Database`]. The
//! order of the elements does not matter. Everything that this program does
//! not know stays attached to the object where it was found. What is unusual
//! but no error is counted in [`Remarks`].
//!
//! # Writing
//!
//! [`write()`] turns a database into a document and the list of its
//! attachments, always in the form of KDBX 4. What was absent stays absent,
//! and unknown content is written behind the known one of the same object.
//!
//! # Limits
//!
//! The document comes from outside. Its nesting, the memory for its content
//! and the size of compressed attachments are limited (KDBX-07). A document
//! type is never evaluated, so a document can neither define entities nor
//! refer to other files.

mod base64;
mod chars;
mod losses;
mod names;
mod namespaces;
mod read;
mod references;
mod tokens;
mod values;
mod version;
mod weight;
mod write;

pub(crate) use losses::{
    forget_absent_values, forget_absent_values_of_group, lossy_texts, lossy_texts_of_group,
};
pub(crate) use names::{
    CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, PROTECTED, USAGE_COUNT, VALUE,
};
pub use version::version_for;

use crate::{
    crypto::{Control, NewInnerKey, NoControl},
    error::Result,
    kdbx::{Attachment, Limits, Payload},
    model::{Database, Field},
    secret::SecretBytes,
    stack::leave_no_trace,
};

/// Most groups inside each other (KDBX-07). Every operation on the tree stays
/// far away from the end of the stack with it, also on a phone.
pub(crate) const MAX_GROUP_DEPTH: u64 = 256;

/// Observations about the content of a file that are no errors. They say only
/// how often something occurs and never what it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Remarks {
    /// Elements, attributes and texts that this program does not know. They
    /// are kept and written back (KDBX-04, KDBX-05).
    pub unknown_content: u64,
    /// Unknown content in the list of attachments of KDBX 3.1 and at the hash
    /// of its header. The files that this program writes have neither, so it is
    /// gone after the next save.
    pub content_without_place: u64,
    /// Known elements whose value cannot be read. They count as absent. Their
    /// text is written back until the value is set anew.
    pub unreadable_values: u64,
    /// Elements that may occur only once and occur again, and attributes that
    /// occur again in this way. Of single values and of attributes the last
    /// one counts, and the others are gone after the next save. The content of
    /// repeated lists is put together.
    pub repeated_elements: u64,
    /// Fields, attachments and items of custom data with a name that another
    /// one in the same place has already. All are kept; the last one counts.
    pub repeated_names: u64,
    /// Fields, attachments and items of custom data whose name is another one
    /// here, but the same for the original as that of one in the same place,
    /// see [`crate::names`]. All are kept. If the original saves the file, up
    /// to so many of them are gone.
    pub similar_names: u64,
    /// Custom icons, items of custom data and auto-type associations that
    /// lack a mandatory part. They are kept. What an association lacks is
    /// empty after the next save, because other programs refuse a file
    /// without it.
    pub incomplete_items: u64,
    /// Groups and entries that have no identifier in the file and got one. It
    /// follows from their content and their place, so everybody who opens this
    /// file finds the same.
    pub created_uuids: u64,
    /// Groups, entries and custom icons with an identifier that another one
    /// has already. They are not changed: a new identifier would look like a
    /// new object to all other devices.
    pub repeated_uuids: u64,
    /// Attachments that refer to a content that is not in the file. They are
    /// kept without content.
    pub attachments_without_content: u64,
    /// Contents that nothing in the document refers to. They are gone after the
    /// next save.
    pub unused_attachments: u64,
    /// References to custom icons that are not in the file.
    pub missing_icons: u64,
}

/// Reads the document of a file.
///
/// Files of KDBX 4 and of 3.1 are read alike, and so are the forms in which
/// they write times and attachments.
///
/// # Errors
///
/// * [`crate::error::Damage::Xml`] if the document is not XML,
/// * [`crate::Error::Document`] if it is not a database or leaves open what
///   is meant,
/// * [`crate::Error::LimitExceeded`] if it is nested too deeply or needs too
///   much memory,
/// * [`crate::Error::OutOfMemory`].
pub fn read(payload: &Payload, limits: &Limits) -> Result<(Database, Remarks)> {
    read_with(payload, limits, &NoControl)
}

/// Like [`read`], and can be cancelled while attachments are unpacked, for
/// the reason that [`crate::kdbx::LockedFile::open_with`] names.
///
/// # Errors
///
/// Those of [`read`], and [`crate::Error::Cancelled`].
pub fn read_with(
    payload: &Payload,
    limits: &Limits,
    control: &dyn Control,
) -> Result<(Database, Remarks)> {
    let (database, remarks, _) = leave_no_trace(|| read::read(payload, limits, control))?;
    Ok((database, remarks))
}

/// A document that is ready to be put into a file.
#[derive(Debug)]
pub struct Document {
    /// The text. Its protected values are encrypted; everything else in it is
    /// readable.
    pub xml: SecretBytes,
    /// The contents of the attachments in the order in which the document
    /// refers to them.
    pub attachments: Vec<Attachment>,
    /// The key with which the protected values are encrypted.
    pub inner_key: NewInnerKey,
}

/// Writes the document of a database with a new key for the protected values.
///
/// * The name of the program in the document becomes the one of this program.
/// * A field is protected if [`Database::is_protected`] says so, or if its
///   value contains characters that XML cannot hold: no value of a field is
///   ever changed.
/// * In all other texts such characters are left out, unless the text was
///   protected in the file from which it comes. [`can_hold`] tells whether a
///   text has any; the user should know before the text is accepted.
/// * Contents that nothing in the database refers to are not written.
///
/// # Errors
///
/// * [`crate::Error::LimitExceeded`] if the database is nested too deeply or
///   needs so much memory that [`read`] would refuse it with these limits,
/// * [`crate::Error::OutOfMemory`] and [`crate::Error::NoRandomNumbers`].
pub fn write(database: &Database, limits: &Limits) -> Result<Document> {
    let inner_key = NewInnerKey::generate()?;
    let written = leave_no_trace(|| write::write(database, inner_key.inner(), limits));
    let (xml, attachments, _) = written?;
    Ok(Document {
        xml,
        attachments,
        inner_key,
    })
}

/// Whether a database is exactly what is in a file: written with the key of
/// the file, it gives the same document, byte for byte, and the same
/// attachments.
///
/// The new document is not handed out. No key is ever used for a second file.
///
/// # Errors
///
/// As [`write()`], but no random numbers are needed.
pub(crate) fn is_content_of(
    database: &Database,
    payload: &Payload,
    limits: &Limits,
) -> Result<bool> {
    leave_no_trace(|| write::gives(database, payload, limits))
}

/// Whether every character of a text can be written as it is.
///
/// XML has no way to write most control characters. The values of fields can
/// contain them all the same, because they can be encrypted. Names, notes of
/// groups, tags and all other texts cannot.
#[must_use]
pub fn can_hold(text: &str) -> bool {
    chars::are_allowed(text)
}

/// Whether the value of a field can only be written as a protected one.
///
/// XML cannot hold every character. An encrypted value is written in Base64
/// and can, so the value of a field never has to lose one.
fn needs_protection(field: &Field) -> bool {
    !can_hold(field.value.expose())
}

/// The mark that a field has in a file, apart from what the settings of the
/// database say about standard fields. The writer sets it by this rule, and
/// whoever compares a field in memory with one from a file has to use the same
/// one: the mark of a value that needs it is there after the next save, whether
/// it was set before or not.
pub(crate) fn is_marked_in_file(field: &Field) -> bool {
    field.protected || needs_protection(field)
}
