//! The order that a user gives to the entries of a group (KDBX-10) on its way
//! to the other devices (SYNC-17a).

use keemesh_core::edit;

use super::*;

impl Device {
    /// Puts an entry at this place, so many seconds from now, and saves.
    fn put(&mut self, title: &str, position: usize, seconds: i64) {
        let put = |database: &mut Database, now: Time| {
            let top = &database.root;
            let mut entries = top.entries.iter();
            let entry = entries.find(|entry| entry.current.title() == title);
            let (entry, top) = (entry.unwrap().uuid(), top.uuid);
            let now = Time::from_seconds(now.seconds() + seconds);
            edit::move_to(database, entry, top, Some(position), now)
        };
        assert!(self.session.change(put).unwrap(), "{title} was elsewhere");
        self.save();
    }

    fn rename(&mut self, title: &str, new: &str) {
        let rename = |database: &mut Database, now: Time| {
            let mut entries = database.root.entries.iter();
            let entry = entries.find(|entry| entry.current.title() == title);
            let entry = entry.unwrap();
            let (uuid, mut version) = (entry.uuid(), entry.current.clone());
            version.set_field("Title", new.into(), false);
            edit::change_entry(database, uuid, version, now)
        };
        self.session.change(rename).unwrap();
        self.save();
    }

    /// The titles in their order.
    fn order(&self) -> String {
        titles(self.session.database().unwrap()).join(" ")
    }
}

/// Two devices that have the entries A to F, and their target.
fn two_devices(family: &Family) -> (Device, Device) {
    let mut one = family.device("first", &["one"]);
    let mut two = family.device("second", &["one"]);
    for title in ["A", "B", "C", "D", "E", "F"] {
        one.enter(title);
    }
    one.sync_well();
    two.sync_well();
    assert_eq!(two.order(), "A B C D E F");
    (one, two)
}

/// Lets both devices sync until nobody has anything new. Returns the order on
/// both of them and in the target.
fn sync_all(family: &Family, one: &mut Device, two: &mut Device) -> String {
    one.sync_well();
    two.sync_well();
    one.sync_well();
    let order = one.order();
    assert_eq!(two.order(), order);
    assert_eq!(titles_in(&family.target("one")).join(" "), order);
    // It stays so.
    for device in [two, one] {
        let result = device.sync_well();
        assert!(!result.targets[0].has_written && result.saved.is_none());
        assert_eq!(device.order(), order);
    }
    order
}

#[test]
fn a_new_order_and_a_change_of_an_entry_come_together() {
    for is_same_entry in [false, true] {
        let family = Family::new();
        let (mut one, mut two) = two_devices(&family);
        one.put("E", 1, 0);
        two.rename(if is_same_entry { "E" } else { "C" }, "New");
        let expected = if is_same_entry {
            "A New B C D F"
        } else {
            "A E B New D F"
        };
        assert_eq!(sync_all(&family, &mut one, &mut two), expected);
    }
}

#[test]
fn two_new_orders_become_the_same_one_on_both_devices() {
    // At the same time, and one after the other in both directions.
    for (first, second) in [(0, 0), (0, 5), (5, 0)] {
        let family = Family::new();
        let (mut one, mut two) = two_devices(&family);
        one.put("F", 0, first);
        one.put("B", 4, first);
        assert_eq!(one.order(), "F A C D B E");
        two.put("A", 5, second);
        two.put("D", 0, second);
        assert_eq!(two.order(), "D B C E F A");
        let order = sync_all(&family, &mut one, &mut two);
        let mut titles: Vec<&str> = order.split(' ').collect();
        titles.sort_unstable();
        assert_eq!(titles, ["A", "B", "C", "D", "E", "F"]);
        // The last one to change it decides.
        if first > second {
            assert_eq!(order, "F A C D B E");
        } else if first < second {
            assert_eq!(order, "D B C E F A");
        }
    }
}

#[test]
fn a_new_entry_and_a_new_order_come_together() {
    let family = Family::new();
    let (mut one, mut two) = two_devices(&family);
    one.put("F", 0, 0);
    two.enter("New");
    let order = sync_all(&family, &mut one, &mut two);
    let known: Vec<&str> = order.split(' ').filter(|title| *title != "New").collect();
    assert_eq!(known.join(" "), "F A B C D E");
    assert_eq!(order.matches("New").count(), 1);
}
