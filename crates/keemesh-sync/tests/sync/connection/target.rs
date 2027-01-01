//! The way of a device as the target that the procedure knows.

use std::sync::Arc;

use keemesh_sync::target::{
    Capabilities, Condition, Control, Existing, Folder, Listing, Look, Place, Result, Target,
    TargetError,
};

use super::{Call, Connection, Protocol};
use crate::{
    network::Calm,
    server::{self, DATABASE, Request},
};

fn name_at(place: Place<'_>) -> &str {
    match place {
        Place::Database => DATABASE,
        Place::Beside(name) => name,
    }
}

impl Target for Connection<'_> {
    fn name(&self) -> &str {
        DATABASE
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            checks_versions: self.link.protocol == Protocol::WebDav,
            writes_in_place: self.link.writes_in_place,
            is_writable: self.link.is_writable && !self.device.is_read_only.get(),
            needs_extension: self.link.protocol == Protocol::WebDav,
        }
    }

    fn look(&mut self, place: Place<'_>, _: &dyn Control) -> Result<Option<Look>> {
        let call = match place {
            Place::Database => Call::LookDatabase,
            Place::Beside(_) => Call::LookBeside,
        };
        self.call(
            call,
            |target| target.look(place, &Calm),
            |this, world, trouble| this.look_at(world, name_at(place), trouble),
        )
    }

    fn load(&mut self, place: Place<'_>, limit: u64, _: &dyn Control) -> Result<Vec<u8>> {
        self.call(
            Call::Load,
            |target| target.load(place, limit, &Calm),
            |this, world, trouble| {
                let content = this.load_from(world, name_at(place), trouble)?;
                let is_right = u64::try_from(content.len()).unwrap() <= limit;
                is_right.then_some(content).ok_or(TargetError::TooLarge)
            },
        )
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        _: &dyn Control,
    ) -> Result<()> {
        let call = match place {
            Place::Database => Call::WriteDatabase,
            Place::Beside(_) => Call::WriteBeside,
        };
        let checked = match condition {
            Condition::IfMissing => server::Condition::IfMissing,
            Condition::IfVersion(version) => {
                assert!(self.capabilities().checks_versions);
                server::Condition::IfVersion(version.value.clone())
            }
            Condition::OverwriteUnseen => {
                assert!(self.link.overwrites_directly);
                server::Condition::Overwrite
            }
        };
        let request = Request::Write {
            name: name_at(place).to_owned(),
            content: Arc::new(content.to_vec()),
            condition: checked,
        };
        self.call(
            call,
            |target| target.write(place, content, condition, &Calm),
            |this, world, trouble| this.send(world, request, trouble),
        )
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        _: &dyn Control,
    ) -> Result<()> {
        assert!(!self.link.overwrites_directly || from == Place::Database);
        let request = Request::Rename {
            from: name_at(from).to_owned(),
            to: name_at(to).to_owned(),
            replaces: existing == Existing::Replace,
        };
        self.call(
            Call::Rename,
            |target| target.rename(from, to, existing, &Calm),
            |this, world, trouble| this.send(world, request, trouble),
        )
    }

    fn delete(&mut self, place: Place<'_>, _: &dyn Control) -> Result<()> {
        assert_ne!(place, Place::Database, "the database is never deleted");
        let request = Request::Delete {
            name: name_at(place).to_owned(),
        };
        self.call(
            Call::Delete,
            |target| target.delete(place, &Calm),
            |this, world, trouble| this.send(world, request, trouble),
        )
    }

    fn list(&mut self, folder: Folder, _: &dyn Control) -> Result<Listing> {
        self.call(
            Call::List,
            |target| target.list(folder, &Calm),
            |this, world, trouble| this.list_all(world, trouble),
        )
    }
}
