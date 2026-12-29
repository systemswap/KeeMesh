//! Points out that a file which is there already has a name that is not possible on
//! every device (DB-11). It is used all the same: nobody is locked out of a
//! database because of its name.

use std::path::Path;

use keemesh_service::file_name;

use super::{Desk, convert, tab::TabId};
use crate::generated::{Notice, Topic};

impl Desk {
    /// For the local file, after it was opened or has moved. The user can change
    /// its place, and the name with it (DB-07a).
    pub(super) fn point_out_file_name(&mut self, id: TabId) {
        let path = self.tab(id).map(|tab| tab.session.path().to_owned());
        self.point_out(id, Topic::NameNotEverywhere, path.as_deref());
    }

    /// For the central file, after it was chosen. The program never renames it,
    /// because other devices use it.
    pub(super) fn point_out_central_name(&mut self, id: TabId) {
        let central = self.tab(id).and_then(|tab| self.central(tab));
        let path = central.and_then(|target| match target.place().server() {
            Some(server) => Some(server.file_name().into()),
            None => target.place().path().map(Path::to_owned),
        });
        self.point_out(id, Topic::CentralNameNotEverywhere, path.as_deref());
    }

    /// A message about the former name goes in any case.
    fn point_out(&mut self, id: TabId, topic: Topic, path: Option<&Path>) {
        let Some(tab) = self.tab_mut(id) else { return };
        tab.notices.retain(|notice| notice.topic != topic);
        if let Some(path) = path.filter(|path| file_name::check(path).is_err()) {
            tab.notices.push(Notice {
                topic,
                first: convert::file_name(path).into(),
                ..Notice::default()
            });
        }
    }
}
