//! What has been entered for a group (UI-15).

use keemesh_core::{
    Result,
    edit::GroupProperties,
    model::{Group, Time, Uuid},
    secret::SharedText,
    xml,
};

use super::{
    date::{self, DateForm, LocalTime},
    icon::IconRef,
    icon_choice::{self, IconChoice},
    problem,
};

/// What is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    New { parent: Uuid },
    Existing { group: Uuid },
}

/// The state of the form.
#[derive(Debug)]
pub(crate) struct GroupForm {
    pub(crate) target: Target,
    base: GroupProperties,
    /// The icon in them is the one from the beginning, see `icon`.
    pub(crate) properties: GroupProperties,
    pub(crate) icon: IconChoice,
    pub(crate) expiry_text: String,
    base_expiry_text: String,
    /// The time behind the text from the beginning.
    base_expiry: Option<Time>,
}

/// Why the form cannot be saved. The codes are for the name and the expiry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Obstacles {
    pub(crate) name: Option<&'static str>,
    pub(crate) expiry: Option<&'static str>,
    pub(crate) notes: Option<&'static str>,
}

impl GroupForm {
    pub(crate) fn of_new(parent: Uuid) -> Self {
        // The icon of a folder, as for every new group.
        let properties = GroupProperties {
            icon: 48,
            ..GroupProperties::default()
        };
        Self::start(Target::New { parent }, properties, None, String::new())
    }

    pub(crate) fn of_existing(
        group: &Group,
        form: DateForm,
        local: &dyn LocalTime,
        now: Time,
    ) -> Result<Self> {
        let properties = GroupProperties::of(group)?;
        let expiry = date::expiry_to_show(properties.expiry, properties.expires, now);
        let text = expiry.map(|time| date::expiry_text(time, form, local));
        let target = Target::Existing { group: group.uuid };
        let text = text.unwrap_or_default();
        Ok(Self::start(target, properties, expiry, text))
    }

    fn start(
        target: Target,
        properties: GroupProperties,
        expiry: Option<Time>,
        expiry_text: String,
    ) -> Self {
        Self {
            target,
            icon: IconChoice::new(IconRef {
                number: properties.icon,
                custom: properties.custom_icon,
            }),
            base: properties.clone(),
            properties,
            base_expiry_text: expiry_text.clone(),
            base_expiry: expiry,
            expiry_text,
        }
    }

    /// Whether anything was entered that closing would lose.
    pub(crate) fn is_changed(&self) -> bool {
        self.properties != self.base || self.is_expiry_changed() || self.icon.is_changed()
    }

    fn is_expiry_changed(&self) -> bool {
        self.properties.expires != self.base.expires
            || (self.properties.expires && self.expiry_text != self.base_expiry_text)
    }

    /// The database has deleted icons, see [`IconChoice::forget`].
    pub(crate) fn forget_icons(&mut self, icons: &[Uuid], replacement: Option<Uuid>) {
        self.icon.forget(icons, replacement);
        for properties in [&mut self.properties, &mut self.base] {
            icon_choice::replace(&mut properties.custom_icon, icons, replacement);
        }
    }

    pub(crate) fn set_name(&mut self, text: &str) -> Result<()> {
        self.properties.name = SharedText::copy_of(text)?;
        Ok(())
    }

    pub(crate) fn set_notes(&mut self, text: &str) -> Result<()> {
        self.properties.notes = SharedText::copy_of(text)?;
        Ok(())
    }

    /// The exact time stays as long as the text for it is untouched.
    fn expiry(&self, local: &dyn LocalTime) -> Option<Time> {
        if self.expiry_text == self.base_expiry_text {
            self.base_expiry
        } else {
            date::parse(&self.expiry_text, local)
        }
    }

    pub(crate) fn obstacles(&self, local: &dyn LocalTime) -> Obstacles {
        let name = self.properties.name.expose();
        let unusable = |text: &str| (!xml::can_hold(text)).then_some(problem::CHARACTERS);
        Obstacles {
            name: if name.trim().is_empty() {
                Some(problem::NAME_MISSING)
            } else {
                unusable(name)
            },
            // What was in the file is never a problem.
            expiry: (self.properties.expires
                && self.is_expiry_changed()
                && self.expiry(local).is_none())
            .then_some(problem::DATE),
            notes: unusable(self.properties.notes.expose()),
        }
    }

    /// The properties to save.
    pub(crate) fn finish(&self, local: &dyn LocalTime) -> GroupProperties {
        let icon = self.icon.chosen();
        let mut properties = GroupProperties {
            icon: icon.number,
            custom_icon: icon.custom,
            ..self.properties.clone()
        };
        if properties.expires {
            properties.expiry = self.expiry(local);
        }
        properties
    }
}

#[cfg(test)]
mod tests {
    use keemesh_core::model::Value;

    use super::*;

    const NOW: Time = Time::from_seconds(100_000);

    struct Utc;

    impl LocalTime for Utc {
        fn offset_at(&self, _: i64) -> i32 {
            0
        }
    }

    #[test]
    fn a_group_needs_a_name() {
        let mut form = GroupForm::of_new(Uuid::ZERO);
        assert!(!form.is_changed());
        assert_eq!(form.obstacles(&Utc).name, Some(problem::NAME_MISSING));
        form.set_name("  ").unwrap();
        assert_eq!(form.obstacles(&Utc).name, Some(problem::NAME_MISSING));
        form.set_name("Example").unwrap();
        assert!(form.is_changed());
        assert_eq!(form.obstacles(&Utc), Obstacles::default());
        assert_eq!(form.finish(&Utc).name.expose(), "Example");
    }

    #[test]
    fn an_expiry_that_nobody_could_enter_stays_as_it_is() {
        for ends_of_time in [None, Some(0), Some(1), Some(315_537_897_599)] {
            let mut group = Group::new("Example").unwrap();
            let times = group.times.get_or_insert_default();
            if let Some(seconds) = ends_of_time {
                times.expiry = Value::Known(Time::from_seconds(seconds));
            }
            times.expires = Value::Known(true);
            let mut form = GroupForm::of_existing(&group, DateForm::German, &Utc, NOW).unwrap();
            form.set_name("Other").unwrap();
            assert_eq!(form.obstacles(&Utc), Obstacles::default());
            let expected = GroupProperties {
                name: SharedText::copy_of("Other").unwrap(),
                ..GroupProperties::of(&group).unwrap()
            };
            assert_eq!(form.finish(&Utc), expected);
        }
    }

    #[test]
    fn an_untouched_expiry_stays_exact() {
        let mut group = Group::new("Example").unwrap();
        let times = group.times.get_or_insert_default();
        times.expiry = Value::Known(Time::from_seconds(12_345));
        times.expires = Value::Known(true);
        let mut form = GroupForm::of_existing(&group, DateForm::German, &Utc, NOW).unwrap();
        assert!(!form.is_changed());
        assert_eq!(form.finish(&Utc), GroupProperties::of(&group).unwrap());
        form.expiry_text = "1.2.2030".to_owned();
        assert!(form.is_changed());
        assert_eq!(form.finish(&Utc).expiry, date::parse("2030-02-01", &Utc));
        form.expiry_text = "never".to_owned();
        assert_eq!(form.obstacles(&Utc).expiry, Some(problem::DATE));
    }

    #[test]
    fn a_date_that_is_over_is_not_offered_to_a_group_without_expiry() {
        let mut group = Group::new("Example").unwrap();
        let times = group.times.get_or_insert_default();
        times.expiry = Value::Known(Time::from_seconds(12_345));
        times.expires = Value::Known(false);
        let mut form = GroupForm::of_existing(&group, DateForm::German, &Utc, NOW).unwrap();
        assert_eq!(form.expiry_text, "");
        // The file keeps it.
        assert_eq!(form.finish(&Utc), GroupProperties::of(&group).unwrap());
        // It does not come back behind an empty field either.
        form.properties.expires = true;
        assert_eq!(form.obstacles(&Utc).expiry, Some(problem::DATE));
        form.expiry_text = "1.2.2030".to_owned();
        assert_eq!(form.obstacles(&Utc), Obstacles::default());
        assert_eq!(form.finish(&Utc).expiry, date::parse("2030-02-01", &Utc));
    }
}
