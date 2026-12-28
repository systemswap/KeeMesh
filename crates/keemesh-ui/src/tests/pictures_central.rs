//! Pictures of the page with the settings of a database, for people to look
//! at.

use std::path::Path;

use super::{
    central::{choose_central, create_central, state},
    fingers::{DESKTOP, PHONE},
    pictures::{Tour, take},
};
use crate::generated::Command;

fn central(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    let picture = |name: &str| {
        for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
            bench.resize(size);
            tour.picture(&format!("{name}-{layout}"));
        }
    };
    let local = tour.open_family();
    bench.unlock();
    picture("d0-sign-without-central");
    bench.run(Command::DatabaseSettings);
    picture("d1-none");
    choose_central(bench, &local);
    picture("d2-refused");
    let shared = bench.folder.path().join("Share");
    std::fs::create_dir(&shared).unwrap();
    let central = shared.join(local.file_name().unwrap());
    create_central(bench, &central);
    assert_eq!(state(bench), "synced");
    picture("d3-synced");
    std::fs::remove_file(&central).unwrap();
    bench.press("Sync now");
    picture("d4-gone");
    bench.press("Create it again…");
    picture("d5-question");
    bench.press("Back");
    bench.press("Done");
    picture("d6-notice");
    std::fs::copy(&local, &central).unwrap();
    bench.run(Command::StartPage);
    picture("e0-start");
    let other = shared.join(tour.name("Holiday.kdbx", "Ferienhaus.kdbx"));
    std::fs::copy(&local, &other).unwrap();
    bench.dialog.answer_later(vec![other]);
    bench.press("Load central database");
    picture("e1-load");
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_central_file() {
    take(&[central]);
}
