//! The login and the certificate of a central file that is in use, and where the
//! password is (NET-14, NET-24, SEC-43).

use std::{path::Path, sync::Arc};

use keemesh_core::{model::Uuid, secret::SecretText};
use keemesh_service::sync::{ServerPlace, TargetId, look_at_certificate};

use super::{
    Desk,
    central_setup::{Goal, Login, SetupDialog},
    dialogs::OpenDialog,
    tab::TabId,
};
use crate::{
    generated::{SecretInput, SetupStep},
    presenter::problem,
};

impl Desk {
    /// The database that is shown, its central file and the server of that.
    fn shown_server(&self) -> Option<(TabId, TargetId, ServerPlace)> {
        let id = self.usable_tab()?;
        let target = self.central(self.tab(id)?)?;
        Some((id, target.id(), target.place().server()?.clone()))
    }

    fn server_of(&self, id: TabId, target: TargetId) -> Option<ServerPlace> {
        let present = self.central(self.tab(id)?)?;
        let present = Some(present).filter(|present| present.id() == target)?;
        present.place().server().cloned()
    }

    /// The user wants to enter the password or another user.
    pub(super) fn change_server_login(&mut self) {
        let Some((id, target, server)) = self.shown_server() else {
            return;
        };
        self.secrets.empty(SecretInput::Server);
        let mut dialog = SetupDialog::new(Goal::Change(id, target), SetupStep::Login);
        dialog.kind = Some(server.kind);
        dialog.typed.address = server.shown();
        dialog.typed.user.clone_from(&server.user);
        self.open_dialog = OpenDialog::CentralSetup(Box::new(dialog));
        self.fill_setup();
    }

    /// The next sync signs in with it, once.
    pub(super) fn save_server_login(&mut self) {
        self.read_setup();
        let has_password = !self.secrets.is_empty(SecretInput::Server);
        let Some(dialog) = self.setup_dialog() else {
            return;
        };
        let Goal::Change(id, target) = dialog.goal else {
            return;
        };
        let user = dialog.typed.user.trim().to_owned();
        if user.is_empty() {
            return dialog.fail("setup-user-missing");
        }
        if !has_password {
            return dialog.fail("setup-password-missing");
        }
        let is_kept = dialog.remembers();
        let password = self.secrets.take(SecretInput::Server);
        self.open_dialog = OpenDialog::None;
        let Some(tab) = self.tab(id).filter(|tab| tab.has_content()) else {
            return;
        };
        let path = tab.session.path().to_owned();
        if self.server_of(id, target).is_none() {
            return;
        }
        let config = &mut self.config;
        config.change_server(&path, target, |server| server.user = user);
        config.note_new_password(&path, target);
        self.take_login(&path, target, Login { password, is_kept });
        self.save_config();
        self.sync_by_hand(id);
    }

    /// Hands a password over to the target that uses it, and to the store of the
    /// system if the user wants that. Until it is there, and if it cannot get
    /// there, it is in the memory only.
    pub(super) fn take_login(&mut self, database: &Path, target: TargetId, login: Login) {
        self.sign_ins.enter(target, login.password);
        let mut before = None;
        self.config.change_server(database, target, |server| {
            before = server.secret.take();
        });
        if !login.is_kept {
            return self.delete_secrets(before.into_iter().collect());
        }
        // Another database that has the same entry keeps its own login.
        let own = before.filter(|secret| !self.config.uses_secret(*secret));
        let Some(secret) = own.or_else(|| Uuid::new_random().ok()) else {
            return;
        };
        self.config
            .change_server(database, target, |server| server.secret = Some(secret));
        let sign_ins = Arc::clone(&self.sign_ins);
        let database = database.to_owned();
        self.jobs.run(
            move || sign_ins.keep(target, secret),
            move |desk, result| {
                let code = match result {
                    Some(Ok(())) => return,
                    Some(Err(error)) => error.code(),
                    None => problem::JOB_LOST,
                };
                let config = &mut desk.config;
                config.change_server(&database, target, |server| server.secret = None);
                desk.save_config();
                let mut tabs = desk.tabs.iter();
                let tab = tabs.find(|tab| tab.session.path() == database);
                desk.report_problem(tab.map(|tab| tab.id), code);
            },
        );
    }

    /// Removes the central files of a database except one from the configuration,
    /// with their passwords.
    pub(super) fn drop_targets(&mut self, database: &Path, except: Option<TargetId>) {
        let targets = self.config.targets(database).iter();
        let old: Vec<_> = targets
            .filter(|target| Some(target.id()) != except)
            .map(|target| {
                let server = target.place().server();
                (target.id(), server.and_then(|server| server.secret))
            })
            .collect();
        for (id, _) in &old {
            self.config.remove_target(database, *id);
            self.sign_ins.forget(*id);
        }
        let secrets = old.into_iter().filter_map(|(_, secret)| secret);
        self.delete_secrets(secrets.collect());
    }

    /// Deletes these passwords, unless another database needs them.
    fn delete_secrets(&mut self, mut secrets: Vec<Uuid>) {
        secrets.retain(|secret| !self.config.uses_secret(*secret));
        if secrets.is_empty() {
            return;
        }
        let sign_ins = Arc::clone(&self.sign_ins);
        self.jobs.run(
            move || {
                for secret in secrets {
                    // If the store is not there now, the entry stays in it. It
                    // leads nowhere any more.
                    let _ = sign_ins.delete(secret);
                }
            },
            |_, _| {},
        );
    }

    /// Asks the server for its certificate. No login is sent.
    pub(super) fn show_certificate(&mut self) {
        let Some((id, target, server)) = self.shown_server() else {
            return;
        };
        let mut dialog = SetupDialog::new(Goal::Change(id, target), SetupStep::Concern);
        dialog.kind = Some(server.kind);
        dialog.typed.address = server.shown();
        self.open_dialog = OpenDialog::CentralSetup(Box::new(dialog));
        let Some((token, control)) = self.begin_question() else {
            return;
        };
        self.jobs.run(
            move || look_at_certificate(&server, &control),
            move |desk, result| {
                let Some(dialog) = desk.setup_dialog_for(&token) else {
                    return;
                };
                match result {
                    Some(Ok(seen)) => dialog.seen = Some(seen),
                    Some(Err(error)) => dialog.fail(error.code()),
                    None => dialog.fail(problem::JOB_LOST),
                }
            },
        );
    }

    /// The user has compared the new certificate. From now on it is the only one
    /// that is accepted for this address.
    pub(super) fn accept_certificate(&mut self, id: TabId, target: TargetId) {
        let seen = self.setup_dialog().and_then(|dialog| dialog.seen.take());
        self.open_dialog = OpenDialog::None;
        let (Some(seen), Some(tab)) = (seen, self.tab(id)) else {
            return;
        };
        let path = tab.session.path().to_owned();
        self.config.change_server(&path, target, |server| {
            server.trust(seen.address, seen.certificate.fingerprint);
        });
        self.save_config();
        self.sync_by_hand(id);
    }

    /// The central file of the database that is shown was set up with another
    /// certificate.
    #[cfg(all(test, unix))]
    pub(crate) fn trust_for_test(
        &mut self,
        fingerprint: keemesh_service::sync::CertificateFingerprint,
    ) {
        let (id, target, _) = self.shown_server().unwrap();
        let path = self.tab(id).unwrap().session.path().to_owned();
        self.config
            .change_server(&path, target, |server| server.trust(0, fingerprint));
    }

    /// The generated password goes into the field for the server.
    pub(super) fn use_generated_for_server(&self, password: &SecretText) {
        self.secrets.replace(SecretInput::Server, password.expose());
    }
}
