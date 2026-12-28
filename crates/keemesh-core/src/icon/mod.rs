//! Pictures for custom icons.
//!
//! A picture comes from outside: from a file that somebody downloaded, or
//! from a database that another person or program has written. [`import`] and
//! [`Picture::decode`] accept only PNG and JPEG, compare every size with a
//! limit before they ask for memory, and give a picture of at most
//! [`MAX_DIMENSION`] pixels per side. What an import stores is encoded anew
//! from the pixels, so metadata and anything hidden behind the picture never
//! reach the database (ICON-11).

mod header;
mod name;
mod pixels;

use image::{
    ExtendedColorType, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};

pub use name::{MAX_NAME_LENGTH, clean_name, name_from_file};

use crate::{
    crypto::sha256,
    error::{Error, Result},
    model::{CustomIcon, CustomIcons},
    secret::SecretBytes,
};

/// Largest file in bytes.
pub const MAX_FILE_SIZE: u64 = 1 << 20;

/// Most pixels per side of a picture that is read.
pub const MAX_SOURCE_DIMENSION: u32 = 4096;

/// Most pixels per side of an icon.
pub const MAX_DIMENSION: u32 = 128;

/// Largest memory for decoding, in bytes: the decoded picture and what the
/// decoder keeps while it works.
pub const MAX_MEMORY: u64 = 64 << 20;

/// Pixels that a comparison with the icons of a database decodes at most: 8,000
/// icons of the largest size, or eight pictures of the largest size.
const MAX_COMPARED: u64 = 128 << 20;

/// What the beginning of every decoding costs, in pixels.
const DECODER_COST: u64 = 1 << 12;

/// Why a picture cannot be used as an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IconProblem {
    /// The file is larger than [`MAX_FILE_SIZE`].
    FileTooLarge,
    /// The file is neither PNG nor JPEG.
    UnknownFormat,
    /// The picture has no pixels or more than [`MAX_SOURCE_DIMENSION`] per
    /// side.
    Dimensions,
    /// Decoding would take more than [`MAX_MEMORY`].
    TooMuchMemory,
    /// The file is damaged, or it uses a rare variant of its format.
    Damaged,
}

impl IconProblem {
    /// See [`Error::code`].
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::FileTooLarge => "icon-file-too-large",
            Self::UnknownFormat => "icon-unknown-format",
            Self::Dimensions => "icon-dimensions",
            Self::TooMuchMemory => "icon-too-much-memory",
            Self::Damaged => "icon-damaged",
        }
    }
}

/// A picture that is ready to be shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    /// Four bytes per pixel: red, green, blue and opacity.
    rgba: Vec<u8>,
}

/// A checksum of the pixels of an icon, see [`Picture::fingerprint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint {
    width: u32,
    height: u32,
    checksum: [u8; 32],
}

/// A picture that can be added to a database.
#[derive(Debug)]
pub struct Imported {
    /// The picture as it will be shown.
    pub picture: Picture,
    /// The same picture as a PNG file, for [`CustomIcon::data`].
    pub file: SecretBytes,
}

impl core::fmt::Debug for Picture {
    /// Shows only the size.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Picture({} x {})", self.width, self.height)
    }
}

/// Compares the size of a file with the limit. Call this before the file is
/// read.
///
/// # Errors
///
/// [`Error::Icon`] with [`IconProblem::FileTooLarge`].
pub fn check_file_size(bytes: u64) -> Result<()> {
    if bytes > MAX_FILE_SIZE {
        return Err(Error::Icon(IconProblem::FileTooLarge));
    }
    Ok(())
}

/// Turns an image file into an icon (ICON-11).
///
/// The format is recognised by the content. A picture that is larger than an
/// icon is made smaller with its proportions kept; a smaller one keeps its
/// size. The orientation that a camera has noted in a JPEG is applied. Of an
/// animated PNG the picture is taken that programs without animations show.
/// Pictures with 16 bits per colour are stored with 8.
///
/// # Errors
///
/// * [`Error::Icon`] if the file cannot be used,
/// * [`Error::OutOfMemory`].
pub fn import(file: &[u8]) -> Result<Imported> {
    let picture = Picture::decode(file)?;
    // A decoder fills what is missing at the end of a JPEG with grey. That is
    // better than nothing for an icon that is stored already, but no good
    // beginning for a new one.
    if header::is_cut_off_jpeg(file) {
        return Err(Error::Icon(IconProblem::Damaged));
    }
    let file = picture.encode()?;
    Ok(Imported { picture, file })
}

impl Picture {
    /// Decodes an icon to show it (ICON-14). The limits are the same as for
    /// an import, and so is the result: a larger picture comes back as small
    /// as an import would have made it.
    ///
    /// # Errors
    ///
    /// * [`Error::Icon`] if the picture cannot be shown. The icon stays in the
    ///   database as it is; a placeholder is shown in its place.
    /// * [`Error::OutOfMemory`].
    pub fn decode(file: &[u8]) -> Result<Self> {
        check_file_size(file.len().try_into().unwrap_or(u64::MAX))?;
        let header = header::read(file)?;
        pixels::decode(file, &header)
    }

    /// Pixels from left to right, 1 to [`MAX_DIMENSION`].
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Pixels from top to bottom, 1 to [`MAX_DIMENSION`].
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels, line by line from the top, each with a byte for red,
    /// green, blue and opacity. The colours are not multiplied with the
    /// opacity.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// A checksum by which the same picture is recognised, also if another
    /// program has stored it in a file of its own (ICON-13).
    ///
    /// It covers the size and the pixels as they are seen: each colour is
    /// multiplied with the opacity first. Programs differ in the colour that
    /// they store for pixels nobody can see, and lose a little of it for
    /// those that are nearly transparent.
    ///
    /// The checksum is made for comparing within a running program. It must
    /// not be stored, as another version could scale a picture differently.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        let (pixels, _) = self.rgba.as_chunks();
        let seen = |[red, green, blue, opacity]: &[u8; 4]| {
            let seen = |color: &u8| (u16::from(*color) * u16::from(*opacity) + 127) / 255;
            let bytes = [red, green, blue].map(|color| seen(color).to_le_bytes()[0]);
            let [red, green, blue] = bytes;
            [red, green, blue, *opacity]
        };
        let pixels: Vec<u8> = pixels.iter().flat_map(seen).collect();
        let (width, height) = (self.width.to_be_bytes(), self.height.to_be_bytes());
        Fingerprint {
            width: self.width,
            height: self.height,
            checksum: sha256(&[&width, &height, &pixels]),
        }
    }

    /// The picture as a PNG file with nothing in it but the pixels.
    fn encode(&self) -> Result<SecretBytes> {
        let mut file = SecretBytes::new();
        let encoder =
            PngEncoder::new_with_quality(&mut file, CompressionType::Best, FilterType::Adaptive);
        let (pixels, _) = self.rgba.as_chunks::<4>();
        let is_opaque = pixels.iter().all(|[_, _, _, opacity]| *opacity == u8::MAX);
        let result = if is_opaque {
            let rgb = pixels
                .iter()
                .flat_map(|[red, green, blue, _]| [*red, *green, *blue]);
            let rgb: Vec<u8> = rgb.collect();
            encoder.write_image(&rgb, self.width, self.height, ExtendedColorType::Rgb8)
        } else {
            let color = ExtendedColorType::Rgba8;
            encoder.write_image(&self.rgba, self.width, self.height, color)
        };
        // The size is always right, so only the memory can be missing.
        result.map_err(|_| Error::OutOfMemory)?;
        Ok(file)
    }
}

/// The icon of a database that shows the same picture (ICON-13). Icons that
/// cannot be shown are passed over.
///
/// Every icon that would be shown in the same size is decoded for that. Whoever
/// compares several pictures should keep the fingerprints.
///
/// A file of 2 KiB can hold a picture of the largest size, and a database
/// thousands of them. After 128 million pixels, which is a matter of seconds,
/// the other icons are passed over as well. A picture is then stored a second
/// time at worst.
#[must_use]
pub fn find_same<'a>(icons: &'a CustomIcons, wanted: &Fingerprint) -> Option<&'a CustomIcon> {
    let mut left = MAX_COMPARED;
    icons.icons.iter().find(|icon| {
        let data = icon.data.known();
        data.is_some_and(|data| shows(data.expose(), wanted, &mut left))
    })
}

/// Whether an icon shows the wanted picture. `left` are the pixels that may
/// still be decoded for the comparison.
fn shows(file: &[u8], wanted: &Fingerprint, left: &mut u64) -> bool {
    if check_file_size(file.len().try_into().unwrap_or(u64::MAX)).is_err() {
        return false;
    }
    let Ok(header) = header::read(file) else {
        return false;
    };
    // The orientation of a JPEG can exchange the sides.
    let (width, height) = pixels::target_size(header.width, header.height);
    let size = (wanted.width, wanted.height);
    if (width, height) != size && (height, width) != size {
        return false;
    }
    let pixels = u64::from(header.width).saturating_mul(header.height.into());
    let Some(rest) = left.checked_sub(pixels.saturating_add(DECODER_COST)) else {
        return false;
    };
    *left = rest;
    let picture = pixels::decode(file, &header);
    picture.is_ok_and(|picture| picture.fingerprint() == *wanted)
}
