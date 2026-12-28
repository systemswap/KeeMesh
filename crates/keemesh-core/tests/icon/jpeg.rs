//! Builds JPEG files of squares with a single colour, so that every variant
//! of the format can be tried without a program that writes it.

/// How the picture data is divided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Passes {
    /// Everything in one pass.
    One,
    /// One colour after the other.
    PerColour,
    /// The method that shows a rough picture first.
    Progressive,
}

#[derive(Debug, Clone)]
pub(crate) struct Jpeg {
    pub(crate) width: u16,
    pub(crate) height: u16,
    /// For each colour how many squares it has in a unit, across and down.
    pub(crate) factors: Vec<(u8, u8)>,
    pub(crate) passes: Passes,
    /// Sections in front of the picture.
    pub(crate) sections: Vec<u8>,
}

impl Jpeg {
    pub(crate) fn new(width: u16, height: u16, colours: usize) -> Self {
        Self {
            width,
            height,
            factors: vec![(1, 1); colours],
            passes: Passes::One,
            sections: Vec::new(),
        }
    }

    /// The file. `value` gives the value of a colour in a square of 8 x 8
    /// pixels, counted for this colour.
    pub(crate) fn file(&self, value: impl Fn(usize, usize, usize) -> u8) -> Vec<u8> {
        let mut file = vec![0xFF, 0xD8];
        file.extend(&self.sections);
        // With eight as the only divisor, the first number of a square is
        // its brightness, and all others are zero.
        file.extend(section(0xDB, &[&[0][..], &[8; 64]].concat()));
        let marker = if self.passes == Passes::Progressive {
            0xC2
        } else {
            0xC0
        };
        file.extend(self.frame(marker));
        // Lengths of the numbers from 0 to 11 with a code of four bits each.
        let lengths: Vec<u8> = (0..12).collect();
        let four = [&[0, 0, 0, 0, 12][..], &[0; 12], &lengths].concat();
        file.extend(section(0xC4, &four));
        // The end of a square with a code of one bit.
        let end = [&[0x10, 1][..], &[0; 15], &[0]].concat();
        file.extend(section(0xC4, &end));

        let all: Vec<usize> = (0..self.factors.len()).collect();
        match self.passes {
            Passes::One => file.extend(self.scan(&all, (0, 63), &value)),
            Passes::PerColour => {
                for colour in all {
                    file.extend(self.scan(&[colour], (0, 63), &value));
                }
            }
            Passes::Progressive => {
                file.extend(self.scan(&all, (0, 0), &value));
                for colour in all {
                    file.extend(self.scan(&[colour], (1, 63), &value));
                }
            }
        }
        file.extend([0xFF, 0xD9]);
        file
    }

    pub(crate) fn frame(&self, marker: u8) -> Vec<u8> {
        let mut frame = vec![8];
        frame.extend(self.height.to_be_bytes());
        frame.extend(self.width.to_be_bytes());
        frame.push(u8::try_from(self.factors.len()).unwrap());
        for (id, (across, down)) in (1..).zip(&self.factors) {
            frame.extend([id, across << 4 | down, 0]);
        }
        section(marker, &frame)
    }

    /// Squares of a colour in the whole picture, across and down.
    fn squares(&self, colour: usize) -> (usize, usize) {
        let (most_across, most_down) = self.most();
        let (across, down) = self.factors[colour];
        let count = |size: u16, factor: u8, most: u8| {
            let size = usize::from(size) * usize::from(factor);
            size.div_ceil(8 * usize::from(most))
        };
        let across = count(self.width, across, most_across);
        (across, count(self.height, down, most_down))
    }

    fn most(&self) -> (u8, u8) {
        let across = self.factors.iter().map(|(across, _)| *across).max();
        let down = self.factors.iter().map(|(_, down)| *down).max();
        (across.unwrap(), down.unwrap())
    }

    fn scan(
        &self,
        colours: &[usize],
        (from, to): (u8, u8),
        value: &impl Fn(usize, usize, usize) -> u8,
    ) -> Vec<u8> {
        let mut head = vec![u8::try_from(colours.len()).unwrap()];
        for colour in colours {
            head.extend([u8::try_from(colour + 1).unwrap(), 0]);
        }
        head.extend([from, to, 0]);
        let mut bits = Bits::default();
        let mut before = vec![0; self.factors.len()];
        let mut square = |colour: usize, x: usize, y: usize, bits: &mut Bits| {
            if from == 0 {
                let brightness = i32::from(value(colour, x, y)) - 128;
                bits.number(brightness - before[colour]);
                before[colour] = brightness;
            }
            if to > 0 {
                bits.push(0, 1);
            }
        };
        if let [colour] = colours {
            let (across, down) = self.squares(*colour);
            for y in 0..down {
                for x in 0..across {
                    square(*colour, x, y, &mut bits);
                }
            }
        } else {
            let (most_across, most_down) = self.most();
            let units = |size: u16, most: u8| usize::from(size).div_ceil(8 * usize::from(most));
            for unit_y in 0..units(self.height, most_down) {
                for unit_x in 0..units(self.width, most_across) {
                    for colour in colours {
                        let (across, down) = self.factors[*colour];
                        let (across, down) = (usize::from(across), usize::from(down));
                        for y in 0..down {
                            for x in 0..across {
                                let (x, y) = (unit_x * across + x, unit_y * down + y);
                                square(*colour, x, y, &mut bits);
                            }
                        }
                    }
                }
            }
        }
        [section(0xDA, &head), bits.finish()].concat()
    }
}

pub(crate) fn section(marker: u8, content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(content.len() + 2).unwrap().to_be_bytes();
    [&[0xFF, marker][..], &length, content].concat()
}

/// A section with an orientation as cameras note it, in one of the two orders
/// of bytes.
pub(crate) fn orientation(value: u16, big_endian: bool) -> Vec<u8> {
    let short = |value: u16| {
        if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    };
    let long = |value: u32| {
        if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    };
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(if big_endian { b"MM" } else { b"II" });
    exif.extend(short(42));
    exif.extend(long(8));
    exif.extend(short(1));
    exif.extend([short(0x0112), short(3)].concat());
    exif.extend(long(1));
    exif.extend([short(value), short(0)].concat());
    exif.extend(long(0));
    section(0xE1, &exif)
}

/// The section by which programs know how four colours are meant.
pub(crate) fn adobe(transform: u8) -> Vec<u8> {
    section(0xEE, &[&b"Adobe\0\x64\0\0\0\0"[..], &[transform]].concat())
}

/// Collects bits, the first one in the highest place.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    open: u32,
    count: u32,
}

impl Bits {
    fn push(&mut self, value: u32, count: u32) {
        for place in (0..count).rev() {
            self.open = self.open << 1 | (value >> place & 1);
            self.count += 1;
            if self.count == 8 {
                let byte = u8::try_from(self.open).unwrap();
                self.bytes.push(byte);
                if byte == 0xFF {
                    self.bytes.push(0);
                }
                (self.open, self.count) = (0, 0);
            }
        }
    }

    /// A number: its length, then its bits. A negative one is lowered by one.
    fn number(&mut self, number: i32) {
        let length = 32 - number.unsigned_abs().leading_zeros();
        self.push(length, 4);
        let bits = if number < 0 { number - 1 } else { number };
        self.push(bits.cast_unsigned() & ((1 << length) - 1), length);
    }

    fn finish(mut self) -> Vec<u8> {
        while self.count != 0 {
            self.push(1, 1);
        }
        self.bytes
    }
}
