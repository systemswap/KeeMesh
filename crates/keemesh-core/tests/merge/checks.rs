//! Changed copies of the example.

use keemesh_core::model::Database;

use crate::example::database;

/// A copy of the example with a change.
pub(crate) fn with(change: impl FnOnce(&mut Database)) -> Database {
    let mut database = database();
    change(&mut database);
    database
}
