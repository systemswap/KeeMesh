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

/// How far the clock of a target and the one of this device may move apart between
/// two looks (SYNC-10).
///
/// If they do so by more, somebody has set one of them, and the target may have
/// had the same time twice. The limit is far above what an answer usually needs on
/// its way, and far below [`WRITTEN_BEFORE`]: a smaller step back never gives a new
/// file the time of one that is that old.
///
/// If the file was younger than that at the first look, less is allowed: see
/// [`Look::is_clock_steady`].
pub const CLOCKS_MAY_PART: Duration = Duration::from_secs(30);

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
    /// well, unless the clock was set in between: see
    /// [`Look::proves_unchanged`]. Only the clock of the target counts. If it does
    /// not tell its time, or if the file comes from the future, nothing is proven.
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

    /// Whether the file certainly has the same content at a `later` look (SYNC-10).
    /// `then` and `now` are the times of both looks by the clock of this device.
    #[must_use]
    pub fn proves_unchanged(&self, then: Moment, later: &Self, now: Moment) -> bool {
        self.is_proof()
            && self.attributes.is_same(&later.attributes)
            && self.is_clock_steady(then, later, now)
    }

    /// Whether the clock of the target has gone on until a `later` look like the one
    /// of this device, which showed `then` and `now`.
    ///
    /// If not, one of them was set. When the clock of the target goes back, it gives
    /// the same time a second time, and a file from then can look like the one
    /// before. That the clock is behind shows this only until it has caught up.
    /// Without a time nobody knows.
    ///
    /// For that it has to go back by the age that the file had at the first look, or
    /// by a little less if it goes in large steps. So a smaller difference is
    /// allowed for a file that was new then.
    #[must_use]
    pub fn is_clock_steady(&self, then: Moment, later: &Self, now: Moment) -> bool {
        let passed_there = later.clock.zip(self.clock);
        let Some(there) = passed_there.and_then(|(later, earlier)| later.since(earlier)) else {
            return false;
        };
        let apart = match now.since(then) {
            Some(here) => there.abs_diff(here),
            // The clock of the device was set back.
            None => there.saturating_add(then.distance(now)),
        };
        let age = self.age().unwrap_or_default();
        apart <= CLOCKS_MAY_PART.min(age.saturating_sub(SETTLED_AFTER))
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

    /// Both clocks go on by the same time, with 30 seconds more or less.
    #[test]
    fn a_clock_that_was_set_is_noticed() {
        // What has passed by the clock of the target, and by the one of the device.
        for (there, here, expected) in [
            (0, 0, true),
            (1000, 1000, true),
            (1029, 1000, true),
            (1030, 1000, true),
            (1031, 1000, false),
            (971, 1000, true),
            (970, 1000, true),
            (969, 1000, false),
            (7200, 0, false),
            (0, 7200, false),
            // The one of the device was set back.
            (0, -30, true),
            (0, -31, false),
            (10, -20, true),
            (10, -21, false),
            // The one of the target is behind, whatever the other one says.
            (-1, 0, false),
            (-1, -1, false),
            (-7200, -7200, false),
            (i64::MAX - 10, i64::MIN + 10, false),
        ] {
            let first = look(at(10, 0), Some(-23), None);
            let later = look(at(10 + there, 0), Some(-23), None);
            let then = Moment::from_seconds(0);
            let is_steady = first.is_clock_steady(then, &later, Moment::from_seconds(here));
            assert_eq!(is_steady, expected, "{there} {here}");
            assert_eq!(
                first.proves_unchanged(then, &later, Moment::from_seconds(here)),
                expected,
                "{there} {here}"
            );
        }
        // One step beyond the limit, in both directions.
        let then = Moment::from_seconds(0);
        let now = Moment::from_seconds(1000);
        let first = look(at(10, 0), Some(-23), None);
        for clock in [at(1040, 1), at(979, 999_999_999)] {
            assert!(!first.is_clock_steady(then, &look(clock, Some(-23), None), now));
        }
    }

    /// A step back that is as long as the file was old gives a new file the same time.
    #[test]
    fn less_is_allowed_for_a_file_that_was_new() {
        let then = Moment::from_seconds(0);
        for (age, allowed) in [(3, 0), (4, 1), (13, 10), (32, 29), (33, 30), (600, 30)] {
            let first = look(at(1000, 0), Some(1000 - age), None);
            for (apart, expected) in [(allowed, true), (allowed + 1, false)] {
                for apart in [apart, -apart] {
                    let later = look(at(2000 + apart, 0), Some(1000 - age), None);
                    let is_steady = first.is_clock_steady(then, &later, Moment::from_seconds(1000));
                    assert_eq!(is_steady, expected, "{age} {apart}");
                }
            }
        }
        // Without a time of writing nobody knows how old it was.
        let first = look(at(1000, 0), None, None);
        let later = look(at(2001, 0), None, None);
        assert!(!first.is_clock_steady(then, &later, Moment::from_seconds(1000)));
    }

    /// If a target does not tell its time at one of the looks, nobody knows whether
    /// its clock was set.
    #[test]
    fn without_a_clock_nothing_is_proven() {
        let now = Moment::from_seconds(100);
        let with_clock = || look(at(100, 0), Some(10), Some(10));
        let without = || look(None, Some(10), Some(10));
        assert!(with_clock().proves_unchanged(now, &with_clock(), now));
        for (first, later) in [
            (with_clock(), without()),
            (without(), with_clock()),
            (without(), without()),
        ] {
            assert!(!first.is_clock_steady(now, &later, now));
            assert!(!first.proves_unchanged(now, &later, now));
        }
    }

    #[test]
    fn a_step_that_stays_unnoticed_is_far_smaller_than_the_age_that_counts() {
        assert!(RENAMED_WITHIN + CLOCKS_MAY_PART + SETTLED_AFTER < WRITTEN_BEFORE);
    }

    #[test]
    fn a_temporary_file_gets_its_place_before_anybody_relies_on_its_time() {
        assert!(RENAMED_WITHIN + SETTLED_AFTER < WRITTEN_BEFORE);
    }
}
