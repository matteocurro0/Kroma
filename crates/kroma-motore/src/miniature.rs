//! Thumbnails for the library grid: the camera's own embedded JPEG for photos never edited
//! (a few milliseconds), a small real development for edited ones. Both oriented, sRGB.

use crate::{DevelopSettings, RenderRequest, Rgba8};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

/// The embedded preview of a raw file, fitted within `lato`; `None` for other files or raws
/// without one.
#[must_use]
pub fn rapida(bytes: &[u8], lato: u32) -> Option<Rgba8> {
    if let Some(img) = crate::ridotta::davanti(bytes, lato) {
        return Some(img);
    }
    lightcraft_raw::probe(bytes)?;
    let img = lightcraft_engine::files::embedded_preview_srgb(bytes, lato as usize)?;
    Some(adatta(img, lato))
}

/// [`sviluppata`] for the photo `foto`: without what was erased from it, with its new sky and
/// its layers.
pub fn di(foto: &Path, bytes: Vec<u8>, s: &DevelopSettings, lato: u32) -> Result<Rgba8, String> {
    fai(Some(foto), bytes, s, lato)
}

/// The photo developed with `s`, fitted within `lato` (from a reduced source when the file has
/// one). Slow for raws (the mosaic is decoded): call it on a worker.
pub fn sviluppata(bytes: Vec<u8>, s: &DevelopSettings, lato: u32) -> Result<Rgba8, String> {
    fai(None, bytes, s, lato)
}

fn fai(
    foto: Option<&Path>,
    bytes: Vec<u8>,
    s: &DevelopSettings,
    lato: u32,
) -> Result<Rgba8, String> {
    let quadro = |img, info: &crate::SourceInfo| {
        let img = Arc::new(img);
        let Some(p) =
            foto.filter(|_| !s.erase.is_empty() || !s.sky.image.is_empty() || !s.layers.is_empty())
        else {
            return img;
        };
        let foto = crate::Foto {
            percorso: p.to_path_buf(),
            nome: String::new(),
            sorgente: crate::cancella::senza(p, img, &s.erase),
            info: info.clone(),
            meta: Default::default(),
            profilo: String::new(),
            pulita: None,
        };
        crate::livelli::sopra(&foto, crate::cielo::in_piccolo(&foto, s), s)
    };
    if crate::ridotta::e_ridotta(&bytes) {
        let (img, info, ..) = crate::ridotta::apri(&bytes)?;
        let req = RenderRequest::fit(lato as usize, lato as usize);
        return Ok(crate::immagine(&quadro(img, &info), &info, s, &req));
    }
    let dcp = crate::miei_profili::dcp(&s.profile.id);
    let (img, info, _) = lightcraft_engine::files::load_vec_reduced(
        bytes,
        (lato as usize) * 2,
        lightcraft_engine::media::RawDecode {
            dcp: dcp.as_deref(),
            ..Default::default()
        },
    )?;
    // A small photo stays small: enlarged, it would only look blurred.
    let lato = (lato as usize).min(img.width.max(img.height)).max(1);
    let req = RenderRequest::fit(lato, lato);
    Ok(crate::immagine(&quadro(img, &info), &info, s, &req))
}

/// Downscales `img` (box filter) so its long edge is at most `lato`.
fn adatta(img: Rgba8, lato: u32) -> Rgba8 {
    let lato = lato as usize;
    let lungo = img.width.max(img.height);
    if lungo <= lato || lungo == 0 {
        return img;
    }
    let f = lungo.div_ceil(lato);
    let (w, h) = (img.width / f, img.height / f);
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut s = [0u32; 4];
            for yy in 0..f {
                for xx in 0..f {
                    let p = img.data[(y * f + yy) * img.width + x * f + xx];
                    for k in 0..4 {
                        s[k] += u32::from(p[k]);
                    }
                }
            }
            let n = (f * f) as u32;
            data.push(s.map(|v| (v / n) as u8));
        }
    }
    Rgba8 {
        width: w,
        height: h,
        data,
    }
}

/// Goes up when the same settings start giving a different picture, so that old thumbnails of
/// edited photos are made again (2: Exposure reaches white).
const RESA: u32 = 2;

/// A key that changes when the file or its settings change: names a cached thumbnail.
#[must_use]
pub fn chiave(percorso: &Path, s: Option<&DevelopSettings>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    percorso.hash(&mut h);
    if let Ok(m) = std::fs::metadata(crate::copie::vero(percorso)) {
        m.len().hash(&mut h);
        if let Ok(t) = m.modified()
            && let Ok(d) = t.duration_since(std::time::UNIX_EPOCH)
        {
            d.as_nanos().hash(&mut h);
        }
    }
    if let Some(s) = s {
        RESA.hash(&mut h);
        serde_json::to_string(s).unwrap_or_default().hash(&mut h);
        // Made again once what was erased is filled.
        if !s.erase.is_empty() {
            crate::cancella::pronta(percorso, s).hash(&mut h);
        }
        // (thumbnails made before 0.4.1 show neither)
        if !s.sky.image.is_empty() || !s.layers.is_empty() {
            "quadro".hash(&mut h);
        }
    }
    h.finish()
}
