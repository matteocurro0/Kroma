//! Exports: the developed photo at full resolution (or fitted to a long edge) in one of the
//! formats of [`Formato`], in HDR where the format can, with the colour profile and what is known
//! of the photo embedded. The files are written by LightCraft's encoders.

use crate::{DevelopSettings, Foto, RenderRequest, StageCache};
use lightcraft_engine::export::{
    self, Anchor, ExportFormat, ExportOptions, SharpenAmount, SharpenFor, Watermark,
};
use lightcraft_pipeline::{OutputDepth, OutputSpace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formato {
    /// JPEG at a quality from 1 to 100.
    Jpeg(u8),
    /// 8-bit PNG (16-bit when HDR).
    Png,
    /// 16-bit TIFF (Deflate).
    Tiff16,
    /// AVIF at a quality from 1 to 100, 10-bit.
    Avif(u8),
    /// JPEG XL at a quality from 1 to 100 (100: lossless), 16-bit.
    Jxl(u8),
    /// Lossless WebP.
    Webp,
    /// 16-bit PSD.
    Psd,
    /// The RAW data as a DNG, undeveloped (RAW files only).
    Dng,
}

impl Formato {
    fn motore(self) -> ExportFormat {
        match self {
            Self::Jpeg(_) => ExportFormat::Jpeg,
            Self::Png => ExportFormat::Png,
            Self::Tiff16 => ExportFormat::Tiff,
            Self::Avif(_) => ExportFormat::Avif,
            Self::Jxl(_) => ExportFormat::Jxl,
            Self::Webp => ExportFormat::Webp,
            Self::Psd => ExportFormat::Psd,
            Self::Dng => ExportFormat::Dng,
        }
    }

    /// Whether the format can carry an HDR photo.
    #[must_use]
    pub fn porta_hdr(self) -> bool {
        matches!(
            self,
            Self::Jpeg(_) | Self::Png | Self::Avif(_) | Self::Jxl(_)
        )
    }

    /// Whether it can be transparent here. (JPEG XL can too, but such a file is not read back by
    /// Kroma's own decoder.)
    #[must_use]
    pub fn porta_alfa(self) -> bool {
        matches!(self, Self::Png | Self::Tiff16 | Self::Webp)
    }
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
}

/// What the picture is sharpened for, once at its final size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nitidezza {
    /// Left as developed.
    #[default]
    No,
    /// A screen.
    Schermo,
    /// Matte paper.
    Opaca,
    /// Glossy paper.
    Lucida,
}

/// Words written on the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filigrana {
    /// The words.
    pub testo: String,
    /// Where: 0 bottom right, 1 bottom left, 2 centre, 3 top left, 4 top right.
    pub posto: u8,
    /// From 0 to 1.
    pub opacita: f32,
    /// The height of the letters, as a share of the short edge.
    pub misura: f32,
}

/// How to export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opzioni {
    /// The file format.
    pub formato: Formato,
    /// The colour space (HDR files other than JPEG are Rec. 2020, AVIF is sRGB).
    pub spazio: Spazio,
    /// Long edge in pixels; `None` for the full size.
    pub lato: Option<u32>,
    /// Twice the full size, with the detail worked out by a network ([`crate::reti`]). Not in
    /// HDR; `lato` does not count.
    pub doppia: bool,
    /// Embed the camera's data, title, keywords and rights.
    pub metadati: bool,
    /// Embed where the photo was taken too.
    pub luogo: bool,
    /// Photos developed in HDR are written in HDR, where the format can.
    pub hdr: bool,
    /// Sharpening for where the picture will be seen.
    pub nitidezza: Nitidezza,
    /// JPEG: the largest quality that fits in this many KB.
    pub limite_kb: Option<u32>,
    /// The file's name, with [`SEGNAPOSTI`]; empty for the photo's own.
    pub nome: String,
    /// Who made the photo, written when the file does not say.
    pub autore: String,
    /// Who holds the rights.
    pub diritti: String,
    /// Words over the picture.
    pub filigrana: Option<Filigrana>,
    /// The subject alone, the rest transparent, where the format can ([`Formato::porta_alfa`]).
    /// Not in HDR, and without words.
    pub scontorna: bool,
}

impl Default for Opzioni {
    fn default() -> Self {
        Self {
            formato: Formato::Jpeg(90),
            spazio: Spazio::Srgb,
            lato: None,
            doppia: false,
            metadati: true,
            luogo: true,
            hdr: true,
            nitidezza: Nitidezza::No,
            limite_kb: None,
            nome: String::new(),
            autore: String::new(),
            diritti: String::new(),
            filigrana: None,
            scontorna: false,
        }
    }
}

/// What a file name can hold, each replaced with the photo's own.
pub const SEGNAPOSTI: &[&str] = &[
    "{name}", "{seq}", "{date}", "{time}", "{camera}", "{lens}", "{iso}",
];

/// The name `modello` gives to `foto`, the `n`-th exported (from 1), without extension: what a
/// disk does not accept in a name becomes `_`.
#[must_use]
pub fn nome_da(modello: &str, foto: &Path, meta: &lightcraft_meta::Metadata, n: usize) -> String {
    let suo = crate::copie::radice(foto);
    if modello.trim().is_empty() {
        return suo;
    }
    let t = meta.capture_time.as_ref();
    let nome = modello
        .replace(
            "{date}",
            &t.map_or(String::new(), |t| {
                format!("{:04}{:02}{:02}", t.year, t.month, t.day)
            }),
        )
        .replace(
            "{time}",
            &t.map_or(String::new(), |t| {
                format!("{:02}{:02}{:02}", t.hour, t.minute, t.second)
            }),
        )
        .replace("{camera}", meta.model.as_deref().unwrap_or("").trim())
        .replace("{lens}", meta.lens_model.as_deref().unwrap_or("").trim())
        .replace("{iso}", &meta.iso.map_or(String::new(), |i| i.to_string()))
        .replace("{seq}", &format!("{n:03}"))
        // Last: the photo's name may hold braces.
        .replace("{name}", &suo);
    let nome: String = nome
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops the dots and spaces at the end; a dot at the start hides the file.
    let nome = nome
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' ']);
    if nome.is_empty() {
        suo
    } else {
        nome.to_owned()
    }
}

impl Opzioni {
    /// The file extension.
    #[must_use]
    pub fn estensione(&self) -> &'static str {
        self.formato.motore().extension()
    }

    /// Whether the file holds the subject alone.
    fn scontornata(&self) -> bool {
        self.scontorna && self.formato.porta_alfa()
    }

    /// The engine's options for a photo developed in HDR or not.
    fn motore(&self, hdr: bool) -> ExportOptions {
        let qualita = match self.formato {
            Formato::Jpeg(q) | Formato::Avif(q) | Formato::Jxl(q) => q.clamp(1, 100),
            _ => 90,
        };
        ExportOptions {
            format: self.formato.motore(),
            quality: qualita,
            ppi: 300,
            limit_kb: self
                .limite_kb
                .filter(|_| matches!(self.formato, Formato::Jpeg(_))),
            sharpen: match self.nitidezza {
                Nitidezza::No => SharpenFor::None,
                Nitidezza::Schermo => SharpenFor::Screen,
                Nitidezza::Opaca => SharpenFor::Matte,
                Nitidezza::Lucida => SharpenFor::Glossy,
            },
            sharpen_amount: SharpenAmount::Standard,
            color_space: self.spazio.uscita(),
            bit_depth: match self.formato {
                Formato::Avif(_) => Some(10),
                Formato::Jxl(_) | Formato::Tiff16 | Formato::Psd => Some(16),
                _ => None,
            },
            hdr: hdr && self.hdr && !self.doppia && !self.scontornata() && self.formato.porta_hdr(),
            jxl_lossless: matches!(self.formato, Formato::Jxl(100)),
            watermark: self
                .filigrana
                .as_ref()
                .filter(|f| !f.testo.trim().is_empty() && !self.scontornata())
                .map(|f| Watermark {
                    text: f.testo.clone(),
                    size: f.misura.clamp(0.01, 0.3),
                    opacity: f.opacita.clamp(0.0, 1.0),
                    anchor: match f.posto {
                        1 => Anchor::BottomLeft,
                        2 => Anchor::Center,
                        3 => Anchor::TopLeft,
                        4 => Anchor::TopRight,
                        _ => Anchor::BottomRight,
                    },
                    color: [255; 3],
                    shadow: true,
                    ..Watermark::default()
                }),
            ..ExportOptions::default()
        }
    }
}

/// What `foto` says of itself (camera, lens, date), without opening the picture; the date is the
/// one put right by the user.
#[must_use]
pub fn meta_di(foto: &Path) -> lightcraft_meta::Metadata {
    let mut m = crate::segni::testa(foto, 1 << 20)
        .map(|b| lightcraft_meta::extract(&b))
        .unwrap_or_default();
    if let Ok(Some(s)) = crate::sidecar::leggi(&crate::sidecar::percorso(foto)) {
        crate::orologio::correggi(&mut m, s.sposta_data);
    }
    m
}

fn gps([latitude, longitude]: [f64; 2]) -> lightcraft_meta::Gps {
    lightcraft_meta::Gps {
        latitude,
        longitude,
        altitude: None,
    }
}

/// A free name for `nome` in `cartella`: with the export's extension, then "-2", "-3"… so
/// nothing is overwritten.
#[must_use]
pub fn nome_libero(cartella: &Path, nome: &str, estensione: &str) -> PathBuf {
    let mut p = cartella.join(format!("{nome}.{estensione}"));
    let mut n = 2;
    while p.exists() {
        p = cartella.join(format!("{nome}-{n}.{estensione}"));
        n += 1;
    }
    p
}

/// Opens `percorso` for an export with `s`, with all it needs made first (its RAW cleaned, what
/// takes the place of the things erased, its sky). Slow: on a worker.
pub fn prepara(
    percorso: &Path,
    s: &DevelopSettings,
    o: &Opzioni,
    a: &crate::pulito::Avanzamento,
) -> Result<Foto, String> {
    if o.formato == Formato::Dng {
        // A DNG is made from the file: decoding it here is only for its data.
        return crate::carica_per(percorso, 64, s).map_err(|e| e.to_string());
    }
    crate::pulito::assicura_con(percorso, s, a).map_err(|e| e.to_string())?;
    let f = crate::carica_per(percorso, usize::MAX, s).map_err(|e| e.to_string())?;
    crate::cancella::assicura(&f, s)?;
    crate::cielo::assicura(&f, s);
    Ok(f)
}

/// Develops `foto` (best loaded at full resolution) with `s` and writes it to `destinazione`.
/// `segni` holds the title, keywords and stars written in it. Returns the width and height.
pub fn esporta(
    foto: &Foto,
    s: &DevelopSettings,
    segni: Option<&crate::sidecar::Sidecar>,
    o: &Opzioni,
    destinazione: &Path,
) -> Result<(u32, u32), String> {
    esporta_con(foto, s, segni, o, destinazione, &|_| true)
}

/// [`esporta`], telling `avanza` how much of the doubling is done; it stops by answering `false`.
pub fn esporta_con(
    foto: &Foto,
    s: &DevelopSettings,
    segni: Option<&crate::sidecar::Sidecar>,
    o: &Opzioni,
    destinazione: &Path,
    avanza: &dyn Fn(f32) -> bool,
) -> Result<(u32, u32), String> {
    // What goes in the file. The pixels are already upright: it must not turn them again.
    let meta = o.metadati.then(|| {
        let mut m = foto.meta.clone();
        if o.formato != Formato::Dng {
            m.orientation = None;
        }
        if !o.luogo {
            m.gps = None;
            m.sublocation = None;
            m.city = None;
            m.state = None;
            m.country = None;
        }
        if let Some(c) = segni {
            if let Some(q) = c.luogo.filter(|_| o.luogo) {
                m.gps = Some(gps(q));
            }
            crate::orologio::correggi(&mut m, c.sposta_data);
            let testo = |t: &str| Some(t.trim().to_owned()).filter(|t| !t.is_empty());
            m.title = testo(&c.titolo).or(m.title);
            m.caption = testo(&c.didascalia).or(m.caption);
            if !c.parole.is_empty() {
                m.keywords.clone_from(&c.parole);
            }
            if c.valutazione > 0 {
                m.rating = Some(c.valutazione.min(5) as i8);
            }
        }
        for (campo, t) in [(&mut m.artist, &o.autore), (&mut m.copyright, &o.diritti)] {
            if campo.as_deref().is_none_or(|c| c.trim().is_empty()) && !t.trim().is_empty() {
                *campo = Some(t.trim().to_owned());
            }
        }
        m
    });
    let (bytes, lati) = if o.formato == Formato::Dng {
        dng(foto, meta.as_ref(), o)?
    } else {
        let (pw, ph) = crate::dimensioni_piene(foto, s);
        let (w, h) = match o.lato {
            Some(l) if !o.doppia && f64::from(l) < pw.max(ph) => {
                let k = f64::from(l) / pw.max(ph);
                ((pw * k).round().max(1.0), (ph * k).round().max(1.0))
            }
            _ => (pw, ph),
        };
        let m = o.motore(s.hdr.enabled);
        let cache = StageCache::default();
        let sviluppa = |depth: OutputDepth| {
            let mut req = RenderRequest::exact(w as usize, h as usize);
            req.space = m.effective_space();
            req.depth = depth;
            lightcraft_gpu::render(&foto.quadro(s), &foto.info, s, &req, Some(&cache))
                .unwrap_or_else(|| {
                    lightcraft_pipeline::render_cached(&foto.quadro(s), &foto.info, s, &req, &cache)
                })
        };
        let mut r = sviluppa(m.effective_depth());
        if o.doppia {
            raddoppia(&mut r, avanza)?;
        }
        let lati = (r.image.width as u32, r.image.height as u32);
        let bytes = if o.scontornata() {
            scontornato(foto, s, r, &m, meta.as_ref())?
        } else if m.hdr && matches!(o.formato, Formato::Jpeg(_)) {
            // Two renditions: the SDR one everyone sees, and the map that lights it up.
            let hdr = sviluppa(OutputDepth::F32Hdr)
                .deep
                .ok_or("the HDR render has no float samples")?;
            export::encode_gain_map_jpeg(&r.image, &hdr, &m, meta.as_ref())?
        } else {
            export::encode_rendered(&r, &m, meta.as_ref())?
        };
        (bytes, lati)
    };
    if let Some(d) = destinazione.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut tmp = destinazione.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, destinazione).map_err(|e| e.to_string())?;
    Ok(lati)
}

/// The file of the subject of `r` alone, on nothing.
fn scontornato(
    foto: &Foto,
    s: &DevelopSettings,
    mut r: lightcraft_pipeline::Rendered,
    m: &ExportOptions,
    meta: Option<&lightcraft_meta::Metadata>,
) -> Result<Vec<u8>, String> {
    use crate::scontorno::Scontornata;
    use lightcraft_codecs::{EncodeImage, EncodeMeta, Samples, encode, icc};
    let (w, h) = (r.image.width, r.image.height);
    let alfa = crate::scontorno::soggetto(foto, s, w, h)?;
    match &mut r.deep {
        Some(d) => export::output_sharpen_deep(d, m.sharpen, m.sharpen_amount),
        None => export::output_sharpen(&mut r.image, m.sharpen, m.sharpen_amount),
    }
    let sola = crate::scontorno::applica(&r, &alfa);
    drop(r);
    let campioni = match &sola {
        Scontornata::Otto(v) => Samples::U8(v),
        Scontornata::Sedici(v) => Samples::U16(v),
    };
    let e = EncodeImage::new(w as u32, h as u32, 4, campioni);
    let spazio = m.effective_space();
    let profilo = icc::write_named(export::named_space(spazio));
    let exif = meta.map(lightcraft_meta::write_exif);
    let xmp = meta.map(|m| lightcraft_meta::write_xmp(m, None));
    let dati = EncodeMeta {
        icc: Some(&profilo),
        exif: exif.as_deref(),
        xmp: xmp.as_deref(),
        ppi: Some(m.ppi),
    };
    match m.format {
        ExportFormat::Png => encode::encode_png_with(&e, &dati, m.png_compression),
        ExportFormat::Tiff => encode::encode_tiff(&e, m.tiff_compression, &dati),
        ExportFormat::Webp => encode::encode_webp_lossless(&e, &dati),
        f => return Err(format!("{f:?} has no transparency")),
    }
    .map_err(|e| e.to_string())
}

/// Makes a developed picture twice as large.
fn raddoppia(
    r: &mut lightcraft_pipeline::Rendered,
    avanza: &dyn Fn(f32) -> bool,
) -> Result<(), String> {
    use lightcraft_pipeline::DeepSamples;
    let (w, h) = (r.image.width, r.image.height);
    let mut grande = crate::Rgba8::new(w * 2, h * 2);
    let prima = std::mem::replace(&mut r.image, crate::Rgba8::new(1, 1));
    let otto = |v: f32| (v * 255.0 + 0.5) as u8;
    let profonda = r.deep.take();
    let mut sedici = Vec::new();
    match profonda.as_ref().map(|d| &d.samples) {
        Some(DeepSamples::U16(v)) => {
            sedici = vec![0u16; w * h * 12];
            crate::reti::raddoppia(
                (w, h),
                &|x, y| std::array::from_fn(|c| f32::from(v[(y * w + x) * 3 + c]) / 65535.0),
                &mut |x, y, p| {
                    let i = y * w * 2 + x;
                    grande.data[i] = [otto(p[0]), otto(p[1]), otto(p[2]), 255];
                    for c in 0..3 {
                        sedici[i * 3 + c] = (p[c] * 65535.0 + 0.5) as u16;
                    }
                },
                avanza,
            )?;
        }
        _ => crate::reti::raddoppia(
            (w, h),
            &|x, y| {
                let p = prima.data[y * w + x];
                std::array::from_fn(|c| f32::from(p[c]) / 255.0)
            },
            &mut |x, y, p| {
                grande.data[y * w * 2 + x] = [otto(p[0]), otto(p[1]), otto(p[2]), 255];
            },
            avanza,
        )?,
    }
    r.image = grande;
    r.deep = profonda
        .filter(|_| !sedici.is_empty())
        .map(|d| lightcraft_pipeline::DeepImage {
            width: w * 2,
            height: h * 2,
            space: d.space,
            samples: DeepSamples::U16(sedici),
        });
    Ok(())
}

/// The RAW data of `foto` as a DNG, undeveloped, with `meta` inside.
fn dng(
    foto: &Foto,
    meta: Option<&lightcraft_meta::Metadata>,
    o: &Opzioni,
) -> Result<(Vec<u8>, (u32, u32)), String> {
    let bytes = crate::copie::byte(&foto.percorso).map_err(|e| e.to_string())?;
    if lightcraft_raw::probe(&bytes).is_none() {
        return Err("DNG export needs a RAW photo".into());
    }
    let mut raw = lightcraft_raw::decode(&bytes).map_err(|e| e.to_string())?;
    drop(bytes);
    if !o.luogo {
        raw.metadata.gps = None;
    } else if let Some(g) = meta.and_then(|m| m.gps) {
        raw.metadata.gps = Some(g);
    }
    let (bytes, (w, h)) = lightcraft_raw::write_dng_with_size(
        &raw,
        &lightcraft_raw::DngWriteOptions {
            xmp: meta.map(|m| lightcraft_meta::write_xmp(m, None)),
            compression: lightcraft_raw::DngCompression::Lj92 { tile: 256 },
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    Ok((bytes, (w as u32, h as u32)))
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn names_from_a_template() {
        let mut m = lightcraft_meta::Metadata {
            model: Some("Canon EOS 200D".into()),
            iso: Some(400),
            ..Default::default()
        };
        let p = Path::new("/a/IMG_0001.CR2");
        assert_eq!(nome_da("", p, &m, 3), "IMG_0001");
        assert_eq!(nome_da("{name}-{seq}", p, &m, 3), "IMG_0001-003");
        assert_eq!(
            nome_da("{camera} ISO {iso}", p, &m, 1),
            "Canon EOS 200D ISO 400"
        );
        // Nothing that leaves the folder, nothing empty.
        assert_eq!(nome_da("../a/b", p, &m, 1), "_a_b");
        assert_eq!(nome_da("{date}", p, &m, 1), "IMG_0001");
        m.model = Some("A/B".into());
        assert_eq!(nome_da("{camera}", p, &m, 1), "A_B");
    }

    /// Where the user said it was goes in the file, unless places are left out.
    #[test]
    fn the_place_given_by_hand_is_exported() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let foto = crate::carica(&p, 400).unwrap();
        let s = foto.impostazioni_iniziali();
        let mut c = crate::sidecar::Sidecar::nuovo(s.clone());
        c.luogo = Some([41.9, -12.5]);
        for luogo in [true, false] {
            let o = Opzioni {
                lato: Some(64),
                metadati: true,
                luogo,
                ..Default::default()
            };
            let d = std::env::temp_dir().join(format!("kroma-luogo-{}.jpg", std::process::id()));
            esporta(&foto, &s, Some(&c), &o, &d).unwrap();
            let g = lightcraft_meta::extract(&std::fs::read(&d).unwrap()).gps;
            std::fs::remove_file(&d).unwrap();
            assert_eq!(g.is_some(), luogo);
            if let Some(g) = g {
                assert!((g.latitude - 41.9).abs() < 1e-4 && (g.longitude + 12.5).abs() < 1e-4);
            }
        }
    }

    /// The subject alone, in every format that can be transparent.
    #[test]
    fn the_background_is_left_out() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let foto = crate::carica(&p, 512).unwrap();
        let s = foto.impostazioni_iniziali();
        for formato in [Formato::Png, Formato::Tiff16, Formato::Webp] {
            let o = Opzioni {
                formato,
                scontorna: true,
                ..Default::default()
            };
            let dir = std::env::var_os("KROMA_VEDI").map_or_else(std::env::temp_dir, PathBuf::from);
            let d = dir.join(format!("sola-{}.{}", std::process::id(), o.estensione()));
            let (w, h) = esporta(&foto, &s, None, &o, &d).unwrap();
            let i =
                lightcraft_codecs::decode(&std::fs::read(&d).unwrap(), Default::default()).unwrap();
            if std::env::var_os("KROMA_VEDI").is_none() {
                std::fs::remove_file(&d).unwrap();
            }
            assert_eq!(
                (i.image.width as u32, i.image.height as u32),
                (w, h),
                "{formato:?}"
            );
            let alfa = |x: f64, y: f64| {
                let k = (y * f64::from(h)) as usize * w as usize + (x * f64::from(w)) as usize;
                i.alpha.as_ref().expect("transparent").data[k]
            };
            // The face and the suit stay, what hangs behind goes.
            assert!(
                alfa(0.44, 0.22) > 0.98 && alfa(0.4, 0.8) > 0.98,
                "{formato:?}"
            );
            assert!(
                alfa(0.03, 0.1) < 0.02 && alfa(0.97, 0.3) < 0.02,
                "{formato:?}"
            );
        }
        // A format without transparency keeps the whole photo.
        let o = Opzioni {
            scontorna: true,
            ..Default::default()
        };
        assert!(!o.scontornata());
    }

    #[test]
    fn options_saved_by_earlier_versions_are_read() {
        let o: Opzioni = serde_json::from_str(
            r#"{"formato":{"jpeg":85},"spazio":"srgb","lato":2048,"metadati":false}"#,
        )
        .unwrap();
        assert_eq!(o.formato, Formato::Jpeg(85));
        assert!(!o.metadati && o.hdr && o.nome.is_empty());
    }

    /// The photo of `KROMA_DOPPIA`, whole, twice as large: to be timed and looked at in
    /// `KROMA_VEDI`.
    #[test]
    fn a_whole_photo_twice_as_large() {
        let (Some(foto), Some(v)) = (
            std::env::var_os("KROMA_DOPPIA"),
            std::env::var_os("KROMA_VEDI"),
        ) else {
            return;
        };
        crate::acceleratore::tests::pronto();
        let t = std::time::Instant::now();
        let s = DevelopSettings::default();
        let o = Opzioni {
            doppia: true,
            ..Opzioni::default()
        };
        let f = prepara(
            Path::new(&foto),
            &s,
            &o,
            &crate::pulito::Avanzamento::default(),
        )
        .expect("opens");
        let detto = std::cell::Cell::new(0);
        let avanza = |q: f32| {
            if (q * 20.0) as i32 > detto.get() {
                detto.set((q * 20.0) as i32);
                eprintln!("MIS {:.0}% after {:.0?}", q * 100.0, t.elapsed());
            }
            true
        };
        let fatto = esporta_con(&f, &s, None, &o, &Path::new(&v).join("doppia.jpg"), &avanza)
            .expect("exports");
        let stato = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let picco = stato.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("");
        eprintln!("MIS {fatto:?} in {:.0?}, {picco}", t.elapsed());
    }
}
