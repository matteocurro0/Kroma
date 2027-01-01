//! Noise taken out of the RAW itself, before its colours are worked out: the photo's noise is
//! measured and its mosaic cleaned block by block (LightCraft's own block-matching filter, on
//! the GPU when it does it right and faster). The cleaned picture is kept in a cache folder,
//! made once per photo; how much of it is used is an ordinary setting (`enhance.denoise`).
//!
//! What has no Bayer mosaic (a JPEG, a Fujifilm RAW) is cleaned by a network of its own
//! ([`crate::grana`]) once its colours are there. When it takes long, the part being looked at is
//! done first, and shown while the rest follows.

use crate::{DevelopSettings, Foto};
use lightcraft_denoise_core::builtin::{self, Builtin};
use lightcraft_denoise_core::manifest::Gain;
use lightcraft_denoise_core::run::{Control, Params, TileRunner, denoise_bayer};
use lightcraft_denoise_core::{Error, bayer::Layout, product};
use lightcraft_engine::media::DenoiseSpec;
use lightcraft_gpu::bm3d::{Bm3dGpu, BuiltinRunner};
use lightcraft_raster::Rgb32f;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// Samples at or above this (white = 1) are clipped: they stay as the camera recorded them.
const PIENO: f32 = 0.99;
/// The cached pictures take at most this much of the disk.
const SPAZIO: u64 = if cfg!(target_os = "android") {
    1 << 30
} else {
    6 << 30
};
/// The GPU that takes longer than this to get ready is left alone.
const ATTESA: Duration = Duration::from_secs(20);

static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// Where the cleaned pictures are kept. Only the first call counts.
pub fn cartella(dir: PathBuf) {
    let _ = CARTELLA.set(dir);
}

/// How a cleaning is going.
#[derive(Debug, Default)]
pub struct Avanzamento {
    fatti: AtomicUsize,
    tutti: AtomicUsize,
    basta: AtomicBool,
    /// When the whole photo was begun.
    inizio: Mutex<Option<Instant>>,
    /// What is being looked at, in parts of the photo's sides: done first.
    guardata: Mutex<Option<(f64, f64)>>,
    /// That part can be seen.
    parte: AtomicBool,
}

impl Avanzamento {
    /// From 0 to 1.
    #[must_use]
    pub fn quanto(&self) -> f32 {
        let t = self.tutti.load(Ordering::Relaxed);
        if t == 0 {
            return 0.0;
        }
        self.fatti.load(Ordering::Relaxed) as f32 / t as f32
    }

    /// For a photo of which `x`, `y` is being looked at, in parts of its sides.
    #[must_use]
    pub fn da(x: f64, y: f64) -> Self {
        Self {
            guardata: Mutex::new(Some((x, y))),
            ..Self::default()
        }
    }

    /// Whether the part being looked at is ready, and the rest is not.
    #[must_use]
    pub fn parte(&self) -> bool {
        self.parte.load(Ordering::Relaxed)
    }

    /// How long the rest will take, once it can be told.
    #[must_use]
    pub fn manca(&self) -> Option<Duration> {
        let da = (*prendi(&self.inizio))?.elapsed();
        let q = self.quanto();
        (q > 0.0 && da > Duration::from_secs(2)).then(|| da.mul_f32((1.0 - q) / q))
    }

    fn segna(&self, fatti: usize, tutti: usize) {
        prendi(&self.inizio).get_or_insert_with(Instant::now);
        self.tutti.store(tutti, Ordering::Relaxed);
        self.fatti.store(fatti, Ordering::Relaxed);
    }

    /// Asks it to stop.
    pub fn ferma(&self) {
        self.basta.store(true, Ordering::Relaxed);
    }
}

fn prendi<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Why a photo was not cleaned.
#[derive(Debug, PartialEq, Eq)]
pub enum Errore {
    /// Its colours do not come from a Bayer mosaic (then [`per`] says what cleans it), or it is
    /// a RAW made smaller for a phone.
    NonAdatta,
    /// The neural network was asked for, and there is no graphics card that runs it.
    SenzaScheda,
    /// Stopped by the user.
    Fermata,
    /// The disk, or the file.
    Altro(String),
}

impl std::fmt::Display for Errore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonAdatta => f.write_str("not a RAW with a Bayer mosaic"),
            Self::SenzaScheda => f.write_str("no graphics card for the network"),
            Self::Fermata => f.write_str("stopped"),
            Self::Altro(e) => f.write_str(e),
        }
    }
}

impl From<Error> for Errore {
    fn from(e: Error) -> Self {
        match e {
            Error::Cancelled => Self::Fermata,
            e => Self::Altro(e.to_string()),
        }
    }
}

/// How much of the cleaned picture `s` asks for, 0 to 1.
#[must_use]
pub fn quanto(s: &DevelopSettings) -> f32 {
    if s.enhance.denoise_enabled() {
        (s.enhance.denoise / 100.0).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// What cleans a photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metodo {
    /// The built-in filter.
    Filtro,
    /// The neural network ([`crate::reti`]).
    Rete,
    /// The same network, which works out the colours and the finest detail too.
    Dettagli,
    /// The network for what has no Bayer mosaic ([`crate::grana`]).
    Foto,
}

impl Metodo {
    /// How the settings name it: the built-in filter has no name.
    fn nome(self) -> Option<&'static str> {
        match self {
            Self::Filtro => None,
            Self::Rete => Some(crate::reti::RUMORE),
            Self::Dettagli => Some(crate::reti::DETTAGLI),
            Self::Foto => Some("scunet-real"),
        }
    }
}

/// What `s` asks to be cleaned by, even if it was not downloaded.
#[must_use]
pub fn voluto(s: &DevelopSettings) -> Metodo {
    let id = s.enhance.denoise_model.as_ref().map(|m| m.id.as_str());
    [Metodo::Rete, Metodo::Dettagli]
        .into_iter()
        .find(|m| m.nome() == id)
        .unwrap_or(Metodo::Filtro)
}

/// Asks for `metodo` in `s`.
pub fn scegli(s: &mut DevelopSettings, metodo: Metodo) {
    s.enhance.denoise_model = metodo.nome().map(|id| lightcraft_develop::DenoiseModelPin {
        id: id.into(),
        version: crate::reti::RUMORE_VERSIONE.into(),
        sha256: None,
    });
}

/// What the engine reads that is not a RAW.
const NON_RAW: [&str; 10] = [
    "jpg", "jpeg", "png", "tif", "tiff", "heic", "heif", "avif", "jxl", "webp",
];

/// The RAWs found without a Bayer mosaic.
static ALTRI: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// What cleans `foto` with `s`: what is asked for, if it has a Bayer mosaic. Of a RAW it is known
/// once it was tried.
#[must_use]
pub fn per(foto: &Path, s: &DevelopSettings) -> Metodo {
    let vero = &*crate::copie::vero(foto);
    let est = vero
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if NON_RAW.contains(&&*est)
        || prendi(&ALTRI).contains(vero)
        || dove(foto, Metodo::Foto, s).is_some_and(|d| product::is_current(&d.product, &d.key))
    {
        Metodo::Foto
    } else {
        metodo(s)
    }
}

/// What cleans a RAW with a Bayer mosaic with `s`: the network only once it was downloaded.
fn metodo(s: &DevelopSettings) -> Metodo {
    if crate::reti::rumore_pronta() {
        voluto(s)
    } else {
        Metodo::Filtro
    }
}

/// The file of `foto`'s cleaned picture and what it must say: another version of the photo, or
/// of the filter, makes another.
fn dove(foto: &Path, metodo: Metodo, s: &DevelopSettings) -> Option<DenoiseSpec> {
    let dir = CARTELLA.get()?;
    // A virtual copy has the same pixels, cleaned once.
    let foto = &*crate::copie::vero(foto);
    let m = std::fs::metadata(foto).ok()?;
    let mut h = std::hash::DefaultHasher::new();
    (foto, m.len(), m.modified().ok()).hash(&mut h);
    (builtin::VERSION, product::ALGORITHM).hash(&mut h);
    if let Some(nome) = metodo.nome() {
        (nome, crate::reti::RUMORE_VERSIONE).hash(&mut h);
    }
    if metodo == Metodo::Foto {
        // Cleaned after its colours, which are the profile's.
        crate::profilo_di(s).hash(&mut h);
    }
    let key = format!("{:016x}", h.finish());
    Some(DenoiseSpec {
        product: dir.join(format!("{key}.lcdn")),
        key,
        make: None,
    })
}

/// The same for the part that is done first.
fn prima_parte(d: &DenoiseSpec) -> DenoiseSpec {
    DenoiseSpec {
        product: d.product.with_extension("parte"),
        key: format!("{}-parte", d.key),
        make: None,
    }
}

/// What there is of `foto` cleaned as `s` asks: the whole, or the part that is done first.
pub(crate) fn fatta(foto: &Path, s: &DevelopSettings) -> Option<Fatta> {
    if quanto(s) <= 0.0 {
        return None;
    }
    let metodo = per(foto, s);
    let tutta = dove(foto, metodo, s)?;
    let parte = prima_parte(&tutta);
    [(tutta, false), (parte, true)]
        .into_iter()
        .find(|(d, _)| product::is_current(&d.product, &d.key))
        .map(|(file, parte)| Fatta {
            file,
            metodo,
            parte,
        })
}

/// See [`fatta`].
pub(crate) struct Fatta {
    pub(crate) file: DenoiseSpec,
    pub(crate) metodo: Metodo,
    pub(crate) parte: bool,
}

impl Fatta {
    /// What cleaned it and how much there is of it, for a [`Pulita`].
    pub(crate) fn pulita(&self, quadro: Rgb32f) -> Arc<Pulita> {
        Arc::new(Pulita {
            metodo: self.metodo,
            parte: self.parte,
            quadro: Arc::new(quadro),
            mista: Mutex::default(),
        })
    }

    /// The cleaned picture as large as `come`, when it was cleaned after its colours.
    pub(crate) fn leggi(&self, come: &Rgb32f) -> Option<Rgb32f> {
        let i = product::read(&self.file.product, &self.file.key, 1).ok()?;
        Some(lightcraft_raster::resample::resize(
            &i,
            come.width,
            come.height,
            lightcraft_raster::resample::Filter::Box,
        ))
    }
}

/// How much there is of `foto` cleaned as `s` asks: 0 nothing, 1 the part done first, 2 all of it.
/// A photo that was read has to be read again when it changes.
#[must_use]
pub fn a_che_punto(foto: &Path, s: &DevelopSettings) -> u8 {
    fatta(foto, s).map_or(0, |f| if f.parte { 1 } else { 2 })
}

/// Whether the network `metodo` may ask for is on this device, and how many MB it is.
#[must_use]
pub fn rete(metodo: Metodo) -> (bool, u32) {
    match metodo {
        Metodo::Foto => (crate::grana::pronta(), 72),
        _ => (crate::reti::rumore_pronta(), 131),
    }
}

/// Downloads that network. Slow: call it on a worker.
///
/// # Errors
/// Why it could not.
pub fn scarica_rete(
    metodo: Metodo,
    ferma: &AtomicBool,
    avanza: &mut dyn FnMut(f32),
) -> Result<(), String> {
    // This device's window and another device may want the same one.
    static UNA: Mutex<()> = Mutex::new(());
    let _una = prendi(&UNA);
    if rete(metodo).0 || ferma.load(Ordering::Relaxed) {
        return Ok(());
    }
    match metodo {
        Metodo::Foto => crate::grana::scarica(ferma, avanza),
        _ => crate::reti::scarica_rumore(ferma, avanza),
    }
}

/// Whether `foto` is cleaned already as `s` asks.
#[must_use]
pub fn pronta(foto: &Path, s: &DevelopSettings) -> bool {
    dove(foto, per(foto, s), s).is_some_and(|d| product::is_current(&d.product, &d.key))
}

/// Cleaned in less than this, the photo is not shown in part.
const LUNGA: Duration = Duration::from_secs(12);

/// Makes `foto`'s cleaned picture as `s` asks, unless it is there. It takes a while: call it on
/// a worker.
pub fn fai(foto: &Path, s: &DevelopSettings, a: &Avanzamento) -> Result<(), Errore> {
    static UNA: Mutex<()> = Mutex::new(());
    let altro = |e: &dyn std::fmt::Display| Errore::Altro(e.to_string());
    let _una = prendi(&UNA);
    let metodo = per(foto, s);
    let d = dove(foto, metodo, s).ok_or_else(|| altro(&"no folder for the cleaned pictures"))?;
    if product::is_current(&d.product, &d.key) {
        return Ok(());
    }
    let parte = prima_parte(&d);
    let scrivi = |d: &DenoiseSpec, i: &Rgb32f| {
        if let Some(dir) = d.product.parent() {
            std::fs::create_dir_all(dir).map_err(|e| altro(&e))?;
            sfoltisci(dir, SPAZIO);
        }
        product::write(&d.product, i, &d.key).map_err(|e| altro(&e))
    };
    // Shown only if the rest takes long: what it says to do with the part done in `t`, which is
    // one of `n`.
    let mostra = |i: &Rgb32f, t: Duration, n: usize| {
        if t * n as u32 > LUNGA && scrivi(&parte, i).is_ok() {
            a.parte.store(true, Ordering::Relaxed);
        }
    };
    let bytes = crate::copie::byte(foto).map_err(|e| altro(&e))?;
    let r = if metodo == Metodo::Foto {
        colori(foto, &bytes, s, a, &mostra)
    } else {
        mosaico(&bytes, metodo, a, &mostra).inspect_err(|e| {
            if *e == Errore::NonAdatta && lightcraft_raw::probe(&bytes).is_some() {
                prendi(&ALTRI).insert(crate::copie::vero(foto).into_owned());
            }
        })
    };
    let r = r.and_then(|i| scrivi(&d, &i));
    a.parte.store(false, Ordering::Relaxed);
    let _ = std::fs::remove_file(&parte.product);
    r
}

/// What is told a part done first: the photo with it, how long it took, how many of it make the
/// photo.
type Mostra<'a> = &'a dyn Fn(&Rgb32f, Duration, usize);

/// `n` out of `tutto`, around `centro` (a part of it).
fn intorno(centro: f64, n: usize, tutto: usize) -> (usize, usize) {
    let n = n.min(tutto);
    let da = (centro.clamp(0.0, 1.0) * tutto as f64) as usize;
    (da.saturating_sub(n / 2).min(tutto - n), n)
}

/// Cleans a photo that has its colours already.
fn colori(
    foto: &Path,
    bytes: &[u8],
    s: &DevelopSettings,
    a: &Avanzamento,
    mostra: Mostra,
) -> Result<Rgb32f, Errore> {
    if crate::ridotta::e_ridotta(bytes) {
        return Err(Errore::NonAdatta);
    }
    if !crate::grana::pronta() {
        return Err(Errore::Altro("the network was not downloaded".into()));
    }
    let f = crate::carica_byte_con(foto, bytes, usize::MAX, &s.profile.id, None)
        .map_err(|e| Errore::Altro(e.to_string()))?;
    let img = &f.sorgente;
    let scala = if f.info.raw {
        crate::grana::scala(img)
    } else {
        1.0
    };
    let va = |_: usize, _: usize| !a.basta.load(Ordering::Relaxed);
    let guasta = |e: String| {
        eprintln!("the network does not run here: {e}");
        Errore::Altro(e)
    };
    if let Some((x, y)) = *prendi(&a.guardata) {
        let ((x, w), (y, h)) = (intorno(x, 672, img.width), intorno(y, 672, img.height));
        let t = Instant::now();
        let parte = crate::grana::pulisci(img, Some((x, y, w, h)), scala, &va).map_err(guasta)?;
        let n = (img.width * img.height).div_ceil(w * h);
        mostra(&parte.ok_or(Errore::Fermata)?, t.elapsed(), n);
    }
    crate::grana::pulisci(img, None, scala, &|fatti, tutti| {
        a.segna(fatti, tutti);
        va(0, 0)
    })
    .map_err(guasta)?
    .ok_or(Errore::Fermata)
}

/// Cleans a RAW before its colours are worked out.
fn mosaico(
    bytes: &[u8],
    metodo: Metodo,
    a: &Avanzamento,
    mostra: Mostra,
) -> Result<Rgb32f, Errore> {
    let altro = |e: &dyn std::fmt::Display| Errore::Altro(e.to_string());
    if lightcraft_raw::probe(bytes).is_none() {
        return Err(Errore::NonAdatta);
    }
    let (mosaico, ritaglio, verso) = {
        let raw = match lightcraft_raw::decode(bytes) {
            Ok(r) => r,
            Err(lightcraft_raw::RawError::Unsupported(_)) => return Err(Errore::NonAdatta),
            Err(e) => return Err(altro(&e)),
        };
        if raw.cpp != 1 || !raw.cfa.as_ref().is_some_and(lightcraft_raw::Cfa::is_bayer) {
            return Err(Errore::NonAdatta);
        }
        let m = raw.normalized().map_err(|e| altro(&e))?;
        let c = raw.develop_crop(m.width, m.height);
        (m, c, raw.orientation)
    };
    let disposizione = mosaico
        .cfa
        .as_ref()
        .and_then(|c| {
            Layout::from_cell([
                c.color_at(0, 0),
                c.color_at(1, 0),
                c.color_at(0, 1),
                c.color_at(1, 1),
            ])
        })
        .ok_or(Errore::NonAdatta)?;
    if a.basta.load(Ordering::Relaxed) {
        return Err(Errore::Fermata);
    }
    let filtro = builtin::measure_noise(&mosaico.data, mosaico.width, mosaico.height)
        .map_or_else(Builtin::default, Builtin::with_noise);
    // Half the processor: the window keeps the rest.
    let insieme = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let mut p = Params {
        tile: builtin::TILE as usize,
        overlap: builtin::OVERLAP as usize,
        gain: Gain::None,
        clip: Some(PIENO),
        parallel: insieme,
    };
    let motore: Box<dyn TileRunner> = match metodo {
        Metodo::Foto => return Err(Errore::NonAdatta),
        Metodo::Filtro => Box::new(Doppio {
            scheda: scheda(insieme).and_then(|g| BuiltinRunner::new(g, filtro).ok()),
            filtro,
            guasti: AtomicUsize::new(0),
        }),
        Metodo::Rete => {
            p.tile = crate::reti::TASSELLO;
            p.overlap = crate::reti::COMUNE;
            Box::new(crate::reti::Rumore::nuova(filtro).map_err(|e| {
                eprintln!("the network does not run here: {e}");
                Errore::SenzaScheda
            })?)
        }
        Metodo::Dettagli => {
            p.tile = crate::reti::TASSELLO_DETTAGLI;
            p.overlap = crate::reti::COMUNE_DETTAGLI;
            let (cfa, w) = (mosaico.cfa.as_ref(), mosaico.width);
            let colore = |i: usize| cfa.map_or(1, |c| usize::from(c.color_at(i % w, i / w)).min(2));
            let r = crate::reti::Dettagli::nuova(filtro, &mosaico.data, &colore);
            Box::new(r.map_err(|e| {
                eprintln!("the network does not run here: {e}");
                Errore::SenzaScheda
            })?)
        }
    };
    let (w, h) = (mosaico.width, mosaico.height);
    let zitto = Control {
        cancel: Some(&a.basta),
        progress: None,
    };
    if metodo != Metodo::Filtro
        && let Some((x, y)) = *prendi(&a.guardata)
    {
        // Where that is on the sensor.
        let (x, y) = verso.inverse().map(x, y, 1.0, 1.0);
        let x = (ritaglio.x as f64 + x * ritaglio.width as f64) / w as f64;
        let y = (ritaglio.y as f64 + y * ritaglio.height as f64) / h as f64;
        // Two tiles a side; whole cells of the mosaic.
        let lato = 2 * (2 * p.tile - p.overlap);
        let ((x, pw), (y, ph)) = (intorno(x, lato, w), intorno(y, lato, h));
        let (x, y) = (x & !1, y & !1);
        let righe = (y..y + ph).flat_map(|r| &mosaico.data[r * w + x..][..pw]);
        let pezzo: Vec<f32> = righe.copied().collect();
        let t = Instant::now();
        let pulito = denoise_bayer(&pezzo, pw, ph, disposizione, &*motore, &p, &zitto)?;
        let t = t.elapsed();
        // The rest as it is, its colours worked out the same way.
        let q = Params {
            tile: builtin::TILE as usize,
            overlap: builtin::OVERLAP as usize,
            ..p
        };
        let n = (w * h).div_ceil(pw * ph);
        if t * n as u32 > LUNGA {
            let mut tutto = denoise_bayer(
                &mosaico.data,
                w,
                h,
                disposizione,
                &Comera(filtro),
                &q,
                &zitto,
            )?;
            for r in 0..ph {
                tutto.data[(y + r) * w + x..][..pw].copy_from_slice(&pulito.data[r * pw..][..pw]);
            }
            mostra(&tutto, t, n);
        }
    }
    let progresso = |fatti: usize, tutti: usize| a.segna(fatti, tutti);
    let c = Control {
        cancel: Some(&a.basta),
        progress: Some(&progresso),
    };
    Ok(denoise_bayer(
        &mosaico.data,
        w,
        h,
        disposizione,
        &*motore,
        &p,
        &c,
    )?)
}

/// Works out the colours and leaves the noise.
struct Comera(Builtin);

impl TileRunner for Comera {
    fn run(&self, input: &[f32]) -> Result<Vec<f32>, Error> {
        self.0.run_with(input, &|piani, _, _| Ok(piani.to_vec()))
    }
}

/// Cleans `foto` when `s` asks for it and it was not done: an export waits for it. A photo that
/// cannot be cleaned stays as it is.
pub fn assicura(foto: &Path, s: &DevelopSettings) -> Result<(), Errore> {
    assicura_con(foto, s, &Avanzamento::default())
}

/// [`assicura`], telling `a` how it goes.
pub fn assicura_con(foto: &Path, s: &DevelopSettings, a: &Avanzamento) -> Result<(), Errore> {
    if quanto(s) <= 0.0 {
        return Ok(());
    }
    let prima = per(foto, s);
    let mut r = fai(foto, s, a);
    if r == Err(Errore::NonAdatta) && per(foto, s) != prima {
        // Now it is known what it takes.
        r = fai(foto, s, a);
    }
    match r {
        Err(Errore::NonAdatta) => Ok(()),
        // Without the network it stays as it is, as the window says.
        Err(_) if per(foto, s) == Metodo::Foto && !crate::grana::pronta() => Ok(()),
        Err(Errore::SenzaScheda) => {
            let mut s = s.clone();
            scegli(&mut s, Metodo::Filtro);
            fai(foto, &s, a)
        }
        r => r,
    }
}

/// Throws the oldest cleaned pictures away until less than `spazio` is taken.
fn sfoltisci(dir: &Path, spazio: u64) {
    let Ok(dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut v: Vec<_> = dir
        .flatten()
        .filter(|d| d.path().extension().is_some_and(|e| e == "lcdn"))
        .filter_map(|d| {
            let m = d.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), d.path()))
        })
        .collect();
    v.sort();
    let mut presi: u64 = v.iter().map(|x| x.1).sum();
    for (_, n, p) in v {
        if presi <= spazio {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            presi -= n;
        }
    }
}

/// Runs the tiles on the GPU, and on the processor those it gets wrong.
struct Doppio {
    scheda: Option<BuiltinRunner>,
    filtro: Builtin,
    guasti: AtomicUsize,
}

impl TileRunner for Doppio {
    fn run(&self, input: &[f32]) -> Result<Vec<f32>, Error> {
        if let Some(g) = &self.scheda
            && self.guasti.load(Ordering::Relaxed) < 3
        {
            match g.run(input) {
                Ok(v) if v.iter().all(|x| x.is_finite()) => return Ok(v),
                _ => self.guasti.fetch_add(1, Ordering::Relaxed),
            };
        }
        self.filtro.run(input)
    }
}

/// The GPU, if it gives the processor's answer in less time than `insieme` threads. Tried once.
fn scheda(insieme: usize) -> Option<Arc<Bm3dGpu>> {
    static SCHEDA: OnceLock<Option<Arc<Bm3dGpu>>> = OnceLock::new();
    SCHEDA
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("kroma-pulito".into())
                .spawn(move || {
                    let _ = tx.send(prova_scheda(insieme));
                })
                .ok()?;
            rx.recv_timeout(ATTESA).ok().flatten()
        })
        .clone()
}

/// Noise of the tile the GPU is tried on.
const PROVA: (f32, f32) = (0.01, 0.001);

fn prova_scheda(insieme: usize) -> Option<Arc<Bm3dGpu>> {
    let lato = builtin::TILE as usize;
    let filtro = Builtin::with_noise(PROVA);
    let g = Arc::new(Bm3dGpu::new(&filtro.bm3d_params()?, lato).ok()?);
    let r = BuiltinRunner::new(g.clone(), filtro).ok()?;
    let tassello = tassello(lato);
    let a = r.agreement(&tassello).ok()?;
    // The first run also warms it up: the second one is timed.
    let _ = r.run(&tassello).ok()?;
    let t = Instant::now();
    let v = r.run(&tassello).ok()?;
    let scheda = t.elapsed();
    let t = Instant::now();
    let _ = filtro.run(&tassello).ok()?;
    let processore = t.elapsed() / insieme.max(1) as u32;
    let giusta = a.worst <= 0.3 && a.mean <= 1e-3 && v.iter().all(|x| x.is_finite());
    (giusta && scheda < processore).then_some(g)
}

/// Ramps, edges, texture and noise, the same every time.
fn tassello(lato: usize) -> Vec<f32> {
    let mut stato = 0x2545_f491_4f6c_dd1d_u64;
    let mut caso = move || {
        stato = stato
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((stato >> 40) as f32 + 0.5) / (1_u64 << 24) as f32
    };
    let mut v = Vec::with_capacity(4 * lato * lato);
    for piano in 0..4 {
        for i in 0..lato * lato {
            let (x, y) = ((i % lato) as f32, (i / lato) as f32);
            let gradino = if (i % lato / 37 + i / lato / 29).is_multiple_of(2) {
                0.25
            } else {
                0.0
            };
            let trama = 0.05 * ((x + 4.0 * piano as f32) * 0.7).sin();
            let s = 0.1 + (0.4 * x + 0.1 * y) / lato as f32 + gradino + trama;
            let s = s.clamp(0.02, 0.95);
            let g = (-2.0 * caso().ln()).sqrt() * (std::f32::consts::TAU * caso()).cos();
            v.push((s + g * (PROVA.0 * s + PROVA.1).sqrt()).max(0.0));
        }
    }
    v
}

/// The photo cleaned, beside the photo as it is.
pub struct Pulita {
    pub(crate) quadro: Arc<Rgb32f>,
    /// What cleaned it.
    pub metodo: Metodo,
    /// Only what was being looked at is cleaned, for now.
    pub parte: bool,
    /// The last mix made, and of how much (thousandths): the stages after it are kept while it
    /// does not change.
    mista: Mutex<Option<(u32, Arc<Rgb32f>)>>,
}

impl Foto {
    /// The picture to develop with `s`: as it is, cleaned, or a mix; without
    /// what was erased.
    #[must_use]
    pub fn quadro(&self, s: &DevelopSettings) -> Arc<Rgb32f> {
        let i = crate::cancella::senza(&self.percorso, self.pulito(s), &s.erase);
        let i = crate::cielo::nuovo(&self.percorso, i, s);
        crate::livelli::sopra(self, i, s)
    }

    fn pulito(&self, s: &DevelopSettings) -> Arc<Rgb32f> {
        let q = quanto(s);
        let stessa = |p: &&Arc<Pulita>| {
            q > 0.0
                && (p.quadro.width, p.quadro.height) == (self.sorgente.width, self.sorgente.height)
        };
        let Some(p) = self.pulita.as_ref().filter(stessa) else {
            return self.sorgente.clone();
        };
        if q >= 1.0 {
            return p.quadro.clone();
        }
        let millesimi = (q * 1000.0).round() as u32;
        let mut m = p
            .mista
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((t, i)) = m.as_ref()
            && *t == millesimi
        {
            return i.clone();
        }
        let mut i = (*self.sorgente).clone();
        if !product::blend(&mut i, &p.quadro, q) {
            return self.sorgente.clone();
        }
        let i = Arc::new(i);
        *m = Some((millesimi, i.clone()));
        i
    }

    /// Whether it has to be read again for `s`: the cleaned picture is there, and is not in it.
    #[must_use]
    pub fn da_pulire(&self, s: &DevelopSettings) -> bool {
        fatta(&self.percorso, s).is_some_and(|f| {
            self.pulita
                .as_ref()
                .is_none_or(|p| p.metodo != f.metodo || (p.parte && !f.parte))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much neighbours differ in the flattest parts of the picture: its noise.
    fn rumore(i: &Rgb32f) -> f32 {
        let mut v: Vec<f32> = Vec::new();
        for by in (0..i.height - 16).step_by(16) {
            for bx in (0..i.width - 16).step_by(16) {
                let mut n = 0.0;
                for y in by..by + 15 {
                    for x in bx..bx + 15 {
                        let g = |x: usize, y: usize| i.data[y * i.width + x][1];
                        let d = g(x, y) - g(x + 1, y) - g(x, y + 1) + g(x + 1, y + 1);
                        n += d * d;
                    }
                }
                v.push((n / 225.0).sqrt());
            }
        }
        v.sort_by(f32::total_cmp);
        v[v.len() / 5]
    }

    #[test]
    fn a_part_stays_inside() {
        assert_eq!(intorno(0.0, 10, 100), (0, 10));
        assert_eq!(intorno(1.0, 10, 100), (90, 10));
        assert_eq!(intorno(0.5, 200, 100), (0, 100));
    }

    /// The photo of `KROMA_INTERA`, all of it, cleaned by `KROMA_METODO`: to be looked at, and
    /// timed, in `KROMA_VEDI`.
    #[test]
    fn a_whole_photo_for_the_eye() {
        let (Some(foto), Some(v)) = (
            std::env::var_os("KROMA_INTERA"),
            std::env::var_os("KROMA_VEDI"),
        ) else {
            return;
        };
        let (foto, v) = (PathBuf::from(foto), PathBuf::from(v));
        cartella(v.join("puliti"));
        if let Some(d) = std::env::var_os("KROMA_RETI") {
            crate::reti::cartella(d.into());
        }
        crate::acceleratore::tests::pronto();
        let nome = std::env::var("KROMA_METODO").unwrap_or_default();
        let mut s = DevelopSettings::default();
        s.enhance.denoise = 100.0;
        for m in [Metodo::Rete, Metodo::Dettagli] {
            if m.nome() == Some(&nome) {
                scegli(&mut s, m);
            }
        }
        let t = Instant::now();
        let a = Avanzamento::da(0.5, 0.5);
        std::thread::scope(|f| {
            let fatto = f.spawn(|| {
                let prima = fai(&foto, &s, &a);
                if prima == Err(Errore::NonAdatta) {
                    eprintln!("MIS no Bayer mosaic, known in {:?}", t.elapsed());
                    return fai(&foto, &s, &a);
                }
                prima
            });
            let mut vista = false;
            while !fatto.is_finished() {
                if a.parte() && !vista {
                    vista = true;
                    eprintln!("MIS the part looked at after {:?}", t.elapsed());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            fatto.join().expect("no panic").expect("cleans");
        });
        eprintln!("MIS all of it in {:?} by {:?}", t.elapsed(), per(&foto, &s));
        let f = crate::carica_per(&foto, usize::MAX, &s).expect("opens");
        assert!(f.pulita.is_some());
        let (w, h) = (f.sorgente.width, f.sorgente.height);
        for (i, q) in [0.0, 100.0].into_iter().enumerate() {
            s.enhance.denoise = q;
            let quadro = f.quadro(&s);
            let salva = |n: &str, req: &crate::RenderRequest| {
                let i = crate::immagine(&quadro, &f.info, &s, req);
                let px: Vec<u8> = i.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
                let o = std::fs::File::create(v.join(n)).expect("file");
                let mut e = png::Encoder::new(o, i.width as u32, i.height as u32);
                e.set_color(png::ColorType::Rgb);
                let mut e = e.write_header().expect("header");
                e.write_image_data(&px).expect("pixels");
            };
            salva(
                &format!("{nome}-{i}.png"),
                &crate::RenderRequest::fit(1600, 1600),
            );
            for (k, (x, y)) in [(0.5, 0.5), (0.25, 0.7)].into_iter().enumerate() {
                let mut req = crate::RenderRequest::exact(w, h);
                req.window = Some(lightcraft_pipeline::PixelWindow {
                    x: (w as f64 * x) as usize - 350,
                    y: (h as f64 * y) as usize - 350,
                    w: 700,
                    h: 700,
                });
                salva(&format!("{nome}-{i}-{k}.png"), &req);
            }
        }
    }

    #[test]
    fn a_raw_comes_out_cleaner() {
        let dir = std::env::temp_dir().join(format!("kroma-puliti-{}", std::process::id()));
        cartella(dir.clone());
        let jpeg = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/razzo.jpg");
        assert_eq!(
            per(&jpeg, &DevelopSettings::default()),
            Metodo::Foto,
            "a JPEG has a network of its own"
        );
        let Some(campioni) = std::env::var_os("KROMA_RAW_SAMPLES") else {
            return;
        };
        let raw = PathBuf::from(campioni).join("IMG_1813.CR2");
        let a = Avanzamento::default();
        let t = Instant::now();
        let mut s = DevelopSettings::default();
        s.enhance.denoise = 100.0;
        fai(&raw, &s, &a).expect("cleans");
        eprintln!("MIS made in {:.1} s", t.elapsed().as_secs_f32());
        assert!((a.quanto() - 1.0).abs() < 1e-6 && pronta(&raw, &s));
        let f = crate::carica_per(&raw, usize::MAX, &s).expect("opens");
        let (prima, dopo) = (rumore(&f.sorgente), rumore(&f.quadro(&s)));
        eprintln!("MIS noise {prima} to {dopo}");
        assert!(dopo < prima * 0.6, "{prima} to {dopo}");
        // The light is the same.
        let media = |i: &Rgb32f| i.data.iter().map(|p| f64::from(p[1])).sum::<f64>();
        let r = media(&f.quadro(&s)) / media(&f.sorgente);
        assert!((r - 1.0).abs() < 0.01, "light changed by {r}");
        s.enhance.denoise = 50.0;
        let mezza = rumore(&f.quadro(&s));
        assert!(dopo < mezza && mezza < prima);
        assert!(Arc::ptr_eq(&f.quadro(&s), &f.quadro(&s)), "made once");
        s.enhance.denoise = 0.0;
        assert!(Arc::ptr_eq(&f.quadro(&s), &f.sorgente));
        if let Some(v) = std::env::var_os("KROMA_VEDI") {
            for (nome, q) in [("rumore-0.png", 0.0), ("rumore-100.png", 100.0)] {
                s.enhance.denoise = q;
                let (w, h) = (f.sorgente.width, f.sorgente.height);
                let mut req = crate::RenderRequest::exact(w, h);
                req.window = Some(lightcraft_pipeline::PixelWindow {
                    x: w / 2 - 300,
                    y: h / 2 - 300,
                    w: 600,
                    h: 600,
                });
                let i = crate::immagine(&f.quadro(&s), &f.info, &s, &req);
                let o = std::fs::File::create(Path::new(&v).join(nome)).expect("file");
                let mut e = png::Encoder::new(o, i.width as u32, i.height as u32);
                e.set_color(png::ColorType::Rgba);
                let px: Vec<u8> = i.data.iter().flatten().copied().collect();
                let mut w = e.write_header().expect("header");
                w.write_image_data(&px).expect("pixels");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
