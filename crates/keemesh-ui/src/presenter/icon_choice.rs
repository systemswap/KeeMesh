//! The icon that a form has for an entry or a group, and the icons that were
//! added in the form (ICON-21a).
//!
//! What was added belongs to the form: it comes into the database together
//! with everything else in the form, in one change, and it is gone when the
//! form is closed without saving.

use std::{collections::HashMap, sync::Arc};

use keemesh_core::{
    Result, edit,
    icon::Fingerprint,
    model::{Database, Time, Uuid},
    secret::SecretBytes,
};

use super::icon::IconRef;

/// An icon that is not in the database yet.
#[derive(Debug, Clone)]
pub(crate) struct NewIcon {
    /// Names the icon in the form. The database gives it another identifier.
    pub(crate) uuid: Uuid,
    pub(crate) name: String,
    /// The picture as it will be stored.
    pub(crate) file: Arc<SecretBytes>,
    pub(crate) fingerprint: Fingerprint,
}

/// Icons that wait for the change that brings them into the database.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewIcons(Vec<NewIcon>);

/// What has become of new icons in the database: for each of them the
/// identifier before and the one in the database.
#[derive(Debug, Default)]
pub(crate) struct Stored(pub(crate) Vec<(Uuid, Uuid)>);

impl Stored {
    /// The identifier in the database.
    pub(crate) fn in_database(&self, icon: Uuid) -> Uuid {
        let found = self.0.iter().find(|(before, _)| *before == icon);
        found.map_or(icon, |(_, in_database)| *in_database)
    }
}

impl NewIcons {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &NewIcon> {
        self.0.iter()
    }

    /// The one with this picture (ICON-13).
    pub(crate) fn find(&self, picture: &Fingerprint) -> Option<&NewIcon> {
        self.0.iter().find(|icon| icon.fingerprint == *picture)
    }

    pub(crate) fn get(&self, icon: Uuid) -> Option<&NewIcon> {
        self.0.iter().find(|new| new.uuid == icon)
    }

    pub(crate) fn push(&mut self, icon: NewIcon) {
        self.0.push(icon);
    }

    /// Gives an icon the picture of another one. It keeps its name and its
    /// identifier. Returns whether it is one of these.
    pub(crate) fn replace_picture(&mut self, icon: Uuid, other: &NewIcon) -> bool {
        let Some(new) = self.0.iter_mut().find(|new| new.uuid == icon) else {
            return false;
        };
        new.file = Arc::clone(&other.file);
        new.fingerprint = other.fingerprint;
        true
    }

    /// Gives an icon another name. `None` if it is not one of these.
    ///
    /// # Errors
    ///
    /// The database would not take the name.
    pub(crate) fn rename(&mut self, icon: Uuid, name: &str, now: Time) -> Option<Result<()>> {
        let new = self.0.iter_mut().find(|new| new.uuid == icon)?;
        Some(check_name(name, now).map(|()| name.clone_into(&mut new.name)))
    }

    /// Adds the icons to the database. `known` are the pictures that the
    /// database has: one that has come into it in the meantime is used and not
    /// stored a second time (ICON-13).
    ///
    /// This is part of the change that saves what uses the icons.
    pub(crate) fn store(
        &self,
        database: &mut Database,
        known: &HashMap<Fingerprint, Uuid>,
        now: Time,
    ) -> Result<Stored> {
        let mut stored = Stored::default();
        for new in &self.0 {
            let same = known.get(&new.fingerprint);
            let same = same.filter(|icon| database.meta.custom_icon(**icon).is_some());
            let icon = match same {
                Some(icon) => *icon,
                None => {
                    let file = SecretBytes::copy_of(new.file.expose())?;
                    edit::add_icon(database, file, &new.name, now)?
                }
            };
            stored.0.push((new.uuid, icon));
        }
        Ok(stored)
    }
}

/// The database checks a name when it gets the icon. An empty one says now
/// whether it would take it, before the user saves the form.
fn check_name(name: &str, now: Time) -> Result<()> {
    let mut empty = edit::new_database("", "", now)?;
    let file = SecretBytes::copy_of(b"")?;
    edit::add_icon(&mut empty, file, name, now).map(|_| ())
}

/// The icon in a form.
#[derive(Debug)]
pub(crate) struct IconChoice {
    chosen: IconRef,
    /// The icon with which the form was opened.
    base: IconRef,
    /// What was added in the form.
    pub(crate) new: NewIcons,
}

impl IconChoice {
    pub(crate) fn new(icon: IconRef) -> Self {
        Self {
            chosen: icon,
            base: icon,
            new: NewIcons::default(),
        }
    }

    pub(crate) fn chosen(&self) -> IconRef {
        self.chosen
    }

    /// Whether closing the form would lose something.
    pub(crate) fn is_changed(&self) -> bool {
        self.chosen != self.base || !self.new.is_empty()
    }

    /// Chooses a built-in icon.
    pub(crate) fn choose_built_in(&mut self, number: u32) {
        self.chosen = IconRef {
            number,
            custom: None,
        };
    }

    /// Chooses an icon of the database or of the form. The number of the
    /// built-in one stays: programs that show no pictures use it.
    pub(crate) fn choose_own(&mut self, icon: Uuid) {
        self.chosen.custom = Some(icon);
    }

    /// Takes an icon away that was added in the form. If it was the chosen
    /// one, the icon from the beginning comes back. Returns whether it was one
    /// of the form.
    pub(crate) fn take_back(&mut self, icon: Uuid) -> bool {
        let before = self.new.0.len();
        self.new.0.retain(|new| new.uuid != icon);
        let is_new = self.new.0.len() != before;
        if is_new && self.chosen.custom == Some(icon) {
            self.chosen = self.base;
        }
        is_new
    }

    /// The database has deleted icons and gives `replacement` to whatever had
    /// one of them (ICON-22). The same happens here, so that saving neither
    /// refers to an icon that is gone nor counts this as a change.
    pub(crate) fn forget(&mut self, icons: &[Uuid], replacement: Option<Uuid>) {
        for icon in [&mut self.chosen, &mut self.base] {
            replace(&mut icon.custom, icons, replacement);
        }
    }
}

/// Gives a reference the replacement if it names one of the icons.
pub(crate) fn replace(reference: &mut Option<Uuid>, icons: &[Uuid], replacement: Option<Uuid>) {
    if reference.is_some_and(|icon| icons.contains(&icon)) {
        *reference = replacement;
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use keemesh_core::{icon, model::Uuid};

    use super::{Arc, NewIcon};

    /// The smallest picture in one colour, as a PNG file.
    pub(crate) fn picture(color: [u8; 3]) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&color).unwrap();
        writer.finish().unwrap();
        file
    }

    pub(crate) fn new_icon(name: &str, shade: u8) -> NewIcon {
        let imported = icon::import(&picture([shade; 3])).unwrap();
        NewIcon {
            uuid: Uuid::new_random().unwrap(),
            name: name.to_owned(),
            file: Arc::new(imported.file),
            fingerprint: imported.picture.fingerprint(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{testing::new_icon, *};

    const NOW: Time = Time::from_seconds(1_000);

    fn icon(number: u32, custom: Option<Uuid>) -> IconRef {
        IconRef { number, custom }
    }

    #[test]
    fn what_was_added_is_chosen_and_can_be_taken_back() {
        let start = icon(7, Some(Uuid::from_bytes([1; 16])));
        let mut choice = IconChoice::new(start);
        assert!(!choice.is_changed());
        let [one, two] = [("One", 1), ("Two", 2)].map(|(name, shade)| new_icon(name, shade));
        let ids = [one.uuid, two.uuid];
        for new in [one, two] {
            choice.choose_own(new.uuid);
            choice.new.push(new);
        }
        assert_eq!(choice.chosen(), icon(7, Some(ids[1])));
        // Another one is chosen, and yet something would be lost.
        choice.choose_own(Uuid::from_bytes([1; 16]));
        assert!(choice.chosen() == start && choice.is_changed());

        choice.choose_own(ids[0]);
        assert!(choice.take_back(ids[1]));
        assert_eq!(choice.chosen().custom, Some(ids[0]));
        assert!(choice.take_back(ids[0]));
        assert_eq!(choice.chosen(), start);
        assert!(!choice.is_changed() && !choice.take_back(ids[0]));
    }

    #[test]
    fn a_deleted_icon_is_replaced_without_a_change() {
        let [gone, other, new] = [1, 2, 3].map(|number| Uuid::from_bytes([number; 16]));
        let mut choice = IconChoice::new(icon(4, Some(gone)));
        choice.forget(&[gone], Some(new));
        assert!(choice.chosen() == icon(4, Some(new)) && !choice.is_changed());
        choice.choose_own(other);
        choice.forget(&[other, new], None);
        assert!(choice.chosen() == icon(4, None) && !choice.is_changed());
    }

    #[test]
    fn a_new_icon_gets_another_picture_and_another_name() {
        let mut icons = NewIcons::default();
        let (one, two) = (new_icon("One", 1), new_icon("Two", 2));
        let other = Uuid::from_bytes([1; 16]);
        let id = one.uuid;
        icons.push(one);
        assert!(icons.replace_picture(id, &two) && !icons.replace_picture(other, &two));
        let changed = icons.get(id).unwrap();
        assert_eq!(changed.name, "One");
        assert!(changed.fingerprint == two.fingerprint);
        assert_eq!(changed.file.expose(), two.file.expose());

        assert!(icons.rename(other, "Three", NOW).is_none());
        // What the database would refuse is refused here already.
        assert!(icons.rename(id, &"x".repeat(65), NOW).unwrap().is_err());
        assert_eq!(icons.get(id).unwrap().name, "One");
        icons.rename(id, "Three", NOW).unwrap().unwrap();
        assert_eq!(icons.get(id).unwrap().name, "Three");
    }

    #[test]
    fn new_icons_are_stored_but_no_picture_twice() {
        let mut database = edit::new_database("Example", "Example", NOW).unwrap();
        let there = new_icon("There", 1);
        let file = SecretBytes::copy_of(there.file.expose()).unwrap();
        let there_uuid = edit::add_icon(&mut database, file, "There", NOW).unwrap();
        let known = HashMap::from([(there.fingerprint, there_uuid)]);

        let mut added = NewIcons::default();
        let (new, same) = (new_icon("New", 2), new_icon("Same", 1));
        let ids = [new.uuid, same.uuid];
        assert!(added.find(&same.fingerprint).is_none());
        added.push(new);
        added.push(same);
        assert_eq!(added.find(&there.fingerprint).unwrap().name, "Same");
        let stored = added.store(&mut database, &known, NOW).unwrap();
        assert_eq!(stored.in_database(ids[1]), there_uuid);
        let icons = &database.meta.custom_icons.as_ref().unwrap().icons;
        assert_eq!(icons.len(), 2);
        assert_eq!(icons[1].uuid, Some(stored.in_database(ids[0])));
        assert_eq!(icons[1].name.as_ref().unwrap().expose(), "New");
        assert_eq!(stored.in_database(there_uuid), there_uuid);

        // It was deleted in the meantime.
        database.meta.custom_icons = None;
        let stored = added.store(&mut database, &known, NOW).unwrap();
        assert_ne!(stored.in_database(ids[1]), there_uuid);
    }
}
