//! Bringing together what two programs have changed in the configuration.
//!
//! Only one program runs for each configuration (CFG-06). Where nobody can make sure of
//! that, such as on a file system without locks or beside an older version, two of them
//! write the same file. Then none may take back without a word what the other has written.
//!
//! So each change is looked at on its own: a setting, a database, a target. If both have
//! changed the same one, the program that writes now wins. What one of them has removed
//! does not come back with the next write of the other.

use serde_json::Value;

use super::{
    document::{DATABASES, MESSAGES, Object, RESCUED, key_of_database},
    moved::FORMER_FILES,
    target_document::{OF_LAST_SYNC, TARGETS, key_of_target},
};

/// The document `found` with everything that has changed from `known` to `own`.
pub(super) fn merge(known: &Object, own: &Object, found: &Object) -> Object {
    fields([known, own, found].map(Some), |name, versions| match name {
        DATABASES => Some(versions.elements(key_of_database, Versions::database)),
        "settings" | "window" | "generator" => {
            let inner = versions.map(|value| value?.as_object());
            Some(fields(inner, |_, versions| versions.newer()).into())
        }
        _ => versions.newer(),
    })
}

/// One value in the three documents. `None` where it is not there.
#[derive(Clone, Copy)]
struct Versions<'a> {
    /// As this program has read or written it last.
    known: Option<&'a Value>,
    /// As this program wants to have it.
    own: Option<&'a Value>,
    /// As it is in the file.
    found: Option<&'a Value>,
}

/// Brings three versions of an object together, each field on its own.
fn fields<'a>(
    [known, own, found]: [Option<&'a Object>; 3],
    merge: impl Fn(&str, Versions<'a>) -> Option<Value>,
) -> Object {
    let of = |object: Option<&'a Object>, name: &str| object?.get(name);
    let names = own.into_iter().flat_map(Object::keys);
    let others = found.into_iter().flat_map(Object::keys);
    let others = others.filter(|name| of(own, name).is_none());
    let merged = names.chain(others).filter_map(|name| {
        let versions = Versions {
            known: of(known, name),
            own: of(own, name),
            found: of(found, name),
        };
        Some((name.clone(), merge(name, versions)?))
    });
    merged.collect()
}

fn list(value: Option<&Value>) -> &[Value] {
    let list = value.and_then(Value::as_array);
    list.map_or(&[], Vec::as_slice)
}

impl<'a> Versions<'a> {
    fn map<T>(self, read: impl Fn(Option<&'a Value>) -> T) -> [T; 3] {
        [self.known, self.own, self.found].map(read)
    }

    /// The value in one piece: the one of this program if it has changed it.
    fn newer(self) -> Option<Value> {
        let is_old = self.own == self.known;
        let newer = if is_old { self.found } else { self.own };
        newer.cloned()
    }

    /// A list of values that only come and go.
    fn values(self) -> Value {
        let [known, own, found] = self.map(list);
        let kept = found.iter();
        let kept = kept.filter(|value| own.contains(value) || !known.contains(value));
        let new = own.iter();
        let new = new.filter(|value| !known.contains(value) && !found.contains(value));
        kept.chain(new).cloned().collect()
    }

    /// A list in which each element has a key. One without a key comes from a newer
    /// version of the program and stays as it is in the file.
    fn elements(
        self,
        key: impl Fn(&Value) -> Option<Value>,
        merge: impl Fn(Self) -> Option<Value>,
    ) -> Value {
        let [known, own, found] = self.map(list);
        let place_of = |list: &[Value], wanted: &Value| {
            let mut elements = list.iter();
            elements.position(|element| key(element).as_ref() == Some(wanted))
        };
        let merge = |wanted: &Value| {
            let [known, own, found] =
                [known, own, found].map(|list| list.get(place_of(list, wanted)?));
            let versions = Self { known, own, found };
            match (own, found) {
                // It is new, or the other program has removed it.
                (Some(only), None) | (None, Some(only)) => {
                    let stays = known.is_none() || versions.has_new_rescue();
                    stays.then(|| only.clone())
                }
                _ => merge(versions),
            }
        };
        let mut merged: Vec<Value> = Vec::new();
        for element in found {
            match key(element) {
                Some(key) => merged.extend(merge(&key)),
                None => merged.push(element.clone()),
            }
        }
        // What is only here comes behind the one that is before it here, or at the end.
        let mut before = None;
        for own_key in own.iter().filter_map(&key) {
            let is_only_here = place_of(found, &own_key).is_none();
            if let Some(new) = is_only_here.then(|| merge(&own_key)).flatten() {
                let place = before.map_or(merged.len(), |before| before + 1);
                merged.insert(place, new);
            }
            before = place_of(&merged, &own_key).or(before);
        }
        merged.into()
    }

    fn database(self) -> Option<Value> {
        let inner = self.map(|value| value?.as_object());
        let merged = fields(inner, |name, versions| match name {
            RESCUED | FORMER_FILES | MESSAGES => Some(versions.values()),
            TARGETS => Some(versions.elements(key_of_target, Versions::target)),
            _ => versions.newer(),
        });
        Some(merged.into())
    }

    /// A target stays in one piece: what is known of the last sync is about this place, and
    /// what the user has agreed to as well. What the user has set up counts more. Without the
    /// latest sync, the next one takes the file for a changed one, which is always right.
    fn target(self) -> Option<Value> {
        let [known, own, found] = self.map(|value| {
            let mut fields = value?.as_object()?.clone();
            fields.retain(|name, _| !OF_LAST_SYNC.contains(&name.as_str()));
            Some(fields)
        });
        if own == known && found != known {
            self.found.cloned()
        } else {
            self.newer()
        }
    }

    /// Whether an element that was removed names a rescued state of which nobody knew
    /// then. Without the note, nobody would find the file.
    fn has_new_rescue(self) -> bool {
        let [known, own, found] = self.map(|value| list(value.and_then(|it| it.get(RESCUED))));
        let mut left = own.iter().chain(found);
        left.any(|copy| !known.contains(copy))
    }
}
