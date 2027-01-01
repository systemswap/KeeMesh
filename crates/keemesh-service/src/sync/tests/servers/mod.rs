//! Central files on servers: the setup step by step, and the syncs after it. The
//! servers are those of the tests of `keemesh-sync`.

mod choice;
mod real;
mod setup;
mod smb;
mod syncs;

use core::fmt;
use std::{sync::atomic::Ordering, time::Duration};

use keemesh_core::{model::Uuid, secret::SecretText};
use keemesh_platform::testing::{MemorySecrets, StoreState};
use keemesh_sync::{target::TargetError, tls::CertificateFingerprint};

use super::*;
use crate::{
    JobControl,
    testing::webdav::{
        disk::Quirks,
        door::{Asks, Dav, LOGIN, Line, USER},
        support::{
            certificate::{Identity, Text},
            http::Answer,
        },
    },
};

/// A server that has the time of these devices.
fn serve(family: &Family, identity: Option<&Identity>) -> Dav {
    serve_with(family, identity, Quirks::default())
}

fn serve_with(family: &Family, identity: Option<&Identity>, quirks: Quirks) -> Dav {
    let clock = Arc::clone(&family.clock);
    Dav::new(identity, quirks, move || *clock.lock().unwrap())
}

/// What the user types for a server.
fn entry(address: &str, path: &str) -> ServerEntry {
    ServerEntry {
        address: address.to_owned(),
        other_address: String::new(),
        path: path.to_owned(),
        user: USER.to_owned(),
    }
}

/// The titles in a file at the server.
fn titles_at(dav: &Dav, name: &str) -> Vec<String> {
    let disk = dav.disk.lock().unwrap();
    let folder = TestFolder::new();
    let file = folder.path().join("copy.kdbx");
    fs::write(&file, disk.get(name).unwrap()).unwrap();
    sorted_titles_in(&file)
}

fn secret(text: &str) -> SecretText {
    text.to_owned().into()
}

/// The user agrees to everything and signs in with the right password.
fn set_up(setup: &mut ServerSetup, password: &str) -> CheckedPlace {
    let control = JobControl::default();
    for concern in setup.look(&control).unwrap() {
        setup.agree(&concern);
    }
    if let Some(concern) = setup.sign_in(&secret(password), &control).unwrap() {
        setup.agree(&concern);
    }
    setup.finish().unwrap()
}

/// The devices of these tests keep their passwords in this store.
struct Home {
    family: Family,
    store: MemorySecrets,
    is_real: bool,
}

impl Home {
    fn new() -> Self {
        let family = Family::new();
        breaks::set_clock(Some(Arc::clone(&family.clock)));
        Self {
            family,
            store: MemorySecrets::default(),
            is_real: false,
        }
    }

    /// The breaks are not skipped.
    fn new_with_real_breaks() -> Self {
        let home = Self::new();
        breaks::set_clock(None);
        Self {
            is_real: true,
            ..home
        }
    }

    fn device(&self, name: &str) -> Device {
        let mut device = self.family.device(name, &[]);
        if self.is_real {
            device.clock = None;
        }
        device.sign_ins = self.sign_ins();
        device
    }

    fn sign_ins(&self) -> Arc<SignIns> {
        Arc::new(SignIns::new(Arc::new(self.store.clone())))
    }

    /// The program ends and starts again, with the same configuration and the same
    /// store.
    fn restart(&self, device: &mut Device) {
        super::chosen::restart(device, &self.family);
        device.sign_ins = self.sign_ins();
    }

    fn configuration(&self) -> String {
        fs::read_to_string(self.family.folder.path().join("config/config.json")).unwrap()
    }
}

/// The device uses the place, and the password is kept in the store of the system.
fn use_place(device: &mut Device, checked: CheckedPlace, password: &str) -> TargetId {
    let id = device
        .config
        .add_checked_target(&device.path, checked)
        .unwrap();
    device.sign_ins.enter(id, secret(password));
    let kept = Uuid::new_random().unwrap();
    device
        .config
        .change_server(&device.path, id, |server| server.secret = Some(kept));
    device.sign_ins.keep(id, kept).unwrap();
    id
}
