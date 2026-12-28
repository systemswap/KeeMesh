//! One target on the way of a sync.

use std::{path::Path, sync::Arc};

use keemesh_sync::{
    procedure::{Job, Report},
    target::{Control, Target},
};

use super::{NetworkRules, SyncTarget, TargetPlace, TargetResult, TargetState};
use crate::{
    local_path::{Destination, LocalPath},
    storage::StepWatch,
};

/// A target with the access to it.
pub(super) struct Stop {
    target: SyncTarget,
    /// `None` if it must not be asked.
    access: Option<LocalPath>,
    /// How it stands if it is not asked.
    otherwise: TargetState,
}

impl Stop {
    /// Opens the way to a target, if the rules allow it.
    pub(super) fn find(
        target: SyncTarget,
        working_copy: &Path,
        rules: &dyn NetworkRules,
        watch: &Arc<StepWatch>,
        control: &dyn Control,
    ) -> Self {
        if !rules.allows(&target.place) {
            return Self::skip(target, TargetState::NoTrustedNetwork);
        }
        let TargetPlace::LocalPath(path) = &target.place;
        let destination = Destination {
            path: path.clone(),
            working_copy: working_copy.to_owned(),
            mount_point: target.mount_point.clone(),
            overwrites_directly: target.overwrites_directly,
        };
        Self {
            access: Some(LocalPath::find(destination, watch, control)),
            ..Self::skip(target, TargetState::NoTrustedNetwork)
        }
    }

    /// Leaves a target alone.
    pub(super) fn skip(target: SyncTarget, state: TargetState) -> Self {
        Self {
            target,
            access: None,
            otherwise: state,
        }
    }

    /// What the procedure needs, or `None` if the target must not be asked.
    pub(super) fn job(&mut self) -> Option<Job<'_>> {
        let target: &mut dyn Target = self.access.as_mut()?;
        Some(Job {
            target,
            known: self.target.known.clone(),
            agreed: self.target.agreed,
            overwrites_directly: self.target.overwrites_directly,
        })
    }

    /// Whether [`Stop::job`] gives something, and so there will be a report.
    pub(super) fn is_asked(&self) -> bool {
        self.access.is_some()
    }

    pub(super) fn result(self, report: Option<Report>) -> TargetResult {
        let Self {
            target,
            access,
            otherwise,
        } = self;
        let access = access.as_ref();
        let has_written = report.as_ref().is_some_and(|report| report.has_written);
        let (state, known) = match report {
            Some(report) => (TargetState::Asked(report.status), report.known),
            None => (otherwise, target.known),
        };
        let mount_point = access.and_then(LocalPath::mount_point).cloned();
        TargetResult {
            id: target.id,
            state: if access.is_some_and(LocalPath::is_working_copy) {
                TargetState::IsWorkingCopy
            } else {
                state
            },
            has_written,
            needs_look: has_written
                && access.is_some_and(|access| !access.capabilities().checks_versions),
            known,
            mount_point: mount_point.or(target.mount_point),
        }
    }
}
