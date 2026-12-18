//! Exports: the developed photo at full resolution (or fitted to a long edge), as JPEG, PNG or
//! 16-bit TIFF, in sRGB, Display P3 or Adobe RGB, with the colour profile and the camera's
//! EXIF embedded.

use crate::{DevelopSettings, Foto, RenderRequest, StageCache};
use lightcraft_codecs::encode::{
    self, ChromaSubsampling, EncodeImage, EncodeMeta, Samples, TiffCompression,
};
use lightcraft_pipeline::{DeepSamples, OutputDepth, OutputSpace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formato {
    /// JPEG at a quality from 1 to 100.
    Jpeg(u8),
    /// 8-bit PNG.
    Png,
    /// 16-bit TIFF (Deflate).
    Tiff16,
}

/// The colour space written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Spazio {
    /// sRGB, for screens and the web.
    Srgb,
    /// Display P3, the wider gamut of recent phones and monitors.
    DisplayP3,
    /// Adobe RGB (1998), for print.
    AdobeRgb,
}

impl Spazio {
    fn uscita(self) -> OutputSpace {
        match self {
            Self::Srgb => OutputSpace::Srgb,
            Self::DisplayP3 => OutputSpace::DisplayP3,
            Self::AdobeRgb => OutputSpace::AdobeRgb,
        }
    }

    fn nome(self) -> lightcraft_codecs::NamedSpace {
        match self {
            Self::Srgb => lightcraft_codecs::NamedSpace::Srgb,
            Self::DisplayP3 => lightcraft_codecs::NamedSpace::DisplayP3,
            Self::AdobeRgb => lightcraft_codecs::NamedSpace::AdobeRgb,
        }
    }
}

/// How to export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opzioni {
    /// The file format.
    pub formato: Formato,
    /// The colour space.
    pub spazio: Spazio,
    /// Long edge in pixels; `None` for the full size.
    pub lato: Option<u32>,
    /// Embed the camera's EXIF (camera, lens, exposure, date).
    pub metadati: bool,
}

impl Opzioni {
    /// The file extension.
    #[must_use]
    pub fn estensione(&self) -> &'static str {
        match self.formato {
            Formato::Jpeg(_) => "jpg",
            Formato::Png => "png",
            Formato::Tiff16 => "tif",
        }
    }
}

/// A free name for `foto` in `cartella`: its name with the export's extension, then "-2", "-3"…
/// so nothing is overwritten.
#[must_use]
pub fn nome_libero(cartella: &Path, foto: &Path, estensione: &str) -> PathBuf {
    let base = foto
        .file_stem()
        .map_or_else(|| "foto".into(), |s| s.to_string_lossy().into_owned());
    let mut p = cartella.join(format!("{base}.{estensione}"));
    let mut n = 2;
    while p.exists() {
        p = cartella.join(format!("{base}-{n}.{estensione}"));
        n += 1;
    }
    p
}

/// Develops `foto` (best loaded at full resolution) with `s` and writes it to `destinazione`.
/// Returns the width and height written.
pub fn esporta(
    foto: &Foto,
    s: &DevelopSettings,
    o: &Opzioni,
    destinazione: &Path,
) -> Result<(u32, u32), String> {
    let (pw, ph) = crate::dimensioni_piene(foto, s);
    let (w, h) = match o.lato {
        Some(l) if f64::from(l) < pw.max(ph) => {
            let k = f64::from(l) / pw.max(ph);
            ((pw * k).round().max(1.0), (ph * k).round().max(1.0))
        }
        _ => (pw, ph),
    };
    let mut req = RenderRequest::exact(w as usize, h as usize);
    req.space = o.spazio.uscita();
    req.depth = if o.formato == Formato::Tiff16 {
        OutputDepth::U16
    } else {
        OutputDepth::U8
    };
    let cache = StageCache::default();
    let r = lightcraft_gpu::render(&foto.sorgente, &foto.info, s, &req, Some(&cache))
        .unwrap_or_else(|| {
            lightcraft_pipeline::render_cached(&foto.sorgente, &foto.info, s, &req, &cache)
        });
    let profilo = lightcraft_codecs::icc::write_named(o.spazio.nome());
    // The pixels are already upright: the EXIF must not turn them again.
    let exif = o.metadati.then(|| {
        let mut m = foto.meta.clone();
        m.orientation = None;
        lightcraft_meta::write_exif(&m)
    });
    let meta = EncodeMeta {
        icc: Some(&profilo),
        exif: exif.as_deref(),
        xmp: None,
        ppi: Some(300),
    };
    let bytes = match o.formato {
        Formato::Jpeg(q) => encode::encode_jpeg(
            &EncodeImage::rgba8(&r.image),
            q.clamp(1, 100),
            ChromaSubsampling::S444,
            &meta,
        ),
        Formato::Png => encode::encode_png(&EncodeImage::rgba8(&r.image), &meta),
        Formato::Tiff16 => {
            let deep = r.deep.as_ref().ok_or("no 16-bit render")?;
            let DeepSamples::U16(v) = &deep.samples else {
                return Err("no 16-bit samples".into());
            };
            let img = EncodeImage::new(deep.width as u32, deep.height as u32, 3, Samples::U16(v));
            encode::encode_tiff(&img, TiffCompression::Deflate, &meta)
        }
    }
    .map_err(|e| e.to_string())?;
    let (iw, ih) = (r.image.width as u32, r.image.height as u32);
    if let Some(d) = destinazione.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut tmp = destinazione.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, destinazione).map_err(|e| e.to_string())?;
    Ok((iw, ih))
}
