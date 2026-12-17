//! Image decoding for Kroma.
//!
//! - Camera RAW files: [`SensorImage`] through `craft-raw` (storytold/craft-libs, MIT OR
//!   Apache-2.0): sensor data normalised and cropped, with CFA pattern, as-shot white
//!   balance and camera colour matrix. The GPU demosaics and converts it.
//! - The synthetic test scene: a [`LinearImage`], linear RGB.
//!
//! JPEG, PNG and TIFF input are still to come.

mod colore;
mod matrici_tabella;
mod sensore;
pub mod synthetic;

pub(crate) use colore::{Camera, m};
pub use sensore::{ErroreRaw, OrigineColore, SensorImage, decodifica, e_raw};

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
    /// A RAW file that could not be decoded.
    Raw(ErroreRaw),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported image format"),
            Self::Io(e) => write!(f, "cannot read image: {e}"),
            Self::Raw(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Decodes the camera RAW file at `path`.
pub fn decode(path: &Path) -> Result<SensorImage, DecodeError> {
    let bytes = std::fs::read(path).map_err(DecodeError::Io)?;
    decodifica(&bytes).map_err(|e| match e {
        ErroreRaw::NonRaw => DecodeError::Unsupported,
        other => DecodeError::Raw(other),
    })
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

    /// A real Canon EOS 200D CR2 (CC0, raw.pixls.us/data/Canon/EOS 200D/IMG_1813.CR2), when
    /// present: set KROMA_RAW_SAMPLES to the folder holding it. Skipped otherwise.
    fn campione(nome: &str) -> Option<Vec<u8>> {
        let dir = std::env::var_os("KROMA_RAW_SAMPLES")?;
        std::fs::read(Path::new(&dir).join(nome)).ok()
    }

    #[test]
    fn canon_200d_cr2_decodes_with_its_matrix() {
        let Some(bytes) = campione("IMG_1813.CR2") else {
            eprintln!("KROMA_RAW_SAMPLES not set, skipping the 200D sample");
            return;
        };
        let img = decodifica(&bytes).expect("decode");
        assert_eq!(img.canali, 1);
        assert_eq!((img.cfa_w, img.cfa_h), (2, 2));
        // 24 MP APS-C, 3:2.
        assert!(img.width > 5900 && img.width < 6100, "width {}", img.width);
        assert!(
            img.height > 3900 && img.height < 4100,
            "height {}",
            img.height
        );
        assert_eq!(img.origine_colore, OrigineColore::Tabella);
        assert!(img.fotocamera.contains("200D"), "{}", img.fotocamera);
        // Bayer: two greens, one red, one blue.
        let mut n = [0; 3];
        for &c in &img.cfa {
            n[c as usize] += 1;
        }
        assert_eq!(n, [1, 2, 1]);
        // As-shot white balance: red and blue boosted relative to green.
        assert!(
            img.bilanciamento[0] > 1.0 && img.bilanciamento[2] > 1.0,
            "{:?}",
            img.bilanciamento
        );
        // Normalised: black near 0, nothing far beyond white.
        let max = img.dati.iter().copied().fold(0f32, f32::max);
        assert!(max > 0.2 && max < 1.2, "max {max}");
        assert!(img.dati.iter().all(|v| *v >= 0.0));
    }

    #[test]
    fn non_raw_bytes_are_not_raw() {
        assert!(!e_raw(b"not a raw file at all"));
        assert!(matches!(decodifica(b"\x89PNG\r\n"), Err(ErroreRaw::NonRaw)));
    }

    #[test]
    fn missing_file_is_an_io_error() {
        assert!(matches!(
            decode(Path::new("/does/not/exist.CR3")),
            Err(DecodeError::Io(_))
        ));
    }
}
