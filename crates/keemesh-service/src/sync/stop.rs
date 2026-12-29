//! One target on the way of a sync.

use std::{path::Path, sync::Arc};

use keemesh_platform::Asking;
use keemesh_sync::{
    procedure::{Job, Report},
    status::{Problem, Status},
    target::{Control, Target, TargetError},
};

use super::{
    NetworkRules, SignIns, SyncTarget, TargetPlace, TargetResult, TargetState,
    server::{NoAccess, ServerPlace},
    sign_ins::NoPassword,
};
use crate::{
    local_path::{Destination, LocalPath},
    storage::StepWatch,
};

/// A target with the access to it.
pub(super) struct Stop {
    target: SyncTarget,
    /// `None` if it must not be asked.
    access: Option<Access>,
    /// How it stands if it is not asked.
    otherwise: TargetState,
}

/// The way to a target.
enum Access {
    LocalPath(LocalPath),
    Server(Box<dyn Target + Send>),
}

/// What all targets of one sync have in common.
pub(super) struct Travel<'a> {
    pub(super) working_copy: &'a Path,
    pub(super) rules: &'a dyn NetworkRules,
    pub(super) watch: &'a Arc<StepWatch>,
    pub(super) sign_ins: &'a SignIns,
    /// Whether the system may ask the user for a password.
    pub(super) asking: Asking,
    /// Whether the user has asked for this sync.
    pub(super) is_by_hand: bool,
    pub(super) control: &'a dyn Control,
}

impl Stop {
    /// Opens the way to a target, if the rules allow it. For a server, this gets the
    /// password, and nothing is sent yet.
    pub(super) fn find(target: SyncTarget, travel: &Travel<'_>) -> Self {
        if !travel.rules.allows(&target.place) {
            return Self::skip(target, TargetState::NoTrustedNetwork);
        }
        let access = match &target.place {
            TargetPlace::LocalPath(path) => {
                let destination = Destination {
                    path: path.clone(),
                    working_copy: travel.working_copy.to_owned(),
                    mount_point: target.mount_point.clone(),
                    overwrites_directly: target.overwrites_directly,
                };
                let found = LocalPath::find(destination, travel.watch, travel.control);
                Ok(Access::LocalPath(found))
            }
            TargetPlace::Server(server) => sign_in(server, &target, travel).map(Access::Server),
        };
        match access {
            Ok(access) => Self {
                access: Some(access),
                ..Self::skip(target, TargetState::NoTrustedNetwork)
            },
            Err(state) => Self::skip(target, state),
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
        let target: &mut dyn Target = match self.access.as_mut()? {
            Access::LocalPath(path) => path,
            Access::Server(server) => server.as_mut(),
        };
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
        let path = match &access {
            Some(Access::LocalPath(path)) => Some(path),
            _ => None,
        };
        let checks_versions = access.as_ref().map(|access| match access {
            Access::LocalPath(path) => path.capabilities().checks_versions,
            Access::Server(server) => server.capabilities().checks_versions,
        });
        let has_written = report.as_ref().is_some_and(|report| report.has_written);
        let (state, known) = match report {
            Some(report) => (TargetState::Asked(report.status), report.known),
            None => (otherwise, target.known),
        };
        let mount_point = path.and_then(LocalPath::mount_point).cloned();
        TargetResult {
            id: target.id,
            state: if path.is_some_and(LocalPath::is_working_copy) {
                TargetState::IsWorkingCopy
            } else {
                state
            },
            has_written,
            needs_look: has_written && checks_versions == Some(false),
            known,
            mount_point: mount_point.or(target.mount_point),
        }
    }
}

/// Makes the target for a server. The error is how it stands instead.
fn sign_in(
    server: &ServerPlace,
    target: &SyncTarget,
    travel: &Travel<'_>,
) -> Result<Box<dyn Target + Send>, TargetState> {
    let failed = |error| TargetState::Asked(Status::Failed(Problem::Target(error)));
    // One more attempt could lock this device out (NET-24).
    if target.is_refused && !travel.is_by_hand {
        return Err(failed(TargetError::SignInRefused));
    }
    let password = travel.sign_ins.password_of(
        target.id,
        server.secret,
        travel.asking,
        travel.is_by_hand,
        travel.control,
    );
    let password = password.map_err(|reason| match reason {
        NoPassword::Unknown => TargetState::NoPassword,
        NoPassword::Cancelled => TargetState::Asked(Status::Cancelled),
    })?;
    let access = server.access(password.expose(), target.overwrites_directly);
    access.map_err(|reason| match reason {
        NoAccess::NotAgreed => TargetState::NotAgreed,
        NoAccess::Wrong(error) => failed(error),
    })
}
