//! Pictures of a database.

use std::sync::Arc;

use keemesh_core::{
    icon::{Picture, find_same},
    model::{CustomIcon, CustomIcons},
    secret::SecretBytes,
};

use crate::{Work, assert_says, png};

fn icon(file: &[u8]) -> CustomIcon {
    CustomIcon {
        data: Arc::new(SecretBytes::from(file.to_vec())).into(),
        ..CustomIcon::default()
    }
}

/// Each of them has a file of 2 KiB and 16 million pixels. They are shown in the
/// same size as the wanted one.
#[test]
fn many_pictures_of_the_largest_size() {
    let prepare = || {
        let head = png::header(4096, 4096, 1, png::GREY, false);
        let large = png::file(&head, &[], &vec![&[0; 512][..]; 4096]);
        let wanted = png::plain(128, 128, &[7]);
        let mut icons = CustomIcons::default();
        icons.icons.extend((0..100).map(|_| icon(&large)));
        icons.icons.push(icon(&wanted));
        let work = move || {
            let wanted = Picture::decode(&wanted).unwrap().fingerprint();
            let is_found = find_same(&icons, &wanted).is_some();
            format!("{is_found}")
        };
        Box::new(work) as Work
    };
    let test = "icons::many_pictures_of_the_largest_size";
    assert_says(test, prepare, "true");
}
