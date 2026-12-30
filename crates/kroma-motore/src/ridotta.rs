//! Reduced photos: a RAW made small enough to live on a phone, and still a RAW to edit.
//!
//! The file is the picture the pipeline develops from (scene-linear, before every setting), at
//! most [`LATO`] pixels long, in JPEG XL with 16 bits; with it goes all the decoder knew of the
//! photo (the camera's colours, its white, its curve, its lens, its real size). Developed with
//! the same settings it gives the same picture as the original seen at that size.
//!
//! It opens with a small common JPEG, with the camera's data: other programs show it, and
//! everything in Kroma that only wants a small picture or the metadata reads it as any photo.
//! The rest follows the JPEG's end, where readers stop. It keeps the name of its photo, so that
//! edits, copies and pairs find it as they find the original.

use crate::{Foto, RenderRequest, Rgb32f, Rgba8, SourceInfo};
use lightcraft_codecs::{
    ChromaSubsampling, DecodeOptions, EncodeImage, EncodeMeta, JxlOptions, Samples,
};
use lightcraft_pipeline::masks::{MatteKind, Mattes};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// Long edge of a reduced photo.
pub const LATO: usize = 2560;
/// Long edge of the JPEG it opens with.
const LATO_JPEG: u32 = 1024;
/// The file's last bytes.
const FIRMA: &[u8; 8] = b"KRRIDOT1";
/// The codes follow this power of the light: the shadows, which edits open, get more of them
/// than they would with sRGB's.
const GAMMA: f32 = 3.0;
const QUALITA: u8 = 97;

/// What the decoder knew.
#[derive(Serialize, Deserialize)]
struct Dati {
    /// The light of code 1.
    scala: f32,
    /// How long the JPEG XL part is.
    jxl: usize,
    raw: bool,
    temp: f64,
    tinta: f64,
    relativo: bool,
    relativo_vecchio: bool,
    lente: Option<crate::develop::EmbeddedLens>,
    colore: Option<lightcraft_pipeline::CameraColor>,
    curva: Option<lightcraft_pipeline::tone::CameraTone>,
    curva_base: Option<f32>,
    locale: Option<lightcraft_pipeline::local_tone::LocalTone>,
    proraw: Option<lightcraft_pipeline::proraw::ProRawTone>,
    /// Kind, width and height of the masks in the file.
    maschere: Vec<(u8, usize, usize)>,
    /// The original's real size.
    misura: (usize, usize),
    /// The camera profile it was decoded with.
    profilo: String,
    meta: lightcraft_meta::Metadata,
}

/// The code the light `v` was decoded from: the decoder undoes BT.709's curve.
fn codice(v: f32) -> f32 {
    if v < 0.018_053_97 {
        v.max(0.0) * 4.5
    } else {
        1.099_296_8 * v.powf(0.45) - 0.099_296_8
    }
}

/// Whether `bytes` are a reduced photo.
#[must_use]
pub fn e_ridotta(bytes: &[u8]) -> bool {
    bytes.ends_with(FIRMA)
}

/// Whether the file with the pixels of `foto` is a reduced photo.
#[must_use]
pub fn e_file_ridotto(foto: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let legge = || {
        let mut f = std::fs::File::open(crate::copie::vero(foto)).ok()?;
        f.seek(SeekFrom::End(-(FIRMA.len() as i64))).ok()?;
        let mut b = [0; 8];
        f.read_exact(&mut b).ok()?;
        Some(b == *FIRMA)
    };
    legge() == Some(true)
}

/// Makes `foto` reduced, at most `lato` pixels long. `bytes` is its file, for the camera's own
/// picture.
pub fn crea(foto: &Foto, bytes: &[u8], lato: usize) -> Result<Vec<u8>, String> {
    let src = &foto.sorgente;
    let (w, h) = (src.width, src.height);
    let k = (lato as f64 / w.max(h).max(1) as f64).min(1.0);
    let (nw, nh) = (
        ((w as f64 * k).round() as usize).max(1),
        ((h as f64 * k).round() as usize).max(1),
    );
    let img: std::borrow::Cow<'_, Rgb32f> = if (nw, nh) == (w, h) {
        std::borrow::Cow::Borrowed(src)
    } else {
        std::borrow::Cow::Owned(lightcraft_raster::resample::resize(
            src,
            nw,
            nh,
            lightcraft_raster::resample::Filter::Mitchell,
        ))
    };
    let scala = img
        .data
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .fold(1e-4f32, f32::max);
    let codici: Vec<u16> = img
        .data
        .iter()
        .flatten()
        .map(|v| {
            let v = (v / scala).clamp(0.0, 1.0);
            (v.powf(1.0 / GAMMA) * 65535.0).round() as u16
        })
        .collect();
    let jxl = lightcraft_codecs::encode_jxl(
        &EncodeImage::new(nw as u32, nh as u32, 3, Samples::U16(&codici)),
        &JxlOptions {
            quality: QUALITA,
            colour: lightcraft_codecs::JxlColour::Rec2020,
            effort: lightcraft_codecs::JxlEffort::Fast,
            ..Default::default()
        },
        &EncodeMeta::default(),
    )
    .map_err(|e| e.to_string())?;
    drop(codici);

    // The JPEG in front: the camera's own picture, as the library shows a photo never edited.
    let davanti = crate::miniature::rapida(bytes, LATO_JPEG).unwrap_or_else(|| {
        let s = crate::DevelopSettings::default();
        let req = RenderRequest::fit(LATO_JPEG as usize, LATO_JPEG as usize);
        crate::immagine(src, &foto.info, &s, &req)
    });
    let mut meta = foto.meta.clone();
    // The picture is upright already.
    meta.orientation = None;
    let exif = lightcraft_meta::write_exif(&meta);
    let xmp = lightcraft_meta::write_xmp(&meta, None);
    let mut fuori = lightcraft_codecs::encode_jpeg(
        &EncodeImage::rgba8(&davanti),
        85,
        ChromaSubsampling::S420,
        &EncodeMeta {
            exif: Some(&exif),
            xmp: Some(&xmp),
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;

    let i = &foto.info;
    let maschere = || i.mattes.iter().flat_map(|m| m.iter());
    let dati = Dati {
        scala,
        jxl: jxl.len(),
        raw: i.raw,
        temp: i.as_shot_temp,
        tinta: i.as_shot_tint,
        relativo: i.relative_wb,
        relativo_vecchio: i.legacy_relative_wb,
        lente: i.lens,
        colore: i.camera_color.as_deref().cloned(),
        curva: i.camera_tone,
        curva_base: i.default_tone,
        locale: i.local_tone.as_deref().cloned(),
        proraw: i.proraw.as_deref().cloned(),
        maschere: maschere()
            .map(|(k, m)| (k.code(), m.width, m.height))
            .collect(),
        misura: i.native_size.unwrap_or((w, h)),
        profilo: foto.profilo.clone(),
        meta: foto.meta.clone(),
    };
    let dati = serde_json::to_vec(&dati).map_err(|e| e.to_string())?;
    fuori.extend_from_slice(&jxl);
    for (_, m) in maschere() {
        fuori.extend_from_slice(&m.data);
    }
    fuori.extend_from_slice(&dati);
    fuori.extend_from_slice(
        &u32::try_from(dati.len())
            .map_err(|_| "too much data")?
            .to_le_bytes(),
    );
    fuori.extend_from_slice(FIRMA);
    Ok(fuori)
}

/// The facts of a reduced photo, and where its masks begin.
fn dati(bytes: &[u8]) -> Option<(Dati, usize)> {
    let b = bytes.strip_suffix(FIRMA)?;
    let (b, n) = b.split_at_checked(b.len().checked_sub(4)?)?;
    let n = u32::from_le_bytes(n.try_into().ok()?) as usize;
    let da = b.len().checked_sub(n)?;
    let d: Dati = serde_json::from_slice(&b[da..]).ok()?;
    let mut lunghe = 0usize;
    for (_, w, h) in &d.maschere {
        lunghe = lunghe.checked_add(w.checked_mul(*h)?)?;
    }
    Some((d, da.checked_sub(lunghe)?))
}

/// Opens a reduced photo: what the original gives when it is read at this size.
pub(crate) fn apri(
    bytes: &[u8],
) -> Result<(Rgb32f, SourceInfo, lightcraft_meta::Metadata, String), String> {
    let (d, maschere) = dati(bytes).ok_or("damaged reduced photo")?;
    let da = maschere.checked_sub(d.jxl).ok_or("damaged reduced photo")?;
    let letta = lightcraft_codecs::decode(
        &bytes[da..maschere],
        DecodeOptions {
            max_pixels: 1 << 26,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let mut img = letta.image;
    img.data.iter_mut().flatten().for_each(|v| {
        *v = codice(*v).powf(GAMMA) * d.scala;
    });
    let mut m = Mattes::default();
    let mut qui = maschere;
    for (k, w, h) in d.maschere {
        if let (Some(k), Some(data)) = (MatteKind::from_code(k), bytes.get(qui..qui + w * h)) {
            m.push(
                k,
                lightcraft_raster::Image {
                    width: w,
                    height: h,
                    data: data.to_vec(),
                },
            );
        }
        qui += w * h;
    }
    let (w, h) = d.misura;
    let piccola = w.max(h) > img.width.max(img.height);
    let info = SourceInfo {
        raw: d.raw,
        as_shot_temp: d.temp,
        as_shot_tint: d.tinta,
        relative_wb: d.relativo,
        legacy_relative_wb: d.relativo_vecchio,
        lens: d.lente,
        camera_color: d.colore.map(Arc::new),
        camera_tone: d.curva,
        default_tone: d.curva_base,
        local_tone: d.locale.map(Arc::new),
        proraw: d.proraw.map(Arc::new),
        mattes: (!m.is_empty()).then(|| Arc::new(m)),
        native_long: piccola.then(|| w.max(h)),
        native_size: piccola.then_some((w, h)),
    };
    Ok((img, info, d.meta, d.profilo))
}

/// The JPEG a reduced photo opens with, within `lato`.
pub(crate) fn davanti(bytes: &[u8], lato: u32) -> Option<Rgba8> {
    if !e_ridotta(bytes) {
        return None;
    }
    lightcraft_codecs::decode_jpeg_srgb8_fit(bytes, lato, lato)
        .ok()?
        .map(|(i, _)| i)
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::{DevelopSettings, sulla_cpu};

    /// The reduced photo and the original give the same picture, untouched and pushed hard.
    #[test]
    fn a_reduced_raw_develops_like_the_original() {
        let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
            return;
        };
        for nome in ["IMG_1813.CR2", "Sony_ILCE-7M3_UNCOMPRESSED_14bit.ARW"] {
            let p = Path::new(&dir).join(nome);
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            let foto = crate::carica_byte(&p, &bytes, LATO).expect("opens");
            let t = std::time::Instant::now();
            let r = crea(&foto, &bytes, LATO).expect("reduces");
            let fatta = t.elapsed();
            assert!(e_ridotta(&r) && !e_ridotta(&bytes));
            let t = std::time::Instant::now();
            let sua = crate::carica_byte(&p, &r, LATO).expect("opens reduced");
            eprintln!(
                "{nome}: {} KB from {} KB, made in {fatta:?}, read in {:?}",
                r.len() / 1024,
                bytes.len() / 1024,
                t.elapsed()
            );
            assert_eq!(sua.fotocamera(), foto.fotocamera());
            assert_eq!(sua.info.native_size, foto.info.native_size);
            assert_eq!(sua.info.camera_color, foto.info.camera_color);
            assert_eq!(
                lightcraft_meta::extract(&r).model,
                foto.meta.model,
                "the index reads it"
            );
            let mut forte = DevelopSettings::default();
            forte.light.exposure = 1.5;
            forte.light.shadows = 80.0;
            forte.light.highlights = -80.0;
            forte.wb.mode = crate::WbMode::Custom;
            forte.wb.temp = 4000.0;
            for (che, s) in [("neutral", DevelopSettings::default()), ("pushed", forte)] {
                let req = RenderRequest::fit(1200, 1200);
                let (a, b) = (sulla_cpu(&foto, &s, &req), sulla_cpu(&sua, &s, &req));
                assert_eq!((a.width, a.height), (b.width, b.height));
                let mut somma = 0u64;
                let mut lontani = 0u64;
                for (x, y) in a.data.iter().zip(&b.data) {
                    for k in 0..3 {
                        let d = u64::from(x[k].abs_diff(y[k]));
                        somma += d;
                        lontani += u64::from(d > 6);
                    }
                }
                let n = (a.data.len() * 3) as f64;
                let (media, l) = (somma as f64 / n, 100.0 * lontani as f64 / n);
                eprintln!("  {che}: mean {media:.2} of 255, {l:.2}% off by more than 6");
                assert!(media < 1.3 && l < 2.0, "{nome} {che}: {media} {l}");
            }
        }
    }

    #[test]
    fn a_damaged_ridotta_is_refused() {
        let mut b = vec![0u8; 40];
        b.extend_from_slice(FIRMA);
        assert!(apri(&b).is_err());
        assert!(apri(FIRMA).is_err());
        let mut b = b"{}".to_vec();
        b.extend_from_slice(&u32::MAX.to_le_bytes());
        b.extend_from_slice(FIRMA);
        assert!(apri(&b).is_err());
    }
}
