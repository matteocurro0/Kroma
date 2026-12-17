//! Kroma's engine layer over LightCraft (storytold/lightcraft, MIT OR Apache-2.0).
//!
//! Kroma keeps its own interface and folder workflow; underneath, LightCraft's engine opens
//! the files (every RAW format of craft-raw, JPEG, PNG, TIFF…, with the camera's colour model
//! and look) and its scene-referred pipeline develops them, on the window's GPU when it can and
//! on the CPU otherwise. This crate is the narrow surface the app uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use lightcraft_develop::{self as develop, DevelopSettings, WbMode, controls};
pub use lightcraft_gpu as gpu;
pub use lightcraft_pipeline::{RenderRequest, SourceInfo, StageCache};
pub use lightcraft_raster::{Histogram, Rgb32f, Rgba8};

/// A photo opened for developing: its scene-linear source and what the pipeline needs to know.
pub struct Foto {
    /// Where it was read from.
    pub percorso: PathBuf,
    /// The file name, for display.
    pub nome: String,
    /// Linear Rec.2020, oriented, at most the long edge asked for.
    pub sorgente: Arc<Rgb32f>,
    /// The camera's colour model, white balance as shot, embedded lens corrections…
    pub info: SourceInfo,
    /// EXIF and XMP facts (camera, lens, exposure, date).
    pub meta: lightcraft_meta::Metadata,
}

impl Foto {
    /// "Canon EOS 200D", or empty when the file does not say.
    #[must_use]
    pub fn fotocamera(&self) -> String {
        let marca = self.meta.make.as_deref().unwrap_or("").trim();
        let modello = self.meta.model.as_deref().unwrap_or("").trim();
        // Most models already start with the make ("Canon EOS 200D"); don't say it twice.
        let prima = marca.split_whitespace().next().unwrap_or("");
        if prima.is_empty() || modello.to_lowercase().starts_with(&prima.to_lowercase()) {
            modello.to_string()
        } else {
            format!("{marca} {modello}").trim().to_string()
        }
    }

    /// The settings a photo starts from: neutral, white balance as shot.
    #[must_use]
    pub fn impostazioni_iniziali(&self) -> DevelopSettings {
        let mut s = DevelopSettings::default();
        s.wb.temp = self.info.as_shot_temp;
        s.wb.tint = self.info.as_shot_tint;
        s
    }
}

/// Why a photo could not be opened.
#[derive(Debug)]
#[non_exhaustive]
pub enum ErroreCarica {
    /// Reading the file failed.
    Lettura(std::io::Error),
    /// Not an image Kroma can read.
    NonImmagine,
    /// An image or RAW file that could not be decoded.
    Danneggiato(String),
}

impl std::fmt::Display for ErroreCarica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lettura(e) => write!(f, "cannot read the file: {e}"),
            Self::NonImmagine => f.write_str("not an image Kroma can read"),
            Self::Danneggiato(m) => write!(f, "cannot decode: {m}"),
        }
    }
}

impl std::error::Error for ErroreCarica {}

/// Whether `bytes` look like a photo Kroma can open (RAW or a standard image format).
#[must_use]
pub fn e_foto(bytes: &[u8]) -> bool {
    lightcraft_raw::probe(bytes).is_some() || lightcraft_codecs::sniff(bytes).is_some()
}

/// Opens the photo at `path`, developed to a source whose long edge is at most `lato_max`
/// (`usize::MAX` for full resolution). Slow (up to a second or two): call it off the UI thread.
pub fn carica(path: &Path, lato_max: usize) -> Result<Foto, ErroreCarica> {
    let bytes = std::fs::read(path).map_err(ErroreCarica::Lettura)?;
    carica_byte(path, &bytes, lato_max)
}

/// [`carica`] from bytes already read.
pub fn carica_byte(path: &Path, bytes: &[u8], lato_max: usize) -> Result<Foto, ErroreCarica> {
    if !e_foto(bytes) {
        return Err(ErroreCarica::NonImmagine);
    }
    let meta = lightcraft_meta::extract(bytes);
    let (img, info) =
        lightcraft_engine::files::load_bytes(bytes, lato_max).map_err(ErroreCarica::Danneggiato)?;
    let nome = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    Ok(Foto {
        percorso: path.to_path_buf(),
        nome,
        sorgente: Arc::new(img),
        info,
        meta,
    })
}

/// A developed preview.
pub enum Risultato {
    /// A texture on the window's device (`Rgba8Unorm`, sRGB-encoded): no copy through memory.
    Texture {
        /// The developed picture.
        texture: gpu::wgpu::Texture,
        /// Its histogram.
        istogramma: Histogram,
    },
    /// Pixels in memory (CPU pipeline, or a GPU render that had to read back).
    Pixel {
        /// The developed picture, sRGB-encoded.
        immagine: Rgba8,
        /// Its histogram.
        istogramma: Histogram,
    },
}

impl Risultato {
    /// Width and height in pixels.
    #[must_use]
    pub fn dimensioni(&self) -> (u32, u32) {
        match self {
            Self::Texture { texture, .. } => (texture.width(), texture.height()),
            Self::Pixel { immagine, .. } => (immagine.width as u32, immagine.height as u32),
        }
    }

    /// The histogram of the developed picture.
    #[must_use]
    pub fn istogramma(&self) -> &Histogram {
        match self {
            Self::Texture { istogramma, .. } | Self::Pixel { istogramma, .. } => istogramma,
        }
    }
}

/// Develops `foto` with `s` to fit `max_w × max_h`: on the GPU into a texture when the window's
/// device is in use, else on the CPU. `cache` keeps the stages that do not change between
/// edits of the same photo (one per photo). Blocks until the picture is ready.
#[must_use]
pub fn sviluppa(
    foto: &Foto,
    s: &DevelopSettings,
    max_w: u32,
    max_h: u32,
    cache: &StageCache,
) -> Risultato {
    let req = RenderRequest::fit(max_w as usize, max_h as usize);
    match lightcraft_gpu::render_display(&foto.sorgente, &foto.info, s, &req, Some(cache)) {
        Some(lightcraft_gpu::Output::Display { frame, histogram }) => Risultato::Texture {
            texture: frame.texture,
            istogramma: histogram,
        },
        Some(lightcraft_gpu::Output::Image(r)) => Risultato::Pixel {
            immagine: r.image,
            istogramma: r.histogram,
        },
        None => {
            let r = lightcraft_pipeline::render_cached(&foto.sorgente, &foto.info, s, &req, cache);
            Risultato::Pixel {
                immagine: r.image,
                istogramma: r.histogram,
            }
        }
    }
}

/// Sets control `id` to `valore`, the way LightCraft's own sliders do: moving the white balance
/// leaves "as shot" for a custom white balance on the scale this photo uses.
pub fn imposta(s: &mut DevelopSettings, info: &SourceInfo, id: &str, valore: f64) -> bool {
    if id == "wb.temp" || id == "wb.tint" {
        lightcraft_pipeline::local::normalize_wb(s, info);
        if s.wb.mode == WbMode::AsShot {
            s.wb.temp = info.as_shot_temp;
            s.wb.tint = info.as_shot_tint;
        }
        s.wb.mode = WbMode::Custom;
    }
    controls::set(s, id, valore)
}

/// The value control `id` shows for `s` (white balance as shot shows the camera's).
#[must_use]
pub fn valore(s: &DevelopSettings, info: &SourceInfo, id: &str) -> Option<f64> {
    match (id, s.wb.mode) {
        ("wb.temp", WbMode::AsShot) => Some(info.as_shot_temp),
        ("wb.tint", WbMode::AsShot) => Some(info.as_shot_tint),
        _ => controls::get(s, id),
    }
}
