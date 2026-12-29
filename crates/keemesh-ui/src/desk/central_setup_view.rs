//! What the window shows of the setup of a central file ([`super::central_setup`]).

use keemesh_core::model::Time;
use keemesh_service::sync::{
    Certificate, Concern, EntryField, Expected, Moment, Party, ServerKind, ServerSetup,
};
use slint::{ComponentHandle, Model};

use super::{
    Desk,
    central_setup::places,
    convert::index,
    dialogs::OpenDialog,
    setup_dialog::{Goal, SetupDialog},
};
use crate::{
    generated::{CentralSetup, MainWindow, SecretInput, ServerItem, SetupConcern, SetupStep},
    presenter::date,
};

/// Where a problem with the file is shown. Before the folders are there, the file is
/// a part of the address. One that was chosen in the list has no field.
fn path_field(dialog: &SetupDialog) -> &'static str {
    match &dialog.folders {
        _ if dialog.step != SetupStep::Folders => "address",
        Some(folders) if folders.is_typed => "path",
        _ if dialog.goal.expected() == Expected::Nothing => "name",
        _ => "",
    }
}

impl Desk {
    /// What the window shows of a certificate.
    fn view_of(&self, kind: &str, address: String, certificate: &Certificate) -> SetupConcern {
        let party = |party: &Party| {
            let names = [party.name.as_deref(), party.organisation.as_deref()];
            let names: Vec<&str> = names.into_iter().flatten().collect();
            names.join(", ")
        };
        let day = |moment: Option<Moment>| {
            let time = moment.and_then(|moment| Time::from_unix(moment.seconds()));
            let text = |time| date::day_text(time, self.date_form(), self.local_time.as_ref());
            time.map(text).unwrap_or_default()
        };
        SetupConcern {
            kind: kind.into(),
            address: address.into(),
            owner: party(&certificate.owner).into(),
            issuer: party(&certificate.issuer).into(),
            valid_from: day(certificate.valid_from).into(),
            valid_until: day(certificate.valid_until).into(),
            fingerprint: certificate.fingerprint.to_string().into(),
            fingerprint_before: "".into(),
        }
    }

    fn concern_to_show(&self, dialog: &SetupDialog) -> SetupConcern {
        if let Some(seen) = &dialog.seen {
            let kind = if seen.is_accepted {
                "same-certificate"
            } else {
                "other-certificate"
            };
            let mut view = self.view_of(kind, dialog.typed.address.clone(), &seen.certificate);
            if let Some(before) = seen.before.filter(|_| !seen.is_accepted) {
                view.fingerprint_before = before.to_string().into();
            }
            return view;
        }
        let place = dialog.setup.as_ref().map(ServerSetup::place);
        match dialog.concerns.front() {
            Some(Concern::Certificate {
                address,
                certificate,
            }) => {
                let shown = place.and_then(|place| place.shown_at(*address));
                self.view_of("certificate", shown.unwrap_or_default(), certificate)
            }
            Some(concern) => SetupConcern {
                kind: match concern {
                    Concern::Unencrypted {
                        reads_password: true,
                    } => "readable-password",
                    Concern::Unencrypted { .. } => "unencrypted",
                    Concern::OldVersion => "old-version",
                    _ => "overwrites-directly",
                }
                .into(),
                address: place.map(|place| place.shown()).unwrap_or_default().into(),
                ..SetupConcern::default()
            },
            None => SetupConcern::default(),
        }
    }

    pub(super) fn show_central_setup(&self, window: &MainWindow) {
        let OpenDialog::CentralSetup(dialog) = &self.open_dialog else {
            return;
        };
        let page = window.global::<CentralSetup>();
        let has_places = page.get_places().row_count() > 0;
        if !has_places {
            let places: Vec<slint::SharedString> = places().map(Into::into).collect();
            page.set_places(places.as_slice().into());
        }
        page.set_creates(dialog.goal.expected() == Expected::Nothing);
        page.set_uses_present_file(dialog.uses_present_file());
        page.set_loads(dialog.goal == Goal::Load);
        page.set_place(dialog.kind.map_or("", ServerKind::code).into());
        page.set_shown(match dialog.step {
            SetupStep::Folders => dialog.name_of_top().into(),
            _ => dialog.typed.address.as_str().into(),
        });
        page.set_busy(dialog.is_busy());
        page.set_further(dialog.typed.has_further);
        page.set_user_fixed(
            matches!(dialog.goal, Goal::Change(..))
                && matches!(
                    dialog.kind,
                    Some(ServerKind::Nextcloud | ServerKind::OwnCloud)
                ),
        );
        let is_about_password = dialog.problem.code == "setup-password-missing"
            || dialog.problem.code == "target-sign-in-refused";
        let field = match dialog.problem.field {
            _ if is_about_password => "password",
            _ if !dialog.has_field => "",
            EntryField::Address => "address",
            EntryField::OtherAddress => "other-address",
            EntryField::Path => path_field(dialog),
            EntryField::User => "user",
        };
        page.set_problem_field(field.into());
        page.set_problem(dialog.problem.code.into());
        page.set_problem_detail(dialog.problem.detail.as_str().into());
        page.set_concern(self.concern_to_show(dialog));
        self.show_server_folder(&page, dialog);
        page.set_step(dialog.step);
    }

    fn show_server_folder(&self, page: &CentralSetup<'_>, dialog: &SetupDialog) {
        let folders = dialog.folders.as_ref().filter(|folders| folders.is_shown());
        let Some(folders) = folders else {
            return self.clear_server_folder(page);
        };
        let way = folders.path.iter().map(|name| name.as_str().into());
        self.lists.server_way.set(way.collect());
        let items = folders.shown.items.iter().map(|item| ServerItem {
            name: item.name.as_str().into(),
            is_folder: item.is_folder,
        });
        self.lists.server_items.set(items.collect());
        page.set_has_more(folders.shown.has_more);
        page.set_takes_files(folders.shown.takes_files);
        page.set_failure(folders.failure.into());
        page.set_current_item(index(folders.current));
        page.set_path_open(folders.is_open);
        page.set_path_typed(folders.is_typed);
        page.set_has_choice(dialog.choice().is_some());
        page.set_visits(folders.visits);
    }

    fn clear_server_folder(&self, page: &CentralSetup<'_>) {
        self.lists.server_way.set(Vec::new());
        self.lists.server_items.set(Vec::new());
        page.set_failure("".into());
        page.set_visits(0);
    }

    /// Nothing of a server stays in the window. The fields are kept while the
    /// generator is open above them.
    pub(super) fn clear_central_setup(&self, window: &MainWindow) {
        let page = window.global::<CentralSetup>();
        page.set_address("".into());
        page.set_other_address("".into());
        page.set_path("".into());
        page.set_name("".into());
        page.set_user("".into());
        page.set_shown("".into());
        self.clear_server_folder(&page);
        page.set_concern(SetupConcern::default());
        page.set_problem("".into());
        page.set_problem_detail("".into());
        if !matches!(&self.open_dialog, OpenDialog::Generator(dialog) if dialog.has_setup_below()) {
            self.secrets.empty(SecretInput::Server);
        }
    }
}
