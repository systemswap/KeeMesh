//! From the bytes of an image file to a small picture.

use std::io::Cursor;

use image::{
    ColorType, DynamicImage, GenericImageView, ImageDecoder, ImageError, Limits, Rgba, RgbaImage,
    codecs::{jpeg::JpegDecoder, png::PngDecoder},
    imageops::{self, FilterType},
    metadata::Orientation,
};

use super::{
    IconProblem, MAX_DIMENSION, MAX_MEMORY, MAX_SOURCE_DIMENSION, Picture,
    header::{Format, Header},
};
use crate::{
    error::{Error, Result},
    memory::out_of_memory,
};

/// Decodes a picture and makes it as small as an icon.
pub(super) fn decode(data: &[u8], header: &Header) -> Result<Picture> {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_MEMORY);
    let (source, orientation) = match header.format {
        Format::Png => {
            let decoder = PngDecoder::with_limits(Cursor::new(data), limits).map_err(problem)?;
            // The standard for PNG does not say that an orientation in the
            // metadata is to be applied, and most programs show the pixels
            // as they are.
            (Source::read(decoder, header)?, Orientation::NoTransforms)
        }
        Format::Jpeg => {
            let mut decoder = JpegDecoder::new(Cursor::new(data)).map_err(problem)?;
            decoder.set_limits(limits).map_err(problem)?;
            // Metadata that cannot be read is no reason to refuse a picture.
            let orientation = decoder.orientation();
            let orientation = orientation.unwrap_or(Orientation::NoTransforms);
            (Source::read(decoder, header)?, orientation)
        }
    };
    let small = source.shrink().ok_or(Error::Icon(IconProblem::Damaged))?;
    let mut small = DynamicImage::ImageRgba8(small);
    small.apply_orientation(orientation);
    let small = small.into_rgba8();
    Ok(Picture {
        width: small.width(),
        height: small.height(),
        rgba: small.into_raw(),
    })
}

/// The error for what a decoder says. Its message names details of a foreign
/// file and is not shown.
fn problem(error: ImageError) -> Error {
    Error::Icon(match error {
        ImageError::Limits(_) => IconProblem::TooMuchMemory,
        _ => IconProblem::Damaged,
    })
}

/// The width and height of an icon made from a picture of this size: the
/// longer side is at most [`MAX_DIMENSION`], the other one in proportion to
/// it and at least one pixel.
pub(super) fn target_size(width: u32, height: u32) -> (u32, u32) {
    let longer = width.max(height).max(1);
    if longer <= MAX_DIMENSION {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = u64::from(side) * u64::from(MAX_DIMENSION) + u64::from(longer / 2);
        let scaled = u32::try_from(scaled / u64::from(longer)).unwrap_or(MAX_DIMENSION);
        scaled.clamp(1, MAX_DIMENSION)
    };
    (scale(width), scale(height))
}

/// A decoded picture in the form in which the decoder gives it.
struct Source {
    bytes: Vec<u8>,
    width: u32,
    height: u32,
    /// Grey or colour, with or without transparency: 1 to 4.
    channels: usize,
    /// Whether every value has 16 bits instead of 8.
    is_wide: bool,
}

impl Source {
    fn read(decoder: impl ImageDecoder, header: &Header) -> Result<Self> {
        let (width, height) = decoder.dimensions();
        // Both have read the same bytes. If they disagree, the limits were
        // compared with the wrong numbers.
        if (width, height) != (header.width, header.height) {
            return Err(Error::Icon(IconProblem::Damaged));
        }
        let color = decoder.color_type();
        let is_wide = match color {
            ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8 => false,
            ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16 => true,
            _ => return Err(Error::Icon(IconProblem::Damaged)),
        };
        let size = decoder.total_bytes();
        if size
            .checked_add(header.memory)
            .is_none_or(|all| all > MAX_MEMORY)
        {
            return Err(Error::Icon(IconProblem::TooMuchMemory));
        }
        let size = usize::try_from(size).map_err(|_| Error::OutOfMemory)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(out_of_memory)?;
        bytes.resize(size, 0);
        decoder.read_image(&mut bytes).map_err(problem)?;
        Ok(Self {
            bytes,
            width,
            height,
            channels: color.channel_count().into(),
            is_wide,
        })
    }

    /// The picture as an icon.
    ///
    /// One that is small enough keeps its pixels. For any other the colours
    /// are multiplied with the opacity before the pixels are mixed. Without
    /// that, the invisible colour of transparent pixels, mostly black, would
    /// get into the edges.
    fn shrink(&self) -> Option<RgbaImage> {
        let (width, height) = target_size(self.width, self.height);
        if (width, height) == (self.width, self.height) {
            return Some(RgbaImage::from_fn(width, height, |x, y| {
                Rgba(self.at(x, y).map(to_byte))
            }));
        }
        let mixed = imageops::resize(self, width, height, FilterType::CatmullRom);
        let bytes = mixed
            .pixels()
            .flat_map(|Rgba([red, green, blue, opacity])| {
                let color = |value: &f32| {
                    let value = if *opacity > 0.0 { value / opacity } else { 0.0 };
                    to_byte(value)
                };
                [color(red), color(green), color(blue), to_byte(*opacity)]
            });
        RgbaImage::from_raw(width, height, bytes.collect())
    }

    /// A pixel with values from 0 to 1. Outside of the picture it is
    /// transparent.
    fn at(&self, x: u32, y: u32) -> [f32; 4] {
        let index = u64::from(y) * u64::from(self.width) + u64::from(x);
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        let mut values = [0.0; 4];
        let size = if self.is_wide { 2 } else { 1 };
        let start = index.saturating_mul(self.channels * size);
        let bytes = self.bytes.get(start..).unwrap_or_default();
        let count = self.channels;
        if self.is_wide {
            let (words, _) = bytes.as_chunks();
            for (value, word) in values.iter_mut().zip(words).take(count) {
                *value = f32::from(u16::from_ne_bytes(*word)) / f32::from(u16::MAX);
            }
        } else {
            for (value, byte) in values.iter_mut().zip(bytes).take(count) {
                *value = f32::from(*byte) / f32::from(u8::MAX);
            }
        }
        let [first, second, third, fourth] = values;
        match count {
            1 => [first, first, first, 1.0],
            2 => [first, first, first, second],
            3 => [first, second, third, 1.0],
            _ => [first, second, third, fourth],
        }
    }
}

/// What the scaling reads: the pixels with their colours multiplied with the
/// opacity.
impl GenericImageView for Source {
    type Pixel = Rgba<f32>;

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn get_pixel(&self, x: u32, y: u32) -> Rgba<f32> {
        let [red, green, blue, opacity] = self.at(x, y);
        Rgba([red * opacity, green * opacity, blue * opacity, opacity])
    }
}

/// A value from 0 to 1 as a byte, rounded. The conversion keeps to the limits
/// of a byte by itself.
fn to_byte(value: f32) -> u8 {
    (value * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_sizes() {
        for (size, expected) in [
            ((1, 1), (1, 1)),
            ((128, 128), (128, 128)),
            ((128, 1), (128, 1)),
            ((129, 129), (128, 128)),
            ((256, 128), (128, 64)),
            ((100, 200), (64, 128)),
            ((4096, 4096), (128, 128)),
            ((4096, 1), (128, 1)),
            ((1, 4096), (1, 128)),
            ((3, 4096), (1, 128)),
            ((300, 200), (128, 85)),
        ] {
            assert_eq!(target_size(size.0, size.1), expected, "{size:?}");
        }
    }

    /// 16 bits are rounded to 8 and not cut off, and 8 bits stay.
    #[test]
    fn values_are_rounded() {
        for value in 0..=u8::MAX {
            assert_eq!(to_byte(f32::from(value) / 255.0), value);
        }
        for value in 0..=u16::MAX {
            let exact = (u32::from(value) + 128) / 257;
            assert_eq!(u32::from(to_byte(f32::from(value) / 65535.0)), exact);
        }
        assert_eq!(
            [to_byte(-0.5), to_byte(1.5), to_byte(f32::NAN)],
            [0, 255, 0]
        );
    }
}
