//! The sync targets in the JSON document.
//!
//! A value that makes no sense never means more than is known: a fingerprint is
//! complete or it is not there, and what belongs to it goes with it.

use std::path::PathBuf;

use keemesh_core::model::Uuid;
use keemesh_sync::{
    fingerprint::{Checksum, Fingerprint, Known, SaveMark, Sent, SentFile},
    smb,
    target::{Attributes, Look, Moment, Version},
    tls::{CertificateFingerprint, Trust},
    webdav,
};
use serde_json::Value;

use super::{
    Target,
    document::{Field, Object, get, set},
};
use crate::sync::{Addresses, ServerKind, ServerPlace, TargetId, TargetPlace};

/// The field of a database with its targets.
pub(super) const TARGETS: &str = "targets";
const FINGERPRINT: &str = "fingerprint";
const ARRIVED: &str = "arrived";
const INCLUDES: &str = "includes";
const SENT: &str = "sent";
const STATUS: &str = "status";
const LAST: &str = "last";
const WRITES_IN_PLACE: &str = "writes_in_place";
const ADDRESSES: &str = "addresses";
const ADDRESS: &str = "address";

/// The fields of a target that say how the last sync has ended, and not what the user has
/// set up.
pub(super) const OF_LAST_SYNC: [&str; 6] = [FINGERPRINT, ARRIVED, INCLUDES, SENT, STATUS, LAST];

/// The kind of a target for a file in the file system.
const LOCAL: &str = "local";

/// The longest text that is taken for the name of a state.
const LONGEST_STATUS: usize = 64;

/// The targets of a database. Those of a kind that this program does not know
/// are left out here, and stay in the document.
pub(super) fn read(database: &Object) -> Vec<Target> {
    let mut found: Vec<Target> = Vec::new();
    for target in targets(database).filter_map(read_target) {
        if found.iter().all(|other| other.id != target.id) {
            found.push(target);
        }
    }
    found
}

/// Brings the targets in the document up to date.
pub(super) fn write(database: &mut Object, present: &[Target]) {
    let mut old: Vec<Value> = targets(database).cloned().collect();
    if old.is_empty() && present.is_empty() {
        return;
    }
    let mut new = Vec::new();
    for target in present {
        let is_it = |value: &Value| read_target(value).is_some_and(|it| it.id == target.id);
        let found = old.iter().position(is_it).map(|place| old.remove(place));
        let mut object = match found {
            Some(Value::Object(object)) => object,
            _ => Object::new(),
        };
        write_target(&mut object, target);
        new.push(Value::Object(object));
    }
    // The user has never seen these, so nobody has removed them.
    let is_unknown = |value: &Value| read_target(value).is_none();
    new.extend(old.into_iter().filter(is_unknown));
    database.insert(TARGETS.to_owned(), Value::Array(new));
}

/// What tells a target of a database from the others.
pub(super) fn key_of_target(target: &Value) -> Option<Value> {
    read_target(target).map(|target| target.id.0.write())
}

fn targets(database: &Object) -> impl Iterator<Item = &Value> {
    let list = database.get(TARGETS).and_then(Value::as_array);
    list.into_iter().flatten()
}

fn read_target(value: &Value) -> Option<Target> {
    let object = value.as_object()?;
    let place = match object.get("kind")?.as_str()? {
        LOCAL => TargetPlace::LocalPath(PathBuf::read(object.get("path")?)?),
        kind => TargetPlace::Server(read_server(object, kind)?),
    };
    let status: Option<String> = get(object, STATUS, None);
    Some(Target {
        id: TargetId(Uuid::read(object.get("id")?)?),
        place,
        overwrites_directly: get(object, "overwrite_directly", false),
        allows_other_clock: get(object, "allow_other_clock", false),
        allows_conversion: get(object, "allow_conversion", false),
        mount_point: get(object, "mounted_on", None),
        known: read_known(object),
        status: status.filter(|status| is_status(status)),
        last: get(object, LAST, None),
    })
}

/// A file on a server. If one of its addresses cannot be read, this is none: with
/// the rest alone, it could be another file, or one address would have lost its
/// certificate.
fn read_server(object: &Object, kind: &str) -> Option<ServerPlace> {
    let kind = ServerKind::ALL.into_iter().find(|it| it.code() == kind)?;
    let addresses = object.get(ADDRESSES)?.as_array()?;
    let addresses = match kind {
        ServerKind::Smb => {
            let read = |value: &Value| smb::Address::parse(value.get(ADDRESS)?.as_str()?);
            Addresses::Smb(addresses.iter().map(read).collect::<Option<_>>()?)
        }
        ServerKind::WebDav | ServerKind::Nextcloud | ServerKind::OwnCloud => {
            let read = |value: &Value| read_route(value, kind);
            Addresses::WebDav(addresses.iter().map(read).collect::<Option<_>>()?)
        }
    };
    let is_empty = match &addresses {
        Addresses::WebDav(routes) => routes.is_empty(),
        Addresses::Smb(addresses) => addresses.is_empty(),
    };
    if is_empty {
        return None;
    }
    // What the user has agreed to is only there if the document says so clearly.
    Some(ServerPlace {
        kind,
        addresses,
        user: object.get("user")?.as_str()?.to_owned(),
        secret: get(object, "secret", None),
        allows_unencrypted: get(object, "allow_unencrypted", false),
        allows_readable_password: get(object, "allow_readable_password", false),
        allows_old_versions: get(object, "allow_old_smb", false),
    })
}

fn read_route(value: &Value, kind: ServerKind) -> Option<webdav::Route> {
    let object = value.as_object()?;
    // A certificate that is there and cannot be read is not the same as none.
    let trust = match object.get("certificate_sha256") {
        None | Some(Value::Null) => Trust::Authorities,
        Some(value) => Trust::Exactly(CertificateFingerprint::parse(value.as_str()?)?),
    };
    Some(webdav::Route {
        address: webdav::Address::parse(object.get(ADDRESS)?.as_str()?)?,
        trust,
        checks_versions: get(object, "checks_versions", false),
        // Older documents lack it. Then it is right as far as the kind of the server
        // says so, and otherwise the slower way is taken, which is always right.
        writes_in_place: get(object, WRITES_IN_PLACE, kind.keeps_more_than_the_file()),
    })
}

fn write_server(object: &mut Object, server: &ServerPlace) {
    // Names every part, so that a new one cannot be forgotten here.
    let ServerPlace {
        kind,
        addresses,
        user,
        secret,
        allows_unencrypted,
        allows_readable_password,
        allows_old_versions,
    } = server;
    object.insert("kind".to_owned(), kind.code().into());
    let old = object.remove(ADDRESSES);
    let mut old = match old {
        Some(Value::Array(old)) => old,
        _ => Vec::new(),
    };
    // What a newer version has noted about an address stays with it.
    let mut with = |address: String| {
        let is_it = |value: &Value| value.get(ADDRESS).and_then(Value::as_str) == Some(&address);
        let found = old.iter().position(is_it).map(|place| old.remove(place));
        let mut object = match found {
            Some(Value::Object(object)) => object,
            _ => Object::new(),
        };
        object.insert(ADDRESS.to_owned(), address.into());
        object
    };
    let new: Vec<Value> = match addresses {
        Addresses::Smb(all) => all.iter().map(|it| with(it.shown()).into()).collect(),
        Addresses::WebDav(routes) => {
            let write = |route: &webdav::Route| {
                let mut object = with(route.address.to_url());
                let certificate = match route.trust {
                    Trust::Authorities => Value::Null,
                    Trust::Exactly(certificate) => certificate.to_string().into(),
                };
                object.insert("certificate_sha256".to_owned(), certificate);
                object.insert("checks_versions".to_owned(), route.checks_versions.into());
                object.insert(WRITES_IN_PLACE.to_owned(), route.writes_in_place.into());
                object.into()
            };
            routes.iter().map(write).collect()
        }
    };
    object.insert(ADDRESSES.to_owned(), new.into());
    object.insert("user".to_owned(), user.as_str().into());
    set(object, "secret", secret, None);
    set(object, "allow_unencrypted", allows_unencrypted, false);
    set(
        object,
        "allow_readable_password",
        allows_readable_password,
        false,
    );
    set(object, "allow_old_smb", allows_old_versions, false);
}

fn write_target(object: &mut Object, target: &Target) {
    set(object, "id", &target.id.0, Uuid::from_bytes([0; 16]));
    match &target.place {
        TargetPlace::LocalPath(path) => {
            object.insert("kind".to_owned(), LOCAL.into());
            set(object, "path", path, PathBuf::new());
        }
        TargetPlace::Server(server) => write_server(object, server),
    }
    let directly = target.overwrites_directly;
    set(object, "overwrite_directly", &directly, false);
    set(
        object,
        "allow_other_clock",
        &target.allows_other_clock,
        false,
    );
    set(object, "allow_conversion", &target.allows_conversion, false);
    set(object, "mounted_on", &target.mount_point, None);
    // Always as they are: an old value that cannot be read must not stay beside
    // new ones.
    let Known {
        fingerprint,
        arrived,
        includes,
        sent,
    } = &target.known;
    let fingerprint = fingerprint.as_ref().map_or(Value::Null, write_fingerprint);
    object.insert(FINGERPRINT.to_owned(), fingerprint);
    object.insert(ARRIVED.to_owned(), arrived.write());
    object.insert(INCLUDES.to_owned(), includes.write());
    let sent = sent.as_ref().map_or(Value::Null, write_sent);
    object.insert(SENT.to_owned(), sent);
    set(object, STATUS, &target.status, None);
    set(object, LAST, &target.last, None);
}

/// The names of the states are not translated here, but nothing else must reach
/// the user interface.
fn is_status(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    !text.is_empty() && text.len() <= LONGEST_STATUS && text.bytes().all(is_part)
}

fn read_known(object: &Object) -> Known {
    let fingerprint = object.get(FINGERPRINT).and_then(read_fingerprint);
    // Both say something about the file of the fingerprint. Without it, they
    // would be about any file that is there now.
    let is_there = fingerprint.is_some();
    let of_it = |name| get(object, name, None).filter(|_: &Checksum| is_there);
    Known {
        arrived: of_it(ARRIVED),
        includes: of_it(INCLUDES),
        fingerprint,
        // Also without a fingerprint: the first file can have arrived only in part.
        sent: object.get(SENT).and_then(read_sent),
    }
}

/// Reads what was sent. If a part of it makes no sense, all of it is forgotten: then
/// the user is asked before a damaged file is replaced.
fn read_sent(value: &Value) -> Option<Sent> {
    let object = value.as_object()?;
    let files = object.get("files")?.as_array()?;
    let read_file = |file: &Value| {
        let file = file.as_object()?;
        Some(SentFile {
            mark: whole(file, "mark")?,
            checksum: whole(file, "checksum")?,
        })
    };
    Some(Sent {
        files: files.iter().map(read_file).collect::<Option<_>>()?,
        included_in: whole(object, "included_in")?,
    })
}

fn write_sent(sent: &Sent) -> Value {
    let Sent { files, included_in } = sent;
    let object = |fields: [(&str, Value); 2]| {
        let fields = fields.map(|(name, value)| (name.to_owned(), value));
        Value::Object(Object::from_iter(fields))
    };
    let write_file = |file: &SentFile| {
        let SentFile { mark, checksum } = file;
        object([("mark", mark.write()), ("checksum", checksum.write())])
    };
    let files: Vec<Value> = files.iter().map(write_file).collect();
    object([
        ("files", files.into()),
        ("included_in", included_in.write()),
    ])
}

/// Reads a fingerprint. Every value has to be there and to make sense. `null`
/// says that the target does not tell it, which is not the same as a value that
/// is missing: with one attribute less, a change could go unnoticed.
///
/// The exception is the time of this device, which older documents lack. Without it
/// the attributes prove nothing, so no change goes unnoticed. The rest still says
/// that there was a file, and which one.
fn read_fingerprint(value: &Value) -> Option<Fingerprint> {
    let object = value.as_object()?;
    let version: Option<String> = whole(object, "version")?;
    let is_weak = whole(object, "weak")?;
    Some(Fingerprint {
        look: Look {
            attributes: Attributes {
                size: whole(object, "size")?,
                modified: whole(object, "written")?,
                changed: whole(object, "changed")?,
                id: whole(object, "file_id")?,
                version: version.map(|value| Version { value, is_weak }),
            },
            clock: whole(object, "clock")?,
        },
        seen_at: get(object, "seen_at", None),
        checksum: whole(object, "sha256")?,
        is_old_format: whole(object, "old_format")?,
    })
}

fn whole<T: Field>(object: &Object, name: &str) -> Option<T> {
    T::read(object.get(name)?)
}

fn write_fingerprint(fingerprint: &Fingerprint) -> Value {
    // Names every part, so that a new one cannot be forgotten here.
    let Fingerprint {
        look: Look { attributes, clock },
        seen_at,
        checksum,
        is_old_format,
    } = fingerprint;
    let Attributes {
        size,
        modified,
        changed,
        id,
        version,
    } = attributes;
    let text = version.as_ref().map(|version| version.value.clone());
    let is_weak = version.as_ref().is_some_and(|version| version.is_weak);
    let fields = [
        ("size", size.write()),
        ("written", modified.write()),
        ("changed", changed.write()),
        ("file_id", id.write()),
        ("version", text.write()),
        ("weak", is_weak.write()),
        ("clock", clock.write()),
        ("seen_at", seen_at.write()),
        ("sha256", checksum.write()),
        ("old_format", is_old_format.write()),
    ];
    let fields = fields.map(|(name, value)| (name.to_owned(), value));
    Value::Object(Object::from_iter(fields))
}

/// Two targets are the same one if the document says the same about them. The
/// identifier that a server gives to a version is deliberately not comparable.
impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        let [one, other] = [self, other].map(|target| {
            let mut object = Object::new();
            write_target(&mut object, target);
            object
        });
        one == other
    }
}

impl Eq for Target {}

impl Field for u64 {
    fn read(value: &Value) -> Option<Self> {
        value.as_u64()
    }

    fn write(&self) -> Value {
        (*self).into()
    }
}

/// A number with 128 bits as a text, because it would lose digits as a number.
impl Field for u128 {
    fn read(value: &Value) -> Option<Self> {
        let text = value.as_str()?;
        let is_plain = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_plain.then(|| Self::from_str_radix(text, 16).ok())?
    }

    fn write(&self) -> Value {
        format!("{self:x}").into()
    }
}

/// Written like a checksum. It has as many bytes.
impl Field for SaveMark {
    fn read(value: &Value) -> Option<Self> {
        Checksum::read(value).map(|it| Self::from_bytes(*it.as_bytes()))
    }

    fn write(&self) -> Value {
        Checksum::from_bytes(*self.as_bytes()).write()
    }
}

impl Field for Checksum {
    fn read(value: &Value) -> Option<Self> {
        Self::parse(value.as_str()?)
    }

    fn write(&self) -> Value {
        self.to_string().into()
    }
}

/// The seconds since the start of 1970 with all nine digits after the point. The
/// digits always count forward, also before 1970.
impl Field for Moment {
    fn read(value: &Value) -> Option<Self> {
        let (seconds, nanoseconds) = value.as_str()?.split_once('.')?;
        let is_plain = nanoseconds.len() == 9 && nanoseconds.bytes().all(|it| it.is_ascii_digit());
        if !is_plain {
            return None;
        }
        Self::new(seconds.parse().ok()?, nanoseconds.parse().ok()?)
    }

    fn write(&self) -> Value {
        format!("{}.{:09}", self.seconds(), self.nanoseconds()).into()
    }
}
