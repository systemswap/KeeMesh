//! What is remembered of a target after a sync.
//!
//! A sync has three states to compare: the working copy, the file at the target,
//! and what both were when they were in sync last. The third one is here. It is
//! kept in the configuration of the device (CFG-07) and never leaves it.

use core::fmt;

use keemesh_core::kdbx::{is_cut_off, mark_of_save};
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

/// Tells one save of a database from every other one, whoever has made it, and
/// also if only a part of the file is there. See
/// [`keemesh_core::kdbx::mark_of_save`].
///
/// A checksum is no help for the second: nobody can compute it for a file that has
/// arrived only in part, and for how large a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveMark([u8; 32]);

impl SaveMark {
    /// The mark in a file, or `None` if its header is not there as a whole.
    #[must_use]
    pub fn of(file: &[u8]) -> Option<Self> {
        mark_of_save(file).map(Self)
    }

    /// A mark that was stored.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The bytes to be stored.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// A file that was sent to a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentFile {
    /// Tells it if only a part of it is there.
    pub mark: SaveMark,
    /// Tells it if all of it is there.
    pub checksum: Checksum,
}

/// The files that were sent to a target since the last proof that one has arrived.
///
/// Nobody knows how much of them is there. A server can keep the first half of a
/// file if the connection breaks, and then the old file is gone (SYNC-26).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The latest one comes last.
    pub files: Vec<SentFile>,
    /// The last working copy that certainly includes all of them. As with
    /// [`Known::includes`], no other one may replace what is left of them.
    pub included_in: Checksum,
}

/// So many files are remembered that have not arrived. Every one of them needs a
/// new save and a connection that breaks in the middle of its file.
const MOST_SENT: usize = 8;

/// Everything that is remembered of a target.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// The file there. `None` before the first sync.
    ///
    /// It is set only when the working copy that contains the file has been
    /// saved.
    pub fingerprint: Option<Fingerprint>,
    /// The working copy of which it is proven that everything in it was in a file
    /// at the target, and that the file of the fingerprint lacks nothing of it but
    /// what another program leaves out (SYNC-22). With another file, this has to be
    /// proven again.
    pub arrived: Option<Checksum>,
    /// The last working copy that certainly includes the file of the
    /// fingerprint.
    ///
    /// Only this one may replace that file without a merge (SYNC-07), and it always
    /// does: an older state must not decide anything. If somebody has put back an
    /// older working copy from a backup, it is another one. The same holds for
    /// everything that the user adds to the older one: it still lacks what the target
    /// has.
    pub includes: Option<Checksum>,
    /// What was sent and has perhaps arrived only in part.
    pub sent: Option<Sent>,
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
    /// well. For its own saves the sync has made it already, and a second one
    /// changes nothing.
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
        if let Some(sent) = &mut self.sent
            && sent.included_in == before
        {
            sent.included_in = after;
        }
    }

    /// Notes that this file is about to be sent. It has to be the working copy, and
    /// everything that was sent before and is still noted has to be in it.
    pub(crate) fn note_sending(&mut self, file: &[u8], checksum: Checksum) {
        let sent = self.sent.get_or_insert_with(|| Sent {
            files: Vec::new(),
            included_in: checksum,
        });
        sent.included_in = checksum;
        let Some(mark) = SaveMark::of(file) else {
            return;
        };
        let file = SentFile { mark, checksum };
        sent.files.retain(|other| *other != file);
        sent.files.push(file);
        let too_many = sent.files.len().saturating_sub(MOST_SENT);
        sent.files.drain(..too_many);
    }

    /// Forgets what was sent unless this working copy includes it. Somebody has put
    /// back an older one then, and what is left at the target is for the user to
    /// decide about.
    pub(crate) fn keep_sent_for(&mut self, working_copy: Checksum) {
        self.sent.take_if(|sent| sent.included_in != working_copy);
    }

    /// Whether this content is an old acquaintance in a file that says something else
    /// about itself: it was known there with other attributes, was sent from here and
    /// never seen there, or is the working copy, of which nobody noted that it was sent.
    ///
    /// Mostly somebody has only given the file another time, or an answer was lost. But
    /// it can also be a later file whose content comes from a cache that is behind.
    #[must_use]
    pub(crate) fn is_in_doubt(
        &self,
        content: Checksum,
        look: &Look,
        working_copy: Checksum,
    ) -> bool {
        let known = self.fingerprint.as_ref();
        if let Some(known) = known.filter(|known| known.checksum == content) {
            return !known.look.attributes.is_same(&look.attributes);
        }
        let mut sent = self.sent.iter().flat_map(|sent| &sent.files);
        content == working_copy || sent.any(|sent| sent.checksum == content)
    }

    /// Whether the file at the target is one that was sent from here and has arrived as
    /// a whole, without anybody having told so. Everything in it is in this working
    /// copy.
    #[must_use]
    pub fn has_sent(&self, file: Checksum, working_copy: Checksum) -> bool {
        let mut files = self.sent_files(working_copy);
        files.any(|sent| sent.checksum == file)
    }

    /// Whether the file at the target is what has arrived of one that was sent from
    /// here, and everything in it is in this working copy. Nobody loses anything if
    /// it is replaced then.
    ///
    /// This is only to be asked of a file that is certainly not whole: it cannot be
    /// opened with the key, or it is cut off. The mark alone proves nothing. A program
    /// that saves the database without a new mark would be overwritten otherwise.
    #[must_use]
    pub fn has_sent_rest(&self, rest: &[u8], working_copy: Checksum) -> bool {
        let mut files = self.sent_files(working_copy);
        match SaveMark::of(rest) {
            Some(mark) => files.any(|sent| sent.mark == mark),
            // Nothing tells where it comes from, and there is nothing in it.
            None => is_cut_off(rest) && files.next().is_some(),
        }
    }

    /// What was sent, if this working copy includes it.
    fn sent_files(&self, working_copy: Checksum) -> impl Iterator<Item = &SentFile> {
        let sent = self.sent.as_ref();
        let sent = sent.filter(|sent| sent.included_in == working_copy);
        sent.into_iter().flat_map(|sent| &sent.files)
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

    /// A file with the structure of a database, and with this byte as its master seed.
    fn file(seed: u8) -> Vec<u8> {
        let signature = [0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 1, 0, 4, 0];
        let mut file = signature.to_vec();
        file.extend([4, 32, 0, 0, 0]);
        file.extend([seed; 32]);
        file.extend([0; 5]);
        // The hash and the HMAC of the header, a block and the closing one.
        file.extend([0; 64 + 32]);
        file.extend([3, 0, 0, 0, 1, 2, 3]);
        file.extend([0; 32 + 4]);
        file
    }

    /// What was sent counts for the working copy that includes it, and for everything
    /// that is saved in its place.
    #[test]
    fn what_was_sent_follows_the_working_copy() {
        let [one, two, older] = [b"1", b"2", b"0"].map(|it| Checksum::of(it));
        let (first, second) = (file(1), file(2));
        // Whether the whole file is known, and the rest of it.
        let has_sent = |known: &Known, file: &[u8], copy| {
            let whole = known.has_sent(Checksum::of(file), copy);
            let rest = known.has_sent_rest(&file[..file.len() - 1], copy);
            assert_eq!(whole, rest);
            whole
        };
        let mut known = Known::default();
        assert!(!has_sent(&known, &first, one));
        assert!(!known.has_sent_rest(b"", one));
        known.note_sending(&first, Checksum::of(&first));
        known.note_save(Checksum::of(&first), one);
        known.keep_sent_for(one);
        assert!(has_sent(&known, &first, one));
        assert!(!has_sent(&known, &second, one) && !has_sent(&known, &first, two));
        known.note_save(older, two);
        assert!(has_sent(&known, &first, one));
        known.note_save(one, two);
        assert!(has_sent(&known, &first, two) && !has_sent(&known, &first, one));
        known.note_sending(&second, Checksum::of(&second));
        known.note_save(Checksum::of(&second), two);
        assert!(has_sent(&known, &first, two) && has_sent(&known, &second, two));

        // Cut in its header, it could be each of them. What is no beginning of a
        // database is from somebody else.
        for len in [0, 5, 20, 50] {
            assert!(known.has_sent_rest(&file(3)[..len], two), "{len}");
        }
        assert!(!known.has_sent_rest(b"<html>", two));

        known.keep_sent_for(older);
        assert_eq!(known.sent, None);
    }

    #[test]
    fn not_more_is_remembered_than_necessary() {
        let mut known = Known::default();
        let mut last = Checksum::of(b"");
        for seed in 1..=20 {
            last = Checksum::of(&file(seed));
            known.note_sending(&file(seed), last);
            known.note_sending(&file(seed), last);
        }
        assert_eq!(known.sent.as_ref().unwrap().files.len(), MOST_SENT);
        for (seed, is_known) in [(20, true), (13, true), (12, false)] {
            assert_eq!(known.has_sent_rest(&file(seed), last), is_known);
            assert_eq!(known.has_sent(Checksum::of(&file(seed)), last), is_known);
        }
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
