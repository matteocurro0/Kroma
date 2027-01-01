//! Kroma's engine layer over LightCraft (storytold/lightcraft, MIT OR Apache-2.0).
//!
//! Kroma keeps its own interface and folder workflow; underneath, LightCraft's engine opens
//! the files (every RAW format of craft-raw, JPEG, PNG, TIFF…, with the camera's colour model
//! and look) and its scene-referred pipeline develops them, on the window's GPU when it can and
//! on the CPU otherwise. This crate is the narrow surface the app uses.

pub mod acceleratore;
pub mod archivio;
pub mod armonia;
pub mod atmosfera;
pub mod automatico;
pub mod cancella;
pub mod cielo;
pub mod copie;
pub mod cronologia;
pub mod curva;
pub mod esporta;
pub mod file;
pub mod grana;
pub mod impila;
pub mod importa;
pub mod inquadratura;
pub mod intelligenti;
pub mod livelli;
pub mod macchie;
pub mod mappa;
pub mod maschere;
pub mod miei_profili;
pub mod migliora;
pub mod miniature;
pub mod mio_stile;
pub mod novita;
pub mod obiettivi;
pub mod orologio;
pub mod prelievo;
pub mod preset;
pub mod profili;
pub mod prova;
pub mod pulito;
mod rete_onnx;
pub mod reti;
pub mod ricerca;
pub mod ridotta;
pub mod risorse;
pub mod ritaglio;
pub mod scelta;
pub mod scheda;
pub mod schermo;
mod scontorno;
pub mod segni;
pub mod sfocatura;
pub mod sidecar;
pub mod stampa;
pub mod stile;
pub mod trasmetti;
pub mod unione;
pub mod unioni;
pub mod volti;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use lightcraft_develop::{self as develop, DevelopSettings, WbMode, controls};
pub use lightcraft_gpu as gpu;
pub use lightcraft_meta::Metadata as Metadati;
pub use lightcraft_pipeline::{DeepSamples as Campioni, OutputDepth as Profondita};
pub use lightcraft_pipeline::{RenderRequest, SourceInfo, StageCache};
pub use lightcraft_raster::{Histogram, Rgb32f, Rgba8};

/// A photo opened for developing: its scene-linear source and what the pipeline needs to know.
#[derive(Clone)]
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
    /// The user's camera profile it was decoded with, or "" (see [`miei_profili`]).
    pub profilo: String,
    /// Its RAW cleaned of noise, when the settings it was read for asked for it.
    pub pulita: Option<Arc<pulito::Pulita>>,
}

impl Foto {
    /// "Canon EOS 200D", or empty when the file does not say.
    #[must_use]
    pub fn fotocamera(&self) -> String {
        let marca = self.meta.make.as_deref().unwrap_or("").trim();
        let modello = self.meta.model.as_deref().unwrap_or("").trim();
        // What the merges write when they were made of photos without a camera.
        if modello == "LightCraft" {
            return String::new();
        }
        // Most models already start with the make ("Canon EOS 200D"); don't say it twice.
        let prima = marca.split_whitespace().next().unwrap_or("");
        if prima.is_empty() || modello.to_lowercase().starts_with(&prima.to_lowercase()) {
            modello.to_string()
        } else {
            format!("{marca} {modello}").trim().to_string()
        }
    }

    /// The lens as the file names it ("EF-S18-55mm f/4-5.6 IS STM"), or empty.
    #[must_use]
    pub fn obiettivo(&self) -> String {
        let nome = self.meta.lens_model.as_deref().unwrap_or("").trim();
        if !nome.is_empty() {
            return nome.to_string();
        }
        match self.meta.lens_spec {
            Some([da, a, ..]) if da > 0.0 && a > da => format!("{da:.0}\u{2013}{a:.0} mm"),
            Some([da, ..]) if da > 0.0 => format!("{da:.0} mm"),
            _ => String::new(),
        }
    }

    /// The settings a photo starts from: neutral, white balance as shot.
    #[must_use]
    pub fn impostazioni_iniziali(&self) -> DevelopSettings {
        DevelopSettings::default()
    }

    /// Whether white balance is shown in Kelvin (a raw with a camera colour model) or on the
    /// relative −100…+100 scale of rendered files, as LightCraft does.
    #[must_use]
    pub fn bianco_in_kelvin(&self) -> bool {
        self.info.raw && !self.info.relative_wb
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
    let bytes = copie::byte(path).map_err(ErroreCarica::Lettura)?;
    carica_byte(path, &bytes, lato_max)
}

/// [`carica`] for a photo with settings `s`: a camera profile of the user's is part of decoding.
pub fn carica_per(path: &Path, lato_max: usize, s: &DevelopSettings) -> Result<Foto, ErroreCarica> {
    let bytes = copie::byte(path).map_err(ErroreCarica::Lettura)?;
    let pulita = pulito::fatta(path, s);
    carica_byte_con(path, &bytes, lato_max, &s.profile.id, pulita.as_ref())
}

/// Runs `f` with half of the processor, for work nobody is waiting for: what is on the screen
/// keeps the rest.
pub fn con_meta_processore<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    static META: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    let meta = META.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 2);
        rayon::ThreadPoolBuilder::new()
            .num_threads(n.max(1))
            .build()
            .ok()
    });
    match meta {
        Some(p) => p.install(f),
        None => f(),
    }
}

/// The camera profile a photo with settings `s` is decoded with: what [`Foto::profilo`] says of
/// one that is.
#[must_use]
pub fn profilo_di(s: &DevelopSettings) -> &str {
    if miei_profili::dcp(&s.profile.id).is_some() {
        &s.profile.id
    } else {
        ""
    }
}

/// [`carica`] from bytes already read.
pub fn carica_byte(path: &Path, bytes: &[u8], lato_max: usize) -> Result<Foto, ErroreCarica> {
    carica_byte_con(path, bytes, lato_max, "", None)
}

fn carica_byte_con(
    path: &Path,
    bytes: &[u8],
    lato_max: usize,
    profilo: &str,
    pulita: Option<&pulito::Fatta>,
) -> Result<Foto, ErroreCarica> {
    let dcp = miei_profili::dcp(profilo);
    if !e_foto(bytes) {
        return Err(ErroreCarica::NonImmagine);
    }
    if ridotta::e_ridotta(bytes) {
        let (img, info, meta, _) = ridotta::apri(bytes).map_err(ErroreCarica::Danneggiato)?;
        return Ok(Foto {
            percorso: path.to_path_buf(),
            nome: copie::mostrato(path),
            sorgente: Arc::new(img),
            info,
            meta,
            // The profile is in its pixels: asked for another, it cannot be read again.
            profilo: dcp.map_or_else(String::new, |_| profilo.to_owned()),
            pulita: None,
        });
    }
    let meta = lightcraft_meta::extract(bytes);
    let (img, pulita, mut info) = match pulita {
        Some(f) if f.metodo != pulito::Metodo::Foto => {
            let con = lightcraft_engine::media::RawDecode {
                dcp: dcp.as_deref(),
                ..Default::default()
            };
            lightcraft_engine::files::load_vec_pair(bytes.to_vec(), lato_max, &f.file, con)
                .map(|(img, p, info)| (img, p.map(|p| f.pulita(p)), info))
        }
        f => lightcraft_engine::files::load_bytes_with(bytes, lato_max, dcp.as_deref()).map(
            |(img, info)| {
                let p = f.and_then(|f| Some(f.pulita(f.leggi(&img)?)));
                (img, p, info)
            },
        ),
    }
    .map_err(ErroreCarica::Danneggiato)?;
    // A reduced source still knows the photo's real size: 100 % zoom and the preview's
    // spatial adjustments (sharpening, noise reduction) follow the full-size picture.
    if info.native_size.is_none()
        && let Ok(p) = lightcraft_engine::files::probe_bytes("", bytes)
    {
        let (mut w, mut h) = (p.width as usize, p.height as usize);
        if (w > h) != (img.width > img.height) {
            std::mem::swap(&mut w, &mut h);
        }
        if w.max(h) > img.width.max(img.height) {
            info.native_size = Some((w, h));
            info.native_long = Some(w.max(h));
        }
    }
    let nome = copie::mostrato(path);
    Ok(Foto {
        percorso: path.to_path_buf(),
        nome,
        sorgente: Arc::new(img),
        info,
        meta,
        profilo: dcp.map_or_else(String::new, |_| profilo.to_owned()),
        pulita,
    })
}

/// An HDR picture: linear Rec.709, 1.0 = SDR white, highlights above.
pub enum FotoHdr {
    /// An `Rgba16Float` texture on the window's device: it never left the GPU.
    Texture(gpu::wgpu::Texture),
    /// RGB samples in memory (CPU pipeline, or a GPU render that had to read back).
    Float {
        /// Width in pixels.
        w: u32,
        /// Height in pixels.
        h: u32,
        /// Three samples per pixel.
        rgb: Vec<f32>,
    },
}

/// A mask to show over the photo: which one, and its colour. On the window's GPU it comes as a
/// picture of its own; from the CPU it is painted on the photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Velo {
    /// [`maschere::Mask::id`].
    pub maschera: u32,
    /// sRGB.
    pub colore: [u8; 3],
}

impl Velo {
    fn in_richiesta(sopra: Sopra, req: &mut RenderRequest) {
        req.proof = sopra.prova.map(prova::Prova::per_richiesta);
        let velo = sopra.velo;
        if let Some((v, id)) = velo.and_then(|v| Some((v, u16::try_from(v.maschera).ok()?))) {
            req.overlay = lightcraft_pipeline::Overlay::Mask {
                id,
                view: lightcraft_pipeline::MaskView::Color,
                color: v.colore,
                opacity: 55,
            };
        }
    }
}

/// What is shown with a developed photo, and is no part of its settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sopra {
    /// A mask over it.
    pub velo: Option<Velo>,
    /// Another place whose colours are simulated.
    pub prova: Option<prova::Prova>,
    /// Goes up when the screen's profile changes ([`schermo::usa`]): what was made is made again.
    pub schermo: u32,
}

/// A window of the photo: the whole photo's size, then the window's x, y, width and height.
pub type Finestra = ((u32, u32), (u32, u32, u32, u32));

/// Develops `foto` in HDR, fitted to `max_w × max_h` or the `finestra` of it, in one render:
/// its 8-bit copy (highlights clipped) with the histogram, and the HDR picture. On the window's
/// GPU both stay there as textures. No HDR picture when the render gave no float samples.
#[must_use]
pub fn sviluppa_hdr(
    foto: &Foto,
    s: &DevelopSettings,
    max_w: u32,
    max_h: u32,
    finestra: Option<Finestra>,
    sopra: Sopra,
    cache: &StageCache,
) -> (Risultato, Option<FotoHdr>) {
    let mut req = match finestra {
        Some((intero, f)) => richiesta_finestra(intero, f),
        None => RenderRequest::fit(max_w as usize, max_h as usize),
    };
    req.depth = lightcraft_pipeline::OutputDepth::F32Hdr;
    req.space = lightcraft_pipeline::OutputSpace::Srgb;
    Velo::in_richiesta(sopra, &mut req);
    let r = match lightcraft_gpu::render_display(&foto.quadro(s), &foto.info, s, &req, Some(cache))
    {
        Some(lightcraft_gpu::Output::Display { frame, histogram }) => {
            let r = Risultato::Texture {
                texture: frame.texture,
                istogramma: histogram,
                velo: frame.veil,
            };
            return (r, frame.hdr.map(FotoHdr::Texture));
        }
        Some(lightcraft_gpu::Output::Image(r)) => r,
        None => lightcraft_pipeline::render_cached(&foto.quadro(s), &foto.info, s, &req, cache),
    };
    let hdr = r.deep.and_then(|d| match d.samples {
        lightcraft_pipeline::DeepSamples::F32(rgb) => Some(FotoHdr::Float {
            w: d.width as u32,
            h: d.height as u32,
            rgb,
        }),
        _ => None,
    });
    let r = Risultato::Pixel {
        immagine: r.image,
        istogramma: r.histogram,
    };
    (r, hdr)
}

/// A developed preview.
pub enum Risultato {
    /// A texture on the window's device (`Rgba8Unorm`, sRGB-encoded): no copy through memory.
    Texture {
        /// The developed picture.
        texture: gpu::wgpu::Texture,
        /// Its histogram.
        istogramma: Histogram,
        /// The mask asked for with [`Velo`], to lay over the picture (its colour, not
        /// premultiplied, with the mask in the alpha).
        velo: Option<gpu::wgpu::Texture>,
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
    rendi(
        foto,
        s,
        &RenderRequest::fit(max_w as usize, max_h as usize),
        cache,
    )
}

/// [`sviluppa`], or [`sviluppa_finestra`] with a `finestra`, with a mask shown over the photo.
#[must_use]
pub fn sviluppa_con_velo(
    foto: &Foto,
    s: &DevelopSettings,
    (max_w, max_h): (u32, u32),
    finestra: Option<Finestra>,
    sopra: Sopra,
    cache: &StageCache,
) -> Risultato {
    let mut req = match finestra {
        Some((intero, f)) => richiesta_finestra(intero, f),
        None => RenderRequest::fit(max_w as usize, max_h as usize),
    };
    Velo::in_richiesta(sopra, &mut req);
    schermo::rendi(foto, s, req, cache)
}

/// Width and height of `foto` developed with `s` at full resolution (after the crop): 100 %
/// zoom, and a full-size export.
#[must_use]
pub fn dimensioni_piene(foto: &Foto, s: &DevelopSettings) -> (f64, f64) {
    let src = &foto.sorgente;
    let (w, h) = lightcraft_pipeline::native_output_size(src.width, src.height, s);
    // The source may be a reduced copy: scale to the photo's real long edge.
    let lungo = src.width.max(src.height).max(1) as f64;
    let vero = foto.info.native_long.map_or(lungo, |n| n as f64);
    let k = (vero / lungo).max(1.0);
    ((w * k).round(), (h * k).round())
}

/// Develops the window `finestra` (x, y, w, h) of `foto` shown at `intero` for the whole
/// picture (a zoomed view): only that part is developed.
#[must_use]
pub fn sviluppa_finestra(
    foto: &Foto,
    s: &DevelopSettings,
    intero: (u32, u32),
    finestra: (u32, u32, u32, u32),
    cache: &StageCache,
) -> Risultato {
    schermo::rendi(foto, s, richiesta_finestra(intero, finestra), cache)
}

fn richiesta_finestra(intero: (u32, u32), f: (u32, u32, u32, u32)) -> RenderRequest {
    let mut req = RenderRequest::exact(intero.0 as usize, intero.1 as usize);
    req.window = Some(lightcraft_pipeline::PixelWindow {
        x: f.0 as usize,
        y: f.1 as usize,
        w: f.2 as usize,
        h: f.3 as usize,
    });
    req
}

fn rendi(foto: &Foto, s: &DevelopSettings, req: &RenderRequest, cache: &StageCache) -> Risultato {
    match lightcraft_gpu::render_display(&foto.quadro(s), &foto.info, s, req, Some(cache)) {
        Some(lightcraft_gpu::Output::Display { frame, histogram }) => Risultato::Texture {
            texture: frame.texture,
            istogramma: histogram,
            velo: frame.veil,
        },
        Some(lightcraft_gpu::Output::Image(r)) => Risultato::Pixel {
            immagine: r.image,
            istogramma: r.histogram,
        },
        None => {
            let r = lightcraft_pipeline::render_cached(&foto.quadro(s), &foto.info, s, req, cache);
            Risultato::Pixel {
                immagine: r.image,
                istogramma: r.histogram,
            }
        }
    }
}

/// An HDR picture in memory: width, height, and linear Rec.709 samples, 1 for SDR white.
pub type HdrInMemoria = (u32, u32, Vec<f32>);

/// [`sviluppa_con_velo`] for another device: in memory, in sRGB whatever this screen is, any mask
/// painted on it; with `hdr` also the HDR picture.
#[must_use]
pub fn sviluppa_in_memoria(
    foto: &Foto,
    s: &DevelopSettings,
    (max_w, max_h): (u32, u32),
    finestra: Option<Finestra>,
    sopra: Sopra,
    hdr: bool,
    cache: &StageCache,
) -> (Rgba8, Option<HdrInMemoria>) {
    let mut req = match finestra {
        Some((intero, f)) => richiesta_finestra(intero, f),
        None => RenderRequest::fit(max_w as usize, max_h as usize),
    };
    if hdr {
        req.depth = lightcraft_pipeline::OutputDepth::F32Hdr;
        req.space = lightcraft_pipeline::OutputSpace::Srgb;
    }
    Velo::in_richiesta(sopra, &mut req);
    let src = foto.quadro(s);
    let r = lightcraft_gpu::render(&src, &foto.info, s, &req, Some(cache))
        .unwrap_or_else(|| lightcraft_pipeline::render_cached(&src, &foto.info, s, &req, cache));
    let deep = r.deep.and_then(|d| match d.samples {
        lightcraft_pipeline::DeepSamples::F32(v) => Some((d.width as u32, d.height as u32, v)),
        _ => None,
    });
    (r.image, deep)
}

/// Develops a still picture: on the CPU, which leaves the device to the photo on screen, unless
/// there is light in the air, which only the GPU spreads.
#[must_use]
pub fn immagine(
    sorgente: &std::sync::Arc<lightcraft_raster::Rgb32f>,
    info: &lightcraft_pipeline::SourceInfo,
    s: &DevelopSettings,
    req: &RenderRequest,
) -> Rgba8 {
    if s.atmosphere.renders()
        && let Some(r) = lightcraft_gpu::render(sorgente, info, s, req, None)
    {
        return r.image;
    }
    lightcraft_pipeline::render_cached(sorgente, info, s, req, &StageCache::default()).image
}

/// Develops `req` on the CPU whatever the device: what the GPU is checked against.
#[must_use]
pub fn sulla_cpu(foto: &Foto, s: &DevelopSettings, req: &RenderRequest) -> Rgba8 {
    let cache = StageCache::default();
    lightcraft_pipeline::render_cached(&foto.quadro(s), &foto.info, s, req, &cache).image
}

/// Mired per step of the relative temperature (LightCraft's scale for rendered files).
const MIRED_RELATIVI: f64 = 0.8;

/// Sets control `id` to `valore` as the panel shows it, the way LightCraft's own sliders do:
/// moving the white balance leaves "as shot" for a custom white balance; on rendered files the
/// temperature is the relative −100…+100 value.
pub fn imposta(s: &mut DevelopSettings, foto: &Foto, id: &str, valore: f64) -> bool {
    let info = &foto.info;
    if id == "wb.temp" || id == "wb.tint" {
        lightcraft_pipeline::local::normalize_wb(s, info);
        if s.wb.mode == WbMode::AsShot {
            let (t, k) = if foto.bianco_in_kelvin() {
                lightcraft_pipeline::local::effective_wb(info, s)
            } else {
                (6500.0, 0.0)
            };
            s.wb.temp = t;
            s.wb.tint = k;
        }
        s.wb.mode = WbMode::Custom;
        if id == "wb.temp" && !foto.bianco_in_kelvin() {
            let k = 1e6 / (1e6 / 6500.0 - valore.clamp(-100.0, 100.0) * MIRED_RELATIVI);
            return controls::set(s, id, k);
        }
        if id == "wb.tint" && !foto.bianco_in_kelvin() {
            return controls::set(s, id, valore.clamp(-100.0, 100.0));
        }
    }
    match id {
        "fuoco.misura" => {
            automatico::imposta_misura(s, valore);
            return true;
        }
        // Blurring is having some of it.
        "lensBlur.amount" => s.lens_blur.enabled = valore > 0.0,
        _ => {}
    }
    if let Some(fatto) = livelli::imposta(s, id, valore) {
        return fatto;
    }
    controls::set(s, id, valore)
}

/// The value control `id` shows for `s`: the white balance in effect (as shot shows the
/// camera's), on the scale [`Foto::bianco_in_kelvin`] says.
#[must_use]
pub fn valore(s: &DevelopSettings, foto: &Foto, id: &str) -> Option<f64> {
    if id == "wb.temp" || id == "wb.tint" {
        let (t, k) = if foto.bianco_in_kelvin() {
            lightcraft_pipeline::local::effective_wb(&foto.info, s)
        } else if s.wb.mode == WbMode::AsShot {
            (6500.0, 0.0)
        } else {
            (s.wb.temp, s.wb.tint)
        };
        return Some(match (id, foto.bianco_in_kelvin()) {
            ("wb.temp", true) => t,
            ("wb.temp", false) => ((1e6 / 6500.0 - 1e6 / t) / MIRED_RELATIVI).clamp(-100.0, 100.0),
            (_, true) => k,
            _ => k.clamp(-100.0, 100.0),
        });
    }
    if id == "fuoco.misura" {
        return Some(automatico::misura(s));
    }
    if let Some(v) = livelli::valore(s, id) {
        return Some(v);
    }
    controls::get(s, id)
}

/// The range, default and step of control `id` as the panel shows it for `foto`.
#[must_use]
pub fn specifica(foto: &Foto, id: &str) -> Option<controls::ControlSpec> {
    if id == automatico::FUOCO_MISURA.id {
        return Some(automatico::FUOCO_MISURA);
    }
    if let Some(c) = livelli::specifica(id) {
        return Some(c);
    }
    let spec = *controls::find(id)?;
    Some(match id {
        "wb.temp" if foto.bianco_in_kelvin() => controls::ControlSpec {
            default: lightcraft_pipeline::local::effective_wb(
                &foto.info,
                &DevelopSettings::default(),
            )
            .0,
            ..spec
        },
        "wb.temp" | "wb.tint" if !foto.bianco_in_kelvin() => controls::ControlSpec {
            min: -100.0,
            max: 100.0,
            default: 0.0,
            step: 1.0,
            decimals: 0,
            ..spec
        },
        "wb.tint" => controls::ControlSpec {
            default: lightcraft_pipeline::local::effective_wb(
                &foto.info,
                &DevelopSettings::default(),
            )
            .1,
            ..spec
        },
        _ => spec,
    })
}

/// Turns an on/off option on or off (`optics.lensProfile`, `optics.removeCa`,
/// `treatment.bw`). `false` for unknown ids.
pub fn imposta_opzione(s: &mut DevelopSettings, id: &str, attiva: bool) -> bool {
    match id {
        "optics.lensProfile" => s.optics.lens_profile = attiva,
        "optics.removeCa" => s.optics.remove_ca = attiva,
        "geometry.constrain" => s.geometry.constrain_crop = attiva,
        "hdr.enabled" => s.hdr.enabled = attiva,
        "treatment.bw" => {
            s.treatment = if attiva {
                develop::Treatment::Bw
            } else {
                develop::Treatment::Color
            };
        }
        _ => return false,
    }
    true
}

/// Whether an on/off option is on.
#[must_use]
pub fn opzione(s: &DevelopSettings, id: &str) -> bool {
    match id {
        "optics.lensProfile" => s.optics.lens_profile,
        "optics.removeCa" => s.optics.remove_ca,
        "treatment.bw" => s.treatment == develop::Treatment::Bw,
        "geometry.constrain" => s.geometry.constrain_crop,
        "hdr.enabled" => s.hdr.enabled,
        _ => false,
    }
}
