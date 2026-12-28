//! Makes one list of two.
//!
//! A list has every key once. The order has to be the same on every device,
//! whichever list is the local one, and merging the result again must not
//! change it (SYNC-23).

use core::hash::Hash;
use std::collections::{HashMap, HashSet};

use super::side::{Both, Side};
use crate::{
    error::Result,
    memory::{add, collect, insert, out_of_memory, push},
};

/// The keys of both lists: those of the list that leads in its order, and
/// every other one behind the key that stands in front of it in its own list.
pub(super) fn unite_order<K: Copy + Eq + Hash>(leading: &[K], other: &[K]) -> Result<Vec<K>> {
    let mut places = HashMap::new();
    places.try_reserve(leading.len()).map_err(out_of_memory)?;
    places.extend(leading.iter().copied().zip(1usize..));
    // The new keys, with the number of leading ones in front of them and the
    // place in their own list.
    let mut added: Vec<(usize, usize, K)> = Vec::new();
    let mut place = 0;
    for (number, key) in other.iter().enumerate() {
        match places.get(key) {
            Some(found) => place = *found,
            None => push(&mut added, (place, number, *key))?,
        }
    }
    added.sort_unstable_by_key(|(place, number, _)| (*place, *number));
    let mut added = added.into_iter().peekable();
    let mut order = Vec::new();
    let length = leading.len().saturating_add(added.len());
    order.try_reserve_exact(length).map_err(out_of_memory)?;
    let mut leading = leading.iter();
    for place in 0usize.. {
        while let Some((.., key)) = added.next_if(|(own, ..)| *own == place) {
            order.push(key);
        }
        match leading.next() {
            Some(key) => order.push(*key),
            None => break,
        }
    }
    Ok(order)
}

/// Whose order leads if nothing else decides it: a list with all keys of the
/// other one, because it can be the result of an earlier merge, otherwise the
/// greater list.
pub(super) fn leading<K: Ord + Hash>(keys: &Both<Vec<K>>) -> Result<Side> {
    let mut known = HashSet::new();
    for key in &keys.local {
        add(&mut known, key)?;
    }
    let common = keys.remote.iter().filter(|key| known.contains(key));
    let common = common.count();
    Ok(
        match (keys.local.len() == common, keys.remote.len() == common) {
            (false, true) => Side::Local,
            (true, false) => Side::Remote,
            (true, true) | (false, false) => keys.greater(),
        },
    )
}

/// Unites two lists of values with keys. `choose` gets both values of a key
/// that both lists have.
pub(super) fn unite_lists<K: Copy + Ord + Hash, V>(
    lists: Both<Vec<(K, V)>>,
    mut choose: impl FnMut(K, Both<V>) -> Result<V>,
) -> Result<Vec<V>> {
    let keys = lists.as_ref();
    let keys = keys.try_map(|list| collect(list.iter().map(|(key, _)| *key)))?;
    let side = leading(&keys)?;
    let order = unite_order(keys.get(side), keys.get(side.other()))?;
    let mut values = lists.try_map(|list| {
        let mut values = HashMap::new();
        for (key, value) in list {
            insert(&mut values, key, value)?;
        }
        Ok(values)
    })?;
    let mut united = Vec::new();
    for key in order {
        let value = match (values.local.remove(&key), values.remote.remove(&key)) {
            (Some(local), Some(remote)) => choose(key, Both { local, remote })?,
            (Some(value), None) | (None, Some(value)) => value,
            (None, None) => continue,
        };
        push(&mut united, value)?;
    }
    Ok(united)
}

/// Gives each of several equal keys a number, so that no key occurs twice.
pub(super) fn numbered<K: Copy + Eq + Hash, V>(
    list: impl IntoIterator<Item = (K, V)>,
) -> Result<Vec<((K, usize), V)>> {
    let mut next: HashMap<K, usize> = HashMap::new();
    let mut numbered = Vec::new();
    for (key, value) in list {
        next.try_reserve(1).map_err(out_of_memory)?;
        let next = next.entry(key).or_insert(0);
        push(&mut numbered, ((key, *next), value))?;
        *next = next.saturating_add(1);
    }
    Ok(numbered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(leading: &[u8], other: &[u8]) -> Vec<u8> {
        unite_order(leading, other).unwrap()
    }

    #[test]
    fn what_only_one_list_has_comes_behind_its_neighbour() {
        assert_eq!(order(&[1, 2, 3], &[1, 7, 8, 3, 9]), [1, 7, 8, 2, 3, 9]);
        assert_eq!(order(&[1, 2], &[7, 2, 8, 1, 9]), [7, 1, 9, 2, 8]);
        assert_eq!(order(&[], &[2, 1]), [2, 1]);
        assert_eq!(order(&[2, 1], &[]), [2, 1]);
        assert_eq!(order(&[1, 2, 3], &[3, 2, 1]), [1, 2, 3]);
    }

    fn unite(local: &[u8], remote: &[u8]) -> Vec<u8> {
        let list = |keys: &[u8]| keys.iter().map(|key| (*key, *key)).collect::<Vec<_>>();
        let lists = Both {
            local: list(local),
            remote: list(remote),
        };
        unite_lists(lists, |_, both| Ok(both.local)).unwrap()
    }

    /// All pairs of lists of up to four different keys.
    #[test]
    fn the_order_is_the_same_in_both_directions_and_stays() {
        let mut lists: Vec<Vec<u8>> = vec![Vec::new()];
        for length in 0..4 {
            let longer = lists.iter().filter(|list| list.len() == length);
            let longer = longer.flat_map(|list| {
                let keys = (1..=4).filter(|key| !list.contains(key));
                keys.map(|key| [list.as_slice(), &[key]].concat())
            });
            let longer: Vec<Vec<u8>> = longer.collect();
            lists.extend(longer);
        }
        assert_eq!(lists.len(), 1 + 4 + 12 + 24 + 24);
        for one in &lists {
            for other in &lists {
                let united = unite(one, other);
                assert_eq!(united, unite(other, one), "{one:?} {other:?}");
                assert_eq!(united, unite(&united, one), "{one:?} {other:?}");
                assert_eq!(united, unite(other, &united), "{one:?} {other:?}");
                let mut keys = [one.as_slice(), other].concat();
                keys.sort_unstable();
                keys.dedup();
                let mut sorted = united.clone();
                sorted.sort_unstable();
                assert_eq!(sorted, keys);
            }
        }
    }
}
