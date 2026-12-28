//! The pictures of the icons in a database.
//!
//! They come from outside, so they are never decoded in the thread of the
//! window: that can take a while, and a decoder that fails must not take the
//! program with it (ICON-14). Whoever draws an icon asks for its picture; what
//! is missing is decoded after the drawing, and then everything is drawn again.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use keemesh_core::{
    icon::{Fingerprint, Picture},
    model::{CustomIcon, CustomIcons, Database, Uuid, Value},
    secret::SecretBytes,
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use super::{Desk, tab::TabId};
use crate::{
    generated::{ObjectIcon, PictureState},
    jobs::guarded,
    presenter::icon::IconRef,
};

/// Most pixels per side that are kept. No icon is drawn with more than 24, or
/// twice as many on a display with small pixels.
const KEPT: u32 = 48;

/// After this time a job hands out what it has decoded, so that the first
/// pictures appear while others still take a while.
const TURN: Duration = Duration::from_millis(40);

/// A picture that is ready to be drawn, on its way from another thread.
pub(super) struct Decoded {
    pub(super) pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub(super) fingerprint: Fingerprint,
}

impl Decoded {
    pub(super) fn of(picture: &Picture) -> Self {
        Self {
            pixels: made_small(picture),
            fingerprint: picture.fingerprint(),
        }
    }
}

/// What is known of a picture.
enum State {
    /// Nobody has asked for it.
    Unread,
    Ready(Image, Fingerprint),
    /// It cannot be shown. It stays in the file as it is.
    Unusable,
}

/// An icon of the database.
struct Slot {
    file: Option<Arc<SecretBytes>>,
    state: State,
    is_wanted: Cell<bool>,
}

/// The icons of a database with their pictures. They go when the database is
/// locked, and with them a job that still works for them.
#[derive(Default)]
pub(super) struct Pictures {
    slots: HashMap<Uuid, Slot>,
    /// What was asked for and is missing, the first one first.
    wanted: RefCell<Vec<Uuid>>,
    is_loading: bool,
    alive: Arc<()>,
}

/// Pictures that a job is to decode.
type Files = Vec<(Uuid, Arc<SecretBytes>)>;
/// What has come of them. `None`: it cannot be shown.
type Results = Vec<(Uuid, Arc<SecretBytes>, Option<Decoded>)>;

impl Pictures {
    /// Takes over the icons of the database after a change. A picture that is
    /// still the same is kept.
    pub(super) fn update(&mut self, database: &Database) {
        let mut before = std::mem::take(&mut self.slots);
        let icons = database.meta.custom_icons.iter();
        // The last one with an identifier counts, see `icon::own_icons`.
        for icon in icons.flat_map(|all| all.icons.iter().rev()) {
            let Some(uuid) = icon.uuid else { continue };
            let Entry::Vacant(place) = self.slots.entry(uuid) else {
                continue;
            };
            let file = icon.data.known().cloned();
            let is_same = |slot: &Slot| match (&slot.file, &file) {
                (Some(before), Some(now)) => Arc::ptr_eq(before, now),
                _ => false,
            };
            place.insert(match before.remove(&uuid).filter(is_same) {
                Some(slot) => slot,
                None => Slot {
                    state: if file.is_some() {
                        State::Unread
                    } else {
                        State::Unusable
                    },
                    file,
                    is_wanted: Cell::new(false),
                },
            });
        }
    }

    /// The icon as the window draws it. If the database does not have the
    /// picture that a group or an entry names, that is the built-in one
    /// (ICON-22).
    pub(super) fn icon(&self, icon: IconRef) -> ObjectIcon {
        let built_in = ObjectIcon {
            number: i32::try_from(icon.number).unwrap_or(0),
            ..ObjectIcon::default()
        };
        let slot = icon
            .custom
            .and_then(|uuid| Some((uuid, self.slots.get(&uuid)?)));
        let Some((uuid, slot)) = slot else {
            return built_in;
        };
        let (state, picture) = match &slot.state {
            State::Unread => {
                if !slot.is_wanted.replace(true) {
                    self.wanted.borrow_mut().push(uuid);
                }
                (PictureState::Loading, Image::default())
            }
            State::Ready(image, _) => (PictureState::Ready, image.clone()),
            State::Unusable => (PictureState::Unusable, Image::default()),
        };
        ObjectIcon {
            state,
            picture,
            ..built_in
        }
    }

    /// The icon with this picture, among those that are known (ICON-13).
    pub(super) fn find(&self, picture: &Fingerprint) -> Option<Uuid> {
        let mut slots = self.slots.iter();
        let found = slots.find(|(_, slot)| {
            matches!(&slot.state, State::Ready(_, fingerprint) if fingerprint == picture)
        });
        found.map(|(uuid, _)| *uuid)
    }

    /// All pictures that are known.
    pub(super) fn fingerprints(&self) -> HashMap<Fingerprint, Uuid> {
        let slots = self.slots.iter();
        let known = slots.filter_map(|(uuid, slot)| match slot.state {
            State::Ready(_, fingerprint) => Some((fingerprint, *uuid)),
            State::Unread | State::Unusable => None,
        });
        known.collect()
    }

    /// The icons whose picture is not known yet.
    pub(super) fn unread(&self) -> CustomIcons {
        let slots = self.slots.iter();
        let unread = slots.filter(|(_, slot)| matches!(slot.state, State::Unread));
        let icons = unread.map(|(uuid, slot)| CustomIcon {
            uuid: Some(*uuid),
            data: slot.file.clone().map_or(Value::Absent, Value::Known),
            ..CustomIcon::default()
        });
        CustomIcons {
            icons: icons.collect(),
            ..CustomIcons::default()
        }
    }

    /// Takes what is to be decoded next, if nothing is being decoded.
    fn begin(&mut self) -> Option<(Files, Weak<()>)> {
        if self.is_loading {
            return None;
        }
        let wanted = self.wanted.take();
        let files: Files = wanted
            .iter()
            .filter_map(|uuid| Some((*uuid, self.slots.get(uuid)?.file.clone()?)))
            .collect();
        self.is_loading = !files.is_empty();
        self.is_loading
            .then(|| (files, Arc::downgrade(&self.alive)))
    }

    /// Takes over what a job has decoded. What it did not get to is asked for
    /// again, if it is still drawn.
    fn take(&mut self, asked: &[Uuid], results: Option<Results>) {
        self.is_loading = false;
        for uuid in asked {
            if let Some(slot) = self.slots.get_mut(uuid) {
                slot.is_wanted.set(false);
                if results.is_none() {
                    // No thread could be started. It is not tried for ever.
                    slot.state = State::Unusable;
                }
            }
        }
        for (uuid, file, decoded) in results.into_iter().flatten() {
            let slot = self.slots.get_mut(&uuid);
            // It can have been replaced in the meantime.
            let is_same = |slot: &&mut Slot| {
                let now = slot.file.as_ref();
                now.is_some_and(|now| Arc::ptr_eq(now, &file))
            };
            if let Some(slot) = slot.filter(is_same) {
                slot.state = match decoded {
                    Some(new) => State::Ready(Image::from_rgba8(new.pixels), new.fingerprint),
                    None => State::Unusable,
                };
            }
        }
    }
}

/// Decodes as many pictures as fit into one turn, at least one. Stops when the
/// database is locked.
fn decode(files: Files, alive: &Weak<()>) -> Results {
    let start = Instant::now();
    let mut results = Results::new();
    for (uuid, file) in files {
        if alive.strong_count() == 0 || (!results.is_empty() && start.elapsed() >= TURN) {
            break;
        }
        // Each one for itself: a picture that breaks the decoder does not keep
        // the others from being shown.
        let decoded = guarded(|| {
            let picture = Picture::decode(file.expose()).ok()?;
            Some(Decoded::of(&picture))
        });
        results.push((uuid, file, decoded.flatten()));
    }
    results
}

/// The picture with at most [`KEPT`] pixels per side. Every new pixel is the
/// mean of those that it covers, so that fine lines do not vanish when a large
/// picture is drawn small.
fn made_small(picture: &Picture) -> SharedPixelBuffer<Rgba8Pixel> {
    let (width, height) = (picture.width(), picture.height());
    let longer = width.max(height);
    let small = |side: u32| match longer {
        0..=KEPT => side,
        _ => (side * KEPT / longer).max(1),
    };
    let mut target = SharedPixelBuffer::<Rgba8Pixel>::new(small(width), small(height));
    let (pixels, _) = picture.rgba().as_chunks::<4>();
    let (columns, rows) = (target.width(), target.height());
    // The pixels that the new one at a place covers.
    let covered =
        |place: u32, all: u32, count: u32| place * all / count..((place + 1) * all).div_ceil(count);
    let places = (0..rows).flat_map(|y| (0..columns).map(move |x| (x, y)));
    for (new, (x, y)) in target.make_mut_slice().iter_mut().zip(places) {
        // Colours count as much as they can be seen.
        let (mut sum, mut opacity, mut count) = ([0_u32; 3], 0_u32, 0_u32);
        for row in covered(y, height, rows) {
            for column in covered(x, width, columns) {
                let Some([red, green, blue, seen]) = pixels.get((row * width + column) as usize)
                else {
                    continue;
                };
                let seen = u32::from(*seen);
                for (sum, color) in sum.iter_mut().zip([red, green, blue]) {
                    *sum += u32::from(*color) * seen;
                }
                opacity += seen;
                count += 1;
            }
        }
        let mean = |sum: u32, count: u32| {
            let mean = (sum + count / 2).checked_div(count).unwrap_or(0);
            u8::try_from(mean).unwrap_or(u8::MAX)
        };
        let [red, green, blue] = sum.map(|sum| mean(sum, opacity));
        *new = Rgba8Pixel::new(red, green, blue, mean(opacity, count));
    }
    target
}

impl Desk {
    /// Starts to decode the pictures that were missing when the window was
    /// drawn.
    pub(super) fn load_pictures(&mut self) {
        for tab in &mut self.tabs {
            let id = tab.id;
            if let Some((files, alive)) = tab.pictures.begin() {
                let asked: Vec<Uuid> = files.iter().map(|(uuid, _)| *uuid).collect();
                let still = alive.clone();
                self.jobs.run(
                    move || decode(files, &alive),
                    move |desk, results| desk.pictures_decoded(id, &still, &asked, results),
                );
            }
        }
    }

    fn pictures_decoded(
        &mut self,
        id: TabId,
        alive: &Weak<()>,
        asked: &[Uuid],
        results: Option<Results>,
    ) {
        // After a lock, the pictures of the tab are others.
        let is_same =
            |tab: &&mut super::Tab| Weak::ptr_eq(alive, &Arc::downgrade(&tab.pictures.alive));
        if let Some(tab) = self.tab_mut(id).filter(is_same) {
            tab.pictures.take(asked, results);
            tab.view.draw_again();
        }
    }
}

#[cfg(test)]
mod tests {
    use keemesh_core::edit;

    use super::*;
    use crate::presenter::icon_choice::testing::picture;

    /// A picture in which every pixel has the same colour but one.
    fn dotted(side: u32, dot: [u8; 4], others: [u8; 4]) -> Picture {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let mut pixels = others.repeat((side * side) as usize);
        pixels[..4].copy_from_slice(&dot);
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        Picture::decode(&file).unwrap()
    }

    #[test]
    fn large_pictures_are_kept_small_and_keep_their_colours() {
        let (red, clear) = ([255, 0, 0, 255], [0, 200, 0, 0]);
        let small = made_small(&dotted(48, red, clear));
        assert_eq!((small.width(), small.height()), (48, 48));
        assert_eq!(small.as_slice()[0], Rgba8Pixel::new(255, 0, 0, 255));

        let large = made_small(&dotted(96, red, clear));
        assert_eq!((large.width(), large.height()), (48, 48));
        // Four pixels become one. What nobody sees does not change the colour.
        assert_eq!(large.as_slice()[0], Rgba8Pixel::new(255, 0, 0, 64));
        assert_eq!(large.as_slice()[1].a, 0);
        let even = made_small(&dotted(100, [9, 8, 7, 255], [9, 8, 7, 255]));
        assert!(
            even.as_slice()
                .iter()
                .all(|pixel| *pixel == Rgba8Pixel::new(9, 8, 7, 255))
        );
    }

    /// A database with a usable icon, one that is no picture, and one that is
    /// missing in it.
    fn database() -> (Database, [Uuid; 3]) {
        let now = keemesh_core::model::Time::now();
        let mut database = edit::new_database("Example", "Example", now).unwrap();
        let mut add = |file: Vec<u8>| edit::add_icon(&mut database, file.into(), "", now).unwrap();
        let icons = [
            add(picture([1, 2, 3])),
            add(b"no picture".to_vec()),
            Uuid::from_bytes([7; 16]),
        ];
        (database, icons)
    }

    fn state(pictures: &Pictures, icon: Uuid) -> PictureState {
        let icon = IconRef {
            number: 5,
            custom: Some(icon),
        };
        pictures.icon(icon).state
    }

    fn turn(pictures: &mut Pictures) -> usize {
        let Some((files, alive)) = pictures.begin() else {
            return 0;
        };
        let asked: Vec<Uuid> = files.iter().map(|(uuid, _)| *uuid).collect();
        let results = decode(files, &alive);
        pictures.take(&asked, Some(results));
        asked.len()
    }

    #[test]
    fn a_picture_is_decoded_when_it_is_drawn_and_only_once() {
        let (mut database, [good, bad, missing]) = database();
        let mut pictures = Pictures::default();
        pictures.update(&database);
        assert!(pictures.begin().is_none());
        assert_eq!(state(&pictures, missing), PictureState::None);
        for icon in [good, bad, good] {
            assert_eq!(state(&pictures, icon), PictureState::Loading);
        }
        assert_eq!(turn(&mut pictures), 2);
        assert_eq!(state(&pictures, good), PictureState::Ready);
        assert_eq!(state(&pictures, bad), PictureState::Unusable);
        assert_eq!((pictures.fingerprints().len(), turn(&mut pictures)), (1, 0));

        // Another change leaves them alone, a new picture does not.
        pictures.update(&database);
        assert_eq!(state(&pictures, good), PictureState::Ready);
        let now = keemesh_core::model::Time::now();
        edit::replace_icon_image(&mut database, good, picture([9, 9, 9]).into(), now).unwrap();
        pictures.update(&database);
        assert_eq!(state(&pictures, good), PictureState::Loading);
        database.meta.custom_icons = None;
        pictures.update(&database);
        assert_eq!(state(&pictures, good), PictureState::None);
        // The job for the picture before it finds nobody any more.
        assert_eq!(turn(&mut pictures), 0);
    }

    #[test]
    fn a_job_stops_when_the_database_is_locked() {
        let (database, [good, ..]) = database();
        let mut pictures = Pictures::default();
        pictures.update(&database);
        state(&pictures, good);
        let (files, alive) = pictures.begin().unwrap();
        drop(pictures);
        assert!(decode(files, &alive).is_empty());
    }

    #[test]
    fn without_a_thread_nothing_is_tried_for_ever() {
        let (database, [good, ..]) = database();
        let mut pictures = Pictures::default();
        pictures.update(&database);
        state(&pictures, good);
        pictures.begin().unwrap();
        pictures.take(&[good], None);
        assert_eq!(state(&pictures, good), PictureState::Unusable);
        assert!(pictures.begin().is_none());
    }
}
