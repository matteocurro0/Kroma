//! Image decoding for Kroma.
//!
//! Every decoder produces a [`LinearImage`]: scene-referred, linear RGB, white balanced to
//! the as-shot setting, which is what the GPU develop pipeline consumes.
//!
//! Status: the RAW decoders are not integrated yet. The plan is to build on `craft-raw`
//! from storytold/craft-libs (MIT OR Apache-2.0), keeping its copyright notices, see
//! `docs/FEATURES.md`. Until then [`decode`] reports every file as unsupported, and
//! [`synthetic`] provides a test scene.

pub mod synthetic;

use std::path::Path;

/// A decoded image ready for the develop pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Linear RGBA as `f16` bits, row-major, alpha 1. Values above 1.0 are valid
    /// (highlights the develop step can recover).
    pub rgba_f16: Vec<u16>,
}

impl LinearImage {
    /// The synthetic test scene at the given size.
    #[must_use]
    pub fn synthetic(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba_f16: synthetic::generate(width, height),
        }
    }
}

/// Why a file could not be decoded.
#[derive(Debug)]
#[non_exhaustive]
pub enum DecodeError {
    /// The format is not supported (yet).
    Unsupported,
    /// Reading the file failed.
    Io(std::io::Error),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported image format"),
            Self::Io(e) => write!(f, "cannot read image: {e}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Decodes the image at `path`.
pub fn decode(path: &Path) -> Result<LinearImage, DecodeError> {
    std::fs::metadata(path).map_err(DecodeError::Io)?;
    Err(DecodeError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_scene_has_one_rgba_pixel_per_position() {
        let img = LinearImage::synthetic(64, 48);
        assert_eq!(img.rgba_f16.len(), 64 * 48 * 4);
        let one = half::f16::from_f32(1.0).to_bits();
        assert!(img.rgba_f16.chunks(4).all(|px| px[3] == one));
    }

    #[test]
    fn missing_file_is_an_io_error() {
        assert!(matches!(
            decode(Path::new("/does/not/exist.CR3")),
            Err(DecodeError::Io(_))
        ));
    }
}
