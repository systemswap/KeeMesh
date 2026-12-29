//! What is remembered of a target after a sync.
//!
//! A sync has three states to compare: the working copy, the file at the target,
//! and what both were when they were in sync last. The third one is here. It is
//! kept in the configuration of the device (CFG-07) and never leaves it.

use core::fmt;

use sha2::{Digest as _, Sha256};

use crate::target::{Look, Moment};

/// The SHA-256 of a file. Two files with the same one have the same content.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Checksum([u8; 32]);

impl Checksum {
    /// The checksum of a file with this content.
    #[must_use]
    pub fn of(content: &[u8]) -> Self {
        Self(Sha256::digest(content).into())
    }

    /// The checksum with these bytes, as [`Checksum::as_bytes`] gave them.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Reads the text that `Display` writes. `None` for everything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return None;
        };
        if pairs.len() != 32 {
            return None;
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(pairs) {
            for digit in pair {
                let value = char::from(*digit).to_digit(16)?;
                *byte = (*byte << 4) | u8::try_from(value).ok()?;
            }
        }
        Some(Self(bytes))
    }
}

/// 64 hexadecimal digits.
impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Checksum({self})")
    }
}

/// A file at a target whose content is in the working copy.
#[derive(Debug, Clone)]
pub struct Fingerprint {
    /// How the file looked immediately before it was read, and when that was.
    ///
    /// The order matters. If another device replaces the file in between, the
    /// attributes are those of the old one, and the next look finds a change
    /// that is none. The other way round it would miss one.
    pub look: Look,
    /// The time of that look by the clock of this device. If it is not known,
    /// nothing is proven: the file is loaded once, and then it is.
    pub seen_at: Option<Moment>,
    /// What was read.
    pub checksum: Checksum,
    /// Whether the file is of KDBX 3.1. It must not be replaced by a newer one
    /// without the consent of the user (KDBX-02a), and only an open database
    /// can tell.
    pub is_old_format: bool,
}

impl Fingerprint {
    /// Whether the file is certainly still the one that was read (SYNC-10). `now` is
    /// the time of the present `look` by the clock of this device.
    #[must_use]
    pub fn proves_unchanged(&self, look: &Look, now: Moment) -> bool {
        self.seen_at
            .is_some_and(|then| self.look.proves_unchanged(then, look, now))
    }
}

/// Everything that is remembered of a target.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// The file there. `None` before the first sync.
    ///
    /// It is set only when the working copy that contains the file has been
    /// saved.
    pub fingerprint: Option<Fingerprint>,
    /// The working copy of which it is proven that everything in it is in the
    /// file of the fingerprint. With another file, this has to be proven again.
    pub arrived: Option<Checksum>,
    /// The last working copy that certainly includes the file of the
    /// fingerprint.
    ///
    /// Only this one may replace that file without a merge (SYNC-07). If
    /// somebody has put back an older working copy from a backup, it is another
    /// one. The same holds for everything that the user adds to the older one:
    /// it still lacks what the target has.
    pub includes: Option<Checksum>,
}

impl Known {
    /// Whether the working copy has something that is perhaps not at the target
    /// (SYNC-11).
    ///
    /// This is asked of the file itself and not counted. The file and the
    /// configuration are saved one after the other: if the program ends in
    /// between, a counter would say for ever that everything has arrived.
    #[must_use]
    pub fn is_pending(&self, working_copy: Checksum) -> bool {
        self.arrived != Some(working_copy)
    }

    /// Notes that the program has saved a new working copy in the place of the
    /// one `before`, with everything that was in it.
    ///
    /// This has to be called for every target at **every** write of the working
    /// copy: after changes, but also after another master key, other settings
    /// or an earlier version of an entry that was taken back. `before` is the
    /// checksum of the file that was replaced, read from the medium and not
    /// remembered. The result is stored after the file. If the working copy is
    /// saved while a sync runs, the call is made for the result of the sync as
    /// well.
    ///
    /// It must not be called if a file that does **not** have everything from
    /// before gets its place, such as a whole backup.
    ///
    /// Whoever forgets the call, or ends in between, loses nothing: the next
    /// changes wait until the database is unlocked, and are merged then. It
    /// never leads to a version at the target being overwritten.
    pub fn note_save(&mut self, before: Checksum, after: Checksum) {
        if self.includes == Some(before) {
            self.includes = Some(after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{Attributes, Moment};

    #[test]
    fn a_checksum_as_text() {
        let checksum = Checksum::of(b"abc");
        let text = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(checksum.to_string(), text);
        assert_eq!(format!("{checksum:?}"), format!("Checksum({text})"));
        assert_eq!(Checksum::parse(text), Some(checksum));
        assert_eq!(Checksum::parse(&text.to_uppercase()), Some(checksum));
        assert_eq!(Checksum::from_bytes(*checksum.as_bytes()), checksum);
        for wrong in [
            "",
            "ba",
            &text[1..],
            &format!("{text}0"),
            &text.replace('b', "g"),
            &text.replace("ba", "+1"),
            &format!("{}ä", &text[2..]),
        ] {
            assert_eq!(Checksum::parse(wrong), None, "{wrong}");
        }
    }

    fn look(modified: i64, clock: i64) -> Look {
        Look {
            attributes: Attributes {
                size: Some(1),
                modified: Some(Moment::from_seconds(modified)),
                changed: Some(Moment::from_seconds(modified)),
                id: None,
                version: None,
            },
            clock: Some(Moment::from_seconds(clock)),
        }
    }

    /// The clock of this device is always 500 seconds ahead of the one of the target.
    fn seen_at(clock: i64) -> Moment {
        Moment::from_seconds(clock + 500)
    }

    fn fingerprint(clock: i64) -> Fingerprint {
        Fingerprint {
            look: look(10, clock),
            seen_at: Some(seen_at(clock)),
            checksum: Checksum::of(b""),
            is_old_format: false,
        }
    }

    /// The time of the first look counts. The time of the second one proves
    /// nothing about what was there at the first one.
    #[test]
    fn a_fingerprint_that_was_taken_too_early_never_proves_anything() {
        for (then, modified, now, expected) in [
            (12, 10, 12, false),
            (12, 10, 1000, false),
            (13, 10, 13, true),
            (13, 10, 1000, true),
            (13, 11, 1000, false),
        ] {
            let later = look(modified, now);
            let is_proven = fingerprint(then).proves_unchanged(&later, seen_at(now));
            assert_eq!(is_proven, expected, "{then} {modified} {now}");
        }
    }

    /// A target whose clock was set can have had the same time twice. Nobody can
    /// tell without the time of this device, which an earlier version of the
    /// program has not noted.
    #[test]
    fn a_fingerprint_proves_nothing_if_a_clock_was_set() {
        let later = look(10, 1000);
        let is_proven = |fingerprint: &Fingerprint, seconds| {
            fingerprint.proves_unchanged(&later, Moment::from_seconds(seconds))
        };
        for (now, expected) in [
            (1500, true),
            (1530, true),
            (1531, false),
            (1470, true),
            (1469, false),
        ] {
            assert_eq!(is_proven(&fingerprint(43), now), expected, "{now}");
        }
        let without_time = Fingerprint {
            seen_at: None,
            ..fingerprint(43)
        };
        assert!(!is_proven(&without_time, 1500));
    }

    /// What is saved after an older working copy was put back does not contain
    /// the file at the target either.
    #[test]
    fn only_a_chain_of_saves_keeps_what_the_target_has() {
        let [one, two, older, three] = [b"1", b"2", b"0", b"3"].map(|it| Checksum::of(it));
        let mut known = Known::default();
        known.note_save(one, two);
        assert_eq!(known.includes, None);
        known.includes = Some(one);
        known.note_save(one, two);
        assert_eq!(known.includes, Some(two));
        known.note_save(older, three);
        assert_eq!(known.includes, Some(two));
    }

    #[test]
    fn only_the_same_working_copy_has_arrived() {
        let [one, other] = [b"1", b"2"].map(|content| Checksum::of(content));
        let mut known = Known::default();
        assert!(known.is_pending(one));
        known.arrived = Some(one);
        assert!(!known.is_pending(one));
        assert!(known.is_pending(other));
    }
}
