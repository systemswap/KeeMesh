//! Removes what interrupted attempts have left at a target (SYNC-28).

use std::time::Duration;

use super::{access::Access, names};
use crate::target::{Listed, Moment, Place};

/// Nobody still needs a temporary file after this time. The slowest upload is
/// over long before.
const LEFT_BEHIND_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Removes the temporary files of this program for this database, also those of
/// other devices, once they are old enough.
///
/// This is no part of the sync: whatever goes wrong here is tried again the next
/// time.
pub(super) fn remove(access: &mut Access<'_>) {
    let Ok(listing) = access.list() else {
        return;
    };
    let name = access.name();
    let all = listing.items.iter();
    for item in all.filter(|item| is_left_behind(item, &name, listing.clock)) {
        let _ = access.delete(Place::Beside(&item.name));
    }
}

/// Whether a file can be deleted. In every doubt it stays.
fn is_left_behind(item: &Listed, database: &str, clock: Option<Moment>) -> bool {
    let age = clock
        .zip(item.modified)
        .and_then(|(clock, modified)| clock.since(modified));
    !item.is_folder
        && names::is_temporary(&item.name, database)
        && age.is_some_and(|age| age > LEFT_BEHIND_AFTER)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every combination of what can be known of a file.
    #[test]
    fn only_old_files_of_our_own_are_deleted() {
        const DAY: i64 = 24 * 60 * 60;
        let at = Moment::from_seconds;
        for name in ["temporary", "with extension", "database", "other"] {
            for is_folder in [false, true] {
                for clock in [None, Some(at(10 * DAY))] {
                    for modified in [
                        None,
                        Some(at(9 * DAY - 1)),
                        Some(at(9 * DAY)),
                        Some(at(10 * DAY)),
                        Some(at(20 * DAY)),
                    ] {
                        let item = Listed {
                            name: match name {
                                "temporary" => ".a.kdbx.keemesh-tmp-0123456789abcdef".into(),
                                "with extension" => ".a-keemesh-tmp-0123456789abcdef.kdbx".into(),
                                "database" => "a.kdbx".into(),
                                _ => "a.kdbx.keemesh-tmp-0123456789abcdef".into(),
                            },
                            is_folder,
                            size: Some(1),
                            modified,
                        };
                        let expected = matches!(name, "temporary" | "with extension")
                            && !is_folder
                            && clock.is_some()
                            && modified == Some(at(9 * DAY - 1));
                        let found = is_left_behind(&item, "a.kdbx", clock);
                        assert_eq!(found, expected, "{item:?} {clock:?}");
                    }
                }
            }
        }
    }
}
