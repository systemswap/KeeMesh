//! How a file looks from outside.

use std::time::Duration;

use super::Moment;

/// After this time nobody can write in the same moment any more (SYNC-10).
///
/// Two writes in the same step of the clock of a file system have the same
/// time, and if their size is the same as well, nothing tells them apart. The
/// largest step in use is two seconds, on USB sticks. A server that makes its
/// version from size and time has the same problem.
pub const SETTLED_AFTER: Duration = Duration::from_secs(3);

/// How long after the time of the last write a [`Look`] proves something, at a
/// target that tells neither the time of the last change of any kind nor the
/// number of the file (SYNC-10).
///
/// The time of the last write is what the writer says. A file keeps it when it
/// is renamed later, and programs that sync files set it to the time of the
/// computer from which the file comes. So a file can take the place of another
/// one long after this time and look the same. Nobody knows how long: ten
/// minutes are more than the way of a file through such a program usually takes,
/// and for our own files [`RENAMED_WITHIN`] makes sure of it.
pub const WRITTEN_BEFORE: Duration = Duration::from_secs(10 * 60);

/// How long after its last write a new file of our own may still take the place of
/// the old one (SYNC-26).
///
/// Another device can take such a file for the one before it if it gets its
/// place after [`WRITTEN_BEFORE`]. Half of that leaves enough for the request
/// itself, and for a clock that does not run at the same speed.
pub const RENAMED_WITHIN: Duration = Duration::from_secs(WRITTEN_BEFORE.as_secs() / 2);

/// What a target tells about a file without giving its content.
///
/// Everything counts that changes when somebody writes the file, and nothing
/// that changes when somebody reads it. The time of the last access is
/// therefore not here (NET-23).
#[derive(Debug, Clone)]
pub struct Attributes {
    /// The size in bytes.
    pub size: Option<u64>,
    /// The time of the last write. The program that writes a file can set it.
    pub modified: Option<Moment>,
    /// The time of the last change of any kind, which the target sets itself.
    pub changed: Option<Moment>,
    /// The number of the file. A file that takes the place of another one has a
    /// new one.
    pub id: Option<u128>,
    /// The identifier that the server gives to every state of the file.
    pub version: Option<Version>,
}

impl Attributes {
    /// Whether both can be of the same state of a file. If not, the file has
    /// changed. If they are, this alone proves nothing, see [`Look::is_proof`].
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        // Names every part, so that a new one cannot be forgotten here.
        let Self {
            size,
            modified,
            changed,
            id,
            version,
        } = self;
        let is_same_version = match (version, &other.version) {
            (Some(one), Some(other)) => one.value == other.value,
            (None, None) => true,
            _ => false,
        };
        is_same_version
            && *size == other.size
            && *modified == other.modified
            && *changed == other.changed
            && *id == other.id
    }

    /// The time of the last change, or `None` if the target does not tell it.
    ///
    /// A program can set the time of the last write to an earlier one. The
    /// target knows the real one then, if it knows any other.
    fn last_change(&self) -> Option<Moment> {
        let modified = self.modified?;
        Some(self.changed.map_or(modified, |time| time.max(modified)))
    }
}

/// The identifier of a state of a file, such as the ETag of a WebDAV server.
///
/// This deliberately cannot be compared with `==`: whether it is weak says
/// something about its use and nothing about the state.
#[derive(Debug, Clone)]
pub struct Version {
    /// The identifier, exactly as the server wants it back, without a mark that
    /// it is weak.
    pub value: String,
    /// Whether the server says that the state can still change without the
    /// identifier. Servers refuse a condition with such a version (NET-16).
    pub is_weak: bool,
}

/// The attributes of a file and the time at which the target gave them.
#[derive(Debug, Clone)]
pub struct Look {
    /// The attributes.
    pub attributes: Attributes,
    /// The time by the clock of the target when it gave them.
    pub clock: Option<Moment>,
}

impl Look {
    /// Whether every later change of the file changes the attributes as well.
    ///
    /// If so and the attributes are still the same later, the content is as
    /// well. Only the clock of the target counts. If it does not tell its time,
    /// or if the file comes from the future, nothing is proven.
    #[must_use]
    pub fn is_proof(&self) -> bool {
        let tells_replacement = self.attributes.changed.is_some() || self.attributes.id.is_some();
        let needed = if tells_replacement {
            SETTLED_AFTER
        } else {
            WRITTEN_BEFORE
        };
        let change = self.attributes.last_change();
        let age = change.and_then(|change| self.clock?.since(change));
        age.is_some_and(|age| age >= needed)
    }

    /// How long ago the file was written, or `None` if the target does not say
    /// enough for that.
    #[must_use]
    pub fn age(&self) -> Option<Duration> {
        self.clock?.since(self.attributes.modified?)
    }

    /// How long it takes until nobody can write in the same moment as the last
    /// writer any more, or `None` if the target does not say enough for that.
    ///
    /// What is loaded after that cannot be replaced by a file with the same
    /// time, except by one that was written before and is only renamed.
    #[must_use]
    pub fn time_to_settle(&self) -> Option<Duration> {
        let (clock, change) = (self.clock?, self.attributes.last_change()?);
        Some(match clock.since(change) {
            Some(since) => SETTLED_AFTER.saturating_sub(since),
            None => SETTLED_AFTER.saturating_add(clock.distance(change)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes() -> Attributes {
        Attributes {
            size: Some(1),
            modified: Some(Moment::from_seconds(10)),
            changed: Some(Moment::from_seconds(10)),
            id: Some(1),
            version: Some(Version {
                value: "1".into(),
                is_weak: false,
            }),
        }
    }

    /// Every part tells a change, also if the target does not supply it any
    /// more.
    #[test]
    fn every_attribute_counts() {
        type Change = fn(&mut Attributes, bool);
        let changes: [Change; 5] = [
            |it, some| it.size = some.then_some(2),
            |it, some| it.modified = some.then_some(Moment::new(10, 1).unwrap()),
            |it, some| it.changed = some.then_some(Moment::new(10, 1).unwrap()),
            |it, some| it.id = some.then_some(2),
            |it, some| {
                it.version = some.then(|| Version {
                    value: "2".into(),
                    is_weak: false,
                });
            },
        ];
        assert!(attributes().is_same(&attributes()));
        for (number, change) in changes.into_iter().enumerate() {
            for is_some in [true, false] {
                let mut other = attributes();
                change(&mut other, is_some);
                assert!(!attributes().is_same(&other), "{number}");
                assert!(!other.is_same(&attributes()), "{number}");
                assert!(other.is_same(&other.clone()), "{number}");
            }
        }
    }

    /// The mark goes away shortly after a change, and the state is the same
    /// (NET-16).
    #[test]
    fn a_weak_version_is_the_same_as_a_strong_one() {
        let mut weak = attributes();
        weak.version.as_mut().unwrap().is_weak = true;
        assert!(weak.is_same(&attributes()));
        assert!(attributes().is_same(&weak));
    }

    fn look(clock: Option<Moment>, modified: Option<i64>, changed: Option<i64>) -> Look {
        Look {
            attributes: Attributes {
                modified: modified.map(Moment::from_seconds),
                changed: changed.map(Moment::from_seconds),
                ..attributes()
            },
            clock,
        }
    }

    fn at(seconds: i64, rest: u32) -> Option<Moment> {
        Moment::new(seconds, rest)
    }

    #[test]
    fn a_file_is_settled_three_seconds_after_the_last_change() {
        let seconds = Duration::from_secs;
        let zero = Duration::ZERO;
        for (look, expected) in [
            (look(at(13, 0), Some(10), None), Some(zero)),
            (look(at(99, 0), Some(10), Some(10)), Some(zero)),
            (look(at(10, 0), Some(10), None), Some(seconds(3))),
            (
                look(at(12, 999_999_999), Some(10), None),
                Some(Duration::from_nanos(1)),
            ),
            // The later one of both times counts.
            (look(at(13, 0), Some(10), Some(12)), Some(seconds(2))),
            (look(at(13, 0), Some(12), Some(10)), Some(seconds(2))),
            // A time in the future.
            (look(at(13, 0), Some(20), None), Some(seconds(10))),
            // Not enough is known.
            (look(None, Some(10), Some(10)), None),
            (look(at(99, 0), None, Some(10)), None),
            (look(at(99, 0), None, None), None),
        ] {
            assert_eq!(look.time_to_settle(), expected, "{look:?}");
            assert_eq!(look.is_proof(), expected == Some(zero), "{look:?}");
        }
    }

    /// The time of the last write counts, also if the file was changed in another
    /// way later.
    #[test]
    fn the_age_of_a_file() {
        for (look, expected) in [
            (look(at(17, 0), Some(10), Some(15)), Some(7)),
            (look(at(10, 0), Some(10), None), Some(0)),
            (look(at(9, 0), Some(10), None), None),
            (look(None, Some(10), None), None),
            (look(at(17, 0), None, Some(10)), None),
        ] {
            assert_eq!(look.age(), expected.map(Duration::from_secs), "{look:?}");
        }
    }

    /// The number of a file or the time of its last change tells that another
    /// file has taken its place. Size, time of writing and version do not.
    #[test]
    fn a_target_that_does_not_tell_of_renaming_proves_something_much_later() {
        for (has_id, changed, needed) in [
            (true, Some(10), 3),
            (true, None, 3),
            (false, Some(10), 3),
            (false, None, 600),
        ] {
            let is_proof = |clock: Option<Moment>| {
                let mut look = look(clock, Some(10), changed);
                look.attributes.id = has_id.then_some(1);
                look.is_proof()
            };
            assert!(is_proof(at(10 + needed, 0)));
            assert!(is_proof(at(100_000, 0)));
            assert!(!is_proof(at(9 + needed, 999_999_999)));
            assert!(!is_proof(at(9, 0)));
            assert!(!is_proof(None));
        }
    }

    #[test]
    fn a_temporary_file_gets_its_place_before_anybody_relies_on_its_time() {
        assert!(RENAMED_WITHIN + SETTLED_AFTER < WRITTEN_BEFORE);
    }
}
