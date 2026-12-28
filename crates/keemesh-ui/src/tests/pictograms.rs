//! Invented icons for the pictures of the program: simple shapes, drawn here.

/// The background of a pictogram and where its white shape is. Both places go
/// from -1 to 1.
pub(super) struct Pictogram {
    pub(super) color: [u8; 3],
    pub(super) shape: fn(f32, f32) -> bool,
}

/// Pixels per side.
const SIDE: u16 = 64;
/// So many places are looked at in every pixel, in both directions.
const PARTS: u16 = 4;

fn is_in_rounded_square(x: f32, y: f32) -> bool {
    let (side, radius) = (0.94, 0.36);
    let beyond = |place: f32| (place.abs() - (side - radius)).max(0.0);
    beyond(x).hypot(beyond(y)) <= radius
}

impl Pictogram {
    /// The picture as a PNG file.
    pub(super) fn file(&self) -> Vec<u8> {
        let all = SIDE * PARTS;
        let place = |pixel: u16, part: u16| {
            (f32::from(pixel * PARTS + part) + 0.5) / f32::from(all) * 2.0 - 1.0
        };
        let mut pixels = Vec::new();
        for row in 0..SIDE {
            for column in 0..SIDE {
                let (mut covered, mut white) = (0_u32, 0_u32);
                for (down, right) in (0..PARTS).flat_map(|a| (0..PARTS).map(move |b| (a, b))) {
                    let (x, y) = (place(column, right), place(row, down));
                    covered += u32::from(is_in_rounded_square(x, y));
                    white += u32::from((self.shape)(x, y));
                }
                let parts = u32::from(PARTS * PARTS);
                let mixed = |color: u8| {
                    let color = u32::from(color);
                    u8::try_from((color * (parts - white) + 255 * white) / parts).unwrap()
                };
                pixels.extend(self.color.map(mixed));
                pixels.push(u8::try_from(covered * 255 / parts).unwrap());
            }
        }
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, u32::from(SIDE), u32::from(SIDE));
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        file
    }
}

pub(super) const COLUMNS: Pictogram = Pictogram {
    color: [32, 92, 168],
    shape: |x, y| {
        let is_roof = (-0.62..-0.3).contains(&y) && x.abs() < (y + 0.62) * 2.1;
        let is_column =
            (-0.2..0.36).contains(&y) && [-0.42, 0.0, 0.42].iter().any(|at| (x - at).abs() < 0.09);
        let is_floor = (0.44..0.58).contains(&y) && x.abs() < 0.64;
        is_roof || is_column || is_floor
    },
};
pub(super) const LEAF: Pictogram = Pictogram {
    color: [62, 138, 66],
    shape: |x, y| {
        let is_leaf = (x + 0.38).hypot(y + 0.38) < 0.98 && (x - 0.38).hypot(y - 0.38) < 0.98;
        is_leaf && (x - y).abs() > 0.07
    },
};
pub(super) const BOOK: Pictogram = Pictogram {
    color: [156, 78, 44],
    shape: |x, y| (0.06..0.62).contains(&x.abs()) && (y - x.abs() * 0.22).abs() < 0.44,
};
pub(super) const RAILS: Pictogram = Pictogram {
    color: [190, 44, 52],
    shape: |x, y| {
        let is_rail = (x.abs() - 0.32 - y * 0.12).abs() < 0.07 && y.abs() < 0.66;
        let is_sleeper = x.abs() < 0.6 && [-0.42, 0.0, 0.42].iter().any(|at| (y - at).abs() < 0.06);
        is_rail || is_sleeper
    },
};
pub(super) const FLASH: Pictogram = Pictogram {
    color: [222, 152, 24],
    shape: |x, y| {
        let is_above = (-0.66..0.12).contains(&y) && (x + y * 0.5).abs() < 0.24;
        let is_below =
            (-0.12..0.66).contains(&y) && (x + y * 0.5 - 0.02).abs() < 0.24 * (0.66 - y) / 0.78;
        is_above && y < 0.12 || is_below
    },
};
pub(super) const SCREEN: Pictogram = Pictogram {
    color: [92, 62, 158],
    shape: |x, y| {
        let is_frame = x.abs() < 0.66 && (-0.5..0.3).contains(&y);
        let is_glass = x.abs() < 0.54 && (-0.38..0.18).contains(&y);
        let is_foot = x.abs() < 0.3 && (0.42..0.54).contains(&y);
        is_frame && !is_glass || is_foot
    },
};
pub(super) const PLUS: Pictogram = Pictogram {
    color: [20, 134, 144],
    shape: |x, y| (x.abs() < 0.17 && y.abs() < 0.56) || (y.abs() < 0.17 && x.abs() < 0.56),
};
pub(super) const RING: Pictogram = Pictogram {
    color: [70, 84, 102],
    shape: |x, y| (0.32..0.54).contains(&x.hypot(y)),
};
pub(super) const HEART: Pictogram = Pictogram {
    color: [206, 62, 116],
    shape: |x, y| {
        let (x, y) = (x * 1.75, -y * 1.75 + 0.14);
        (x * x + y * y - 1.0).powi(3) < x * x * y.powi(3)
    },
};
