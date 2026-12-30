//! Pictures laid over the photo, each mixed with what is under it its own way: textures and light
//! painted here, or the user's own, with their transparency. Like another sky, they change the
//! photo before anything else is done to it, so the light and the colour given later are theirs too.

use crate::cielo::{caso, frattale, miniz};
use crate::controls::{ControlSpec, Section, Track};
use crate::{DevelopSettings, Foto, inquadratura::Inquadratura};
use lightcraft_geom::Point;
use lightcraft_pipeline::default_tone::rgb_tone;
use lightcraft_raster::Rgb32f;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

pub use lightcraft_develop::{Blend, Layer};

/// The pictures painted here, by name, and how each one mixes best.
pub const PRONTI: [(&str, Blend); 6] = [
    ("@luce", Blend::Screen),
    ("@bokeh", Blend::Screen),
    ("@neve", Blend::Screen),
    ("@pioggia", Blend::Screen),
    ("@graffi", Blend::Screen),
    ("@carta", Blend::Multiply),
];
/// How many layers a photo can have.
pub const QUANTI: usize = 8;
/// The ways to mix, in the order they are shown.
pub const FUSIONI: [Blend; 6] = [
    Blend::Normal,
    Blend::Screen,
    Blend::Multiply,
    Blend::Overlay,
    Blend::SoftLight,
    Blend::Add,
];

/// Long edge the user's pictures are kept at.
const LATO: usize = 3000;
const FIRMA: &[u8; 8] = b"KRLIVEL1";

static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// Where the user's pictures are kept.
pub fn cartella(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = CARTELLA.set(dir);
}

/// The user's pictures, the last one first.
#[must_use]
pub fn miei() -> Vec<String> {
    let mut v: Vec<_> = CARTELLA
        .get()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let quando = e.metadata().ok()?.modified().ok()?;
            n.ends_with(".livello").then_some((quando, n))
        })
        .collect();
    v.sort();
    v.into_iter().rev().map(|x| x.1).collect()
}

/// Colour times transparency, linear Rec.2020, and transparency.
type Px = [f32; 4];

/// A picture and its halves, each half the size of the one before.
struct Figura(Vec<Quadro>);

struct Quadro {
    w: usize,
    h: usize,
    px: Vec<Px>,
}

impl Figura {
    fn nuova(q: Quadro) -> Self {
        let mut v = vec![q];
        while let Some(q) = v.last().filter(|q| q.w.min(q.h) > 8) {
            let (w, h) = (q.w / 2, q.h / 2);
            let px = (0..w * h)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = (i % w * 2, i / w * 2);
                    std::array::from_fn(|c| {
                        (q.px[y * q.w + x][c]
                            + q.px[y * q.w + x + 1][c]
                            + q.px[(y + 1) * q.w + x][c]
                            + q.px[(y + 1) * q.w + x + 1][c])
                            / 4.0
                    })
                })
                .collect();
            v.push(Quadro { w, h, px });
        }
        Self(v)
    }

    fn misura(&self) -> (f64, f64) {
        (self.0[0].w as f64, self.0[0].h as f64)
    }
}

impl Quadro {
    /// What is at (`x`, `y`), in fractions; nothing outside.
    fn a(&self, x: f64, y: f64) -> Px {
        let (x, y) = (x * self.w as f64 - 0.5, y * self.h as f64 - 0.5);
        let (a, b) = (x.floor(), y.floor());
        let (u, v) = ((x - a) as f32, (y - b) as f32);
        let p = |dx: i64, dy: i64| -> Px {
            let (i, j) = (a as i64 + dx, b as i64 + dy);
            if i < 0 || j < 0 || i >= self.w as i64 || j >= self.h as i64 {
                return [0.0; 4];
            }
            self.px[j as usize * self.w + i as usize]
        };
        let (p, q, r, s) = (p(0, 0), p(1, 0), p(0, 1), p(1, 1));
        std::array::from_fn(|c| {
            (p[c] * (1.0 - u) + q[c] * u) * (1.0 - v) + (r[c] * (1.0 - u) + s[c] * u) * v
        })
    }
}

/// Keeps the picture `file` among the user's, and gives its name.
///
/// # Errors
/// Why it could not.
pub fn aggiungi(file: &Path) -> Result<String, String> {
    let dir = CARTELLA.get().ok_or("no folder")?;
    let b = crate::copie::byte(file).map_err(|e| e.to_string())?;
    let q = if lightcraft_raw::probe(&b).is_some() {
        let f = crate::carica_byte(file, &b, LATO).map_err(|e| e.to_string())?;
        opaca(&f.sorgente)
    } else {
        let lato = LATO as u32;
        let o = lightcraft_codecs::DecodeOptions::fit(lato, lato);
        let mut d = lightcraft_codecs::decode(&b, o).map_err(|e| e.to_string())?;
        // The colours of what is transparent are not lost: they are only not seen.
        let alfa = d.alpha.take();
        let gira = lightcraft_geom::Orientation::from_exif(d.orientation);
        let mut q = opaca(&d.into_working());
        if let Some(a) = alfa.filter(|a| a.data.len() == q.px.len()) {
            for (p, a) in q.px.iter_mut().zip(&a.data) {
                let a = a.clamp(0.0, 1.0);
                *p = [p[0] * a, p[1] * a, p[2] * a, a];
            }
        }
        dritta(q, gira)
    };
    let mut v = Vec::with_capacity(16 + q.px.len() * 8);
    v.extend(FIRMA);
    v.extend((q.w as u32).to_le_bytes());
    v.extend((q.h as u32).to_le_bytes());
    for c in q.px.iter().flatten() {
        v.extend(lightcraft_denoise_core::product::to_f16(*c).to_le_bytes());
    }
    let mut chi = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&v, &mut chi);
    let nome = format!("{:016x}.livello", std::hash::Hasher::finish(&chi));
    std::fs::write(dir.join(&nome), miniz(&v)).map_err(|e| e.to_string())?;
    Ok(nome)
}

fn opaca(i: &Rgb32f) -> Quadro {
    Quadro {
        w: i.width,
        h: i.height,
        px: i.data.iter().map(|p| [p[0], p[1], p[2], 1.0]).collect(),
    }
}

/// `q` the way up its file says.
fn dritta(q: Quadro, gira: lightcraft_geom::Orientation) -> Quadro {
    let (w, h) = if gira.swaps_axes() {
        (q.h, q.w)
    } else {
        (q.w, q.h)
    };
    let mut o = Quadro {
        w,
        h,
        px: vec![[0.0; 4]; w * h],
    };
    for (i, p) in q.px.iter().enumerate() {
        let (x, y) = gira.map(
            (i % q.w) as f64 + 0.5,
            (i / q.w) as f64 + 0.5,
            q.w as f64,
            q.h as f64,
        );
        o.px[(y as usize).min(h - 1) * w + (x as usize).min(w - 1)] = *p;
    }
    o
}

/// The file of the user's picture `nome`, there or not; `None` when it is not a name of one.
#[must_use]
pub fn file(nome: &str) -> Option<PathBuf> {
    let base = nome.strip_suffix(".livello")?;
    (base.len() == 16 && base.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| CARTELLA.get().map(|d| d.join(nome)))
        .flatten()
}

/// Takes one of the user's pictures away.
pub fn togli(nome: &str) {
    if let Some(d) = CARTELLA.get()
        && miei().iter().any(|m| m == nome)
    {
        let _ = std::fs::remove_file(d.join(nome));
    }
}

fn figura(nome: &str) -> Option<Arc<Figura>> {
    static VISTE: Mutex<Vec<(String, Arc<Figura>)>> = Mutex::new(Vec::new());
    let mut v = VISTE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = v.iter().position(|x| x.0 == nome) {
        let x = v.remove(i);
        let f = x.1.clone();
        v.push(x);
        return Some(f);
    }
    let f = Arc::new(Figura::nuova(
        match PRONTI.iter().position(|p| p.0 == nome) {
            Some(k) => dipingi(k, 1800, 1200),
            None => leggi(nome)?,
        },
    ));
    // Tens of megabytes each: those in use, and few more.
    if v.len() >= 4 {
        v.remove(0);
    }
    v.push((nome.to_owned(), f.clone()));
    Some(f)
}

fn leggi(nome: &str) -> Option<Quadro> {
    // The name comes from the photo's settings: it can only be one of the folder.
    if !miei().iter().any(|m| m == nome) {
        return None;
    }
    let v = std::fs::read(CARTELLA.get()?.join(nome)).ok()?;
    let r = v.strip_prefix(FIRMA)?;
    let n = |i: usize| Some(u32::from_le_bytes(r.get(i..i + 4)?.try_into().ok()?) as usize);
    let (w, h) = (n(0)?, n(4)?);
    if w == 0 || h == 0 || w.max(h) > LATO + 8 {
        return None;
    }
    let d = miniz_oxide::inflate::decompress_to_vec_with_limit(&r[8..], w * h * 8).ok()?;
    if d.len() != w * h * 8 {
        return None;
    }
    let (alti, bassi) = d.split_at(d.len() / 2);
    let m: Vec<f32> = alti
        .iter()
        .zip(bassi)
        .map(|(a, b)| lightcraft_denoise_core::product::from_f16(u16::from_le_bytes([*b, *a])))
        .collect();
    let px = m.as_chunks::<4>().0.to_vec();
    px.iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(Quadro { w, h, px })
}

/// A small picture of `nome`, whole, in sRGB with its transparency.
#[must_use]
pub fn anteprima(nome: &str, w: usize, h: usize) -> Option<Vec<[u8; 4]>> {
    let q = match PRONTI.iter().position(|p| p.0 == nome) {
        Some(k) => dipingi(k, w * 2, h * 2),
        None => leggi(nome)?,
    };
    let f = Figura::nuova(q);
    let (fw, fh) = f.misura();
    let k = (w as f64 / fw).min(h as f64 / fh);
    let q = livello(&f, k);
    Some(
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
                let p = q.a(
                    (x - w as f64 / 2.0) / (k * fw) + 0.5,
                    (y - h as f64 / 2.0) / (k * fh) + 0.5,
                );
                let a = p[3].max(1e-5);
                let c = crate::cancella::a_srgb([p[0] / a, p[1] / a, p[2] / a])
                    .map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8);
                [c[0], c[1], c[2], (p[3].clamp(0.0, 1.0) * 255.0) as u8]
            })
            .collect(),
    )
}

/// The one of its halves to look at when a pixel of it covers `scala` of the photo's.
fn livello(f: &Figura, scala: f64) -> &Quadro {
    let i = (1.0 / scala.max(1e-6)).log2().floor().max(0.0) as usize;
    &f.0[i.min(f.0.len() - 1)]
}

/// Whether `s` asks for a picture that is not there any more.
#[must_use]
pub fn manca(l: &Layer) -> bool {
    !l.image.starts_with('@') && !miei().contains(&l.image)
}

/// The size and the opacity a picture starts with, and goes back to.
fn partenza(nome: &str) -> (f64, f64) {
    // A drawing with transparency starts small, a photo or a texture as large as the photo.
    let disegno = figura(nome).is_some_and(|f| {
        let q = &f.0[f.0.len() - 1];
        q.px.iter().any(|p| p[3] < 0.5)
    });
    (
        if disegno { 40.0 } else { 100.0 },
        if nome.starts_with('@') { 80.0 } else { 100.0 },
    )
}

/// What a control of a layer goes back to: it depends on its picture. `None` when `id` is not one.
#[must_use]
pub fn di_serie(s: &DevelopSettings, id: &str) -> Option<f64> {
    let (i, campo) = quale(id)?;
    let (size, opacity) = partenza(&s.layers.get(i)?.image);
    match campo {
        "size" => Some(size),
        "opacity" => Some(opacity),
        _ => specifica(id).map(|c| c.default),
    }
}

/// Puts the layer `i` back where it started.
pub fn rimetti(s: &mut DevelopSettings, i: usize) {
    if let Some(l) = s.layers.get_mut(i) {
        (l.x, l.y, l.angle) = (0.5, 0.5, 0.0);
        l.size = partenza(&l.image).0;
    }
}

/// Adds the picture `nome` over the others; it says where it went, if there was room.
pub fn metti(s: &mut DevelopSettings, nome: &str) -> Option<usize> {
    if s.layers.len() >= QUANTI {
        return None;
    }
    figura(nome)?;
    let (size, opacity) = partenza(nome);
    s.layers.push(Layer {
        image: nome.to_owned(),
        blend: PRONTI
            .iter()
            .find(|p| p.0 == nome)
            .map_or(Blend::Normal, |p| p.1),
        size,
        opacity,
        ..Layer::default()
    });
    Some(s.layers.len() - 1)
}

/// The controls of a layer: `layer.<which>.<control>`.
const CONTROLLI: [ControlSpec; 5] = {
    const fn uno(id: &'static str, min: f64, max: f64, default: f64) -> ControlSpec {
        ControlSpec {
            id,
            label: id,
            section: Section::Effects,
            min,
            max,
            default,
            step: 1.0,
            decimals: 0,
            track: Track::Plain,
        }
    }
    [
        uno("opacity", 0.0, 100.0, 100.0),
        uno("size", 5.0, 400.0, 100.0),
        uno("angle", -180.0, 180.0, 0.0),
        uno("x", 0.0, 100.0, 50.0),
        uno("y", 0.0, 100.0, 50.0),
    ]
};

fn quale(id: &str) -> Option<(usize, &str)> {
    let (i, campo) = id.strip_prefix("layer.")?.split_once('.')?;
    Some((i.parse().ok()?, campo))
}

pub(crate) fn specifica(id: &str) -> Option<ControlSpec> {
    let (_, campo) = quale(id)?;
    CONTROLLI.into_iter().find(|c| c.id == campo)
}

pub(crate) fn valore(s: &DevelopSettings, id: &str) -> Option<f64> {
    let (i, campo) = quale(id)?;
    let l = s.layers.get(i)?;
    Some(match campo {
        "opacity" => l.opacity,
        "size" => l.size,
        "angle" => l.angle,
        "x" => l.x * 100.0,
        "y" => l.y * 100.0,
        _ => return None,
    })
}

/// `None` when `id` is no layer's.
pub(crate) fn imposta(s: &mut DevelopSettings, id: &str, v: f64) -> Option<bool> {
    let (i, campo) = quale(id)?;
    let (Some(l), Some(c)) = (s.layers.get_mut(i), specifica(id)) else {
        return Some(false);
    };
    if !v.is_finite() {
        return Some(false);
    }
    let v = v.clamp(c.min, c.max);
    match campo {
        "opacity" => l.opacity = v,
        "size" => l.size = v,
        "angle" => l.angle = v,
        "x" => l.x = v / 100.0,
        _ => l.y = v / 100.0,
    }
    Some(true)
}

/// Where a layer lies on the photo as it is turned, `w` × `h`.
struct Posto {
    cx: f64,
    cy: f64,
    /// Pixels of the photo for one of the picture.
    scala: f64,
    sin: f64,
    cos: f64,
    /// The picture's own size.
    fw: f64,
    fh: f64,
    flip: bool,
}

impl Posto {
    fn di(l: &Layer, (fw, fh): (f64, f64), w: f64, h: f64) -> Self {
        let q = |v: f64, a: f64, b: f64, d: f64| if v.is_finite() { v.clamp(a, b) } else { d };
        let (sin, cos) = q(l.angle, -360.0, 360.0, 0.0).to_radians().sin_cos();
        Self {
            cx: q(l.x, -1.0, 2.0, 0.5) * w,
            cy: q(l.y, -1.0, 2.0, 0.5) * h,
            scala: (w / fw).max(h / fh) * q(l.size, 1.0, 1000.0, 100.0) / 100.0,
            sin,
            cos,
            fw,
            fh,
            flip: l.flip,
        }
    }

    /// What of the picture is at (`x`, `y`) of the photo, in fractions of the picture.
    fn dentro(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = ((x - self.cx) / self.scala, (y - self.cy) / self.scala);
        let mut u = (dx * self.cos + dy * self.sin) / self.fw;
        let v = (dy * self.cos - dx * self.sin) / self.fh;
        if self.flip {
            u = -u;
        }
        (u + 0.5, v + 0.5)
    }

    /// Where the picture's corner towards (`a`, `b`), each -1 or 1, is on the photo.
    fn angolo(&self, a: f64, b: f64) -> (f64, f64) {
        let (x, y) = (
            a * self.fw / 2.0 * self.scala,
            b * self.fh / 2.0 * self.scala,
        );
        (
            self.cx + x * self.cos - y * self.sin,
            self.cy + x * self.sin + y * self.cos,
        )
    }
}

/// The size of the photo as it is turned.
fn girata(foto: &Foto, s: &DevelopSettings) -> (f64, f64) {
    let (w, h) = (foto.sorgente.width as f64, foto.sorgente.height as f64);
    if s.orientation.swaps_axes() {
        (h, w)
    } else {
        (w, h)
    }
}

/// Where layer `i` is on the shown picture, in fractions of it: its middle, then its corners from
/// the upper left one around.
#[must_use]
pub fn dove(s: &DevelopSettings, foto: &Foto, i: usize) -> Option<[(f64, f64); 5]> {
    let l = s.layers.get(i)?;
    let (w, h) = girata(foto, s);
    let p = Posto::di(l, figura(&l.image)?.misura(), w, h);
    let q = Inquadratura::nuova(foto, s);
    let mostra = |(x, y): (f64, f64)| q.da_dritta(Point::new(x / w, y / h));
    Some([
        mostra((p.cx, p.cy)),
        mostra(p.angolo(-1.0, -1.0)),
        mostra(p.angolo(1.0, -1.0)),
        mostra(p.angolo(1.0, 1.0)),
        mostra(p.angolo(-1.0, 1.0)),
    ])
}

/// Puts the middle of layer `i` at (`x`, `y`) of the shown picture.
pub fn sposta(s: &mut DevelopSettings, foto: &Foto, i: usize, x: f64, y: f64) {
    let p = Inquadratura::nuova(foto, s).a_dritta(x, y);
    if let Some(l) = s.layers.get_mut(i)
        && p.x.is_finite()
        && p.y.is_finite()
    {
        (l.x, l.y) = (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0));
    }
}

/// Turns and enlarges layer `i` so that its corner `k` (as in [`dove`], from 1) goes towards
/// (`x`, `y`) of the shown picture. Close to a right angle it stays straight.
pub fn tira(s: &mut DevelopSettings, foto: &Foto, i: usize, k: usize, x: f64, y: f64) {
    let (w, h) = girata(foto, s);
    let p = Inquadratura::nuova(foto, s).a_dritta(x, y);
    let Some(l) = s.layers.get_mut(i) else { return };
    let Some(f) = figura(&l.image) else { return };
    let (fw, fh) = f.misura();
    let (dx, dy) = ((p.x - l.x) * w, (p.y - l.y) * h);
    let (a, b) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][(k + 3) % 4];
    let piena = (w / fw).max(h / fh) * fw.hypot(fh) / 2.0;
    let gradi = (dy.atan2(dx) - (b * fh).atan2(a * fw)).to_degrees();
    let mut gradi = (gradi + 540.0).rem_euclid(360.0) - 180.0;
    let dritto = (gradi / 90.0).round() * 90.0;
    if (gradi - dritto).abs() < 2.0 {
        gradi = dritto;
    }
    if gradi.is_finite() && dx.hypot(dy) > 0.0 {
        l.size = (dx.hypot(dy) / piena * 100.0).clamp(5.0, 400.0);
        l.angle = gradi;
    }
}

/// A picture with its layers, and what it was made of.
struct Ultima {
    da: Weak<Rgb32f>,
    livelli: Vec<Layer>,
    gira: lightcraft_geom::Orientation,
    profilo: String,
    fatta: Arc<Rgb32f>,
}

/// How the photo's own light is shown before anything is changed: a RAW is brightened by its
/// profile, a JPEG is as it is. The layers are mixed as things are shown, or a texture made for
/// one would be too strong on the other.
struct Resa {
    /// The light shown for each light there is, by the bits of the number, from [`Resa::DA`].
    mostra: Vec<f32>,
    /// The light there is for the square root of each one shown.
    torna: Vec<f32>,
}

impl Resa {
    const DA: f32 = 1.0 / 16384.0;
    const N: usize = 2048;
    /// Bits of the number for one step: sixteen for every doubling.
    const PASSO: u32 = (1 << 23) / 16;
    /// The brightest a layer gets: past it the profile only goes nearer and nearer to white.
    const CIMA: f32 = 0.97;

    /// `None` when it is shown as it is.
    fn di(foto: &Foto, profilo: &lightcraft_develop::Profile) -> Option<Arc<Self>> {
        type Nota = (PathBuf, String, Option<Arc<Resa>>);
        static NOTA: Mutex<Option<Nota>> = Mutex::new(None);
        let mut n = NOTA.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((p, id, r)) = n.as_ref()
            && *p == foto.percorso
            && *id == profilo.id
        {
            return r.clone();
        }
        let r = Self::misura(foto, profilo).map(Arc::new);
        *n = Some((foto.percorso.clone(), profilo.id.clone(), r.clone()));
        r
    }

    fn misura(foto: &Foto, profilo: &lightcraft_develop::Profile) -> Option<Self> {
        // Greys from almost nothing to eight times white.
        let quanti = 17 * 16;
        let grigio = |i: usize| f32::from_bits(Self::DA.to_bits() + i as u32 * Self::PASSO);
        let mut scala = Rgb32f::filled(quanti, 4, [0.0; 3]);
        for (i, p) in scala.data.iter_mut().enumerate() {
            *p = [grigio(i % quanti); 3];
        }
        let s = DevelopSettings {
            profile: profilo.clone(),
            ..DevelopSettings::default()
        };
        let mut req = crate::RenderRequest::fit(quanti, 4);
        req.depth = lightcraft_pipeline::OutputDepth::F32Linear;
        let cache = lightcraft_pipeline::StageCache::default();
        let r = lightcraft_pipeline::render_cached(&Arc::new(scala), &foto.info, &s, &req, &cache);
        let d = r.deep.filter(|d| d.width == quanti)?;
        let lightcraft_pipeline::DeepSamples::F32(v) = &d.samples else {
            return None;
        };
        let mut mostra: Vec<f32> = (0..quanti).map(|i| v[(quanti + i) * 3 + 1]).collect();
        for i in 1..quanti {
            mostra[i] = mostra[i].max(mostra[i - 1]).min(1.0);
        }
        let uguale = (0..quanti)
            .take_while(|i| grigio(*i) < 0.9)
            .all(|i| (mostra[i].max(0.0).sqrt() - grigio(i).sqrt()).abs() < 0.015);
        if uguale || mostra[quanti - 1] < 0.5 {
            return None;
        }
        let mut j = 0;
        let torna = (0..Self::N)
            .map(|k| {
                let t = (k as f32 / (Self::N - 1) as f32).powi(2).min(Self::CIMA);
                while j + 2 < quanti && mostra[j + 1] < t {
                    j += 1;
                }
                let (a, b) = (mostra[j], mostra[j + 1]);
                let u = if t <= mostra[0] {
                    // Under the first one, straight to black.
                    return grigio(0) * t / mostra[0].max(1e-9);
                } else {
                    ((t - a) / (b - a).max(1e-9)).clamp(0.0, 1.0)
                };
                grigio(j) + (grigio(j + 1) - grigio(j)) * u
            })
            .collect();
        Some(Self { mostra, torna })
    }

    fn mostra(&self, a: f32) -> f32 {
        if a <= Self::DA {
            return a / Self::DA * self.mostra[0];
        }
        let k = (a.to_bits() - Self::DA.to_bits()) as f32 / Self::PASSO as f32;
        let i = (k as usize).min(self.mostra.len() - 2);
        let u = (k - i as f32).min(1.0);
        self.mostra[i] + (self.mostra[i + 1] - self.mostra[i]) * u
    }

    fn torna(&self, t: f32) -> f32 {
        let k = t.max(0.0).sqrt().min(1.0) * (Self::N - 1) as f32;
        let i = (k as usize).min(Self::N - 2);
        let u = k - i as f32;
        self.torna[i] + (self.torna[i + 1] - self.torna[i]) * u
    }
}

/// `img` with the layers of `s` over it; the same one while nothing changes.
pub(crate) fn sopra(foto: &Foto, img: Arc<Rgb32f>, s: &DevelopSettings) -> Arc<Rgb32f> {
    static ULTIME: Mutex<Vec<Ultima>> = Mutex::new(Vec::new());
    let mut u = ULTIME.lock().unwrap_or_else(PoisonError::into_inner);
    u.retain(|x| x.da.strong_count() > 0);
    if s.layers.is_empty() {
        return img;
    }
    let questa = |x: &Ultima| std::ptr::eq(x.da.as_ptr(), Arc::as_ptr(&img));
    if let Some(x) = u.iter().find(|x| {
        questa(x) && x.livelli == s.layers && x.gira == s.orientation && x.profilo == s.profile.id
    }) {
        return x.fatta.clone();
    }
    let resa = Resa::di(foto, &s.profile);
    let mut o = (*img).clone();
    for l in s.layers.iter().take(QUANTI) {
        if l.opacity > 0.0
            && let Some(f) = figura(&l.image)
        {
            stendi(&mut o, &f, l, s.orientation, resa.as_deref());
        }
    }
    let o = Arc::new(o);
    // One for the photo as it fits, one for the whole one.
    u.retain(|x| !questa(x));
    if u.len() > 1 {
        u.remove(0);
    }
    u.push(Ultima {
        da: Arc::downgrade(&img),
        livelli: s.layers.clone(),
        gira: s.orientation,
        profilo: s.profile.id.clone(),
        fatta: o.clone(),
    });
    o
}

fn stendi(
    o: &mut Rgb32f,
    f: &Figura,
    l: &Layer,
    gira: lightcraft_geom::Orientation,
    resa: Option<&Resa>,
) {
    let (w, h) = (o.width as f64, o.height as f64);
    let (tw, th) = if gira.swaps_axes() { (h, w) } else { (w, h) };
    let posto = Posto::di(l, f.misura(), tw, th);
    let q = livello(f, posto.scala);
    let forza = (l.opacity.clamp(0.0, 100.0) / 100.0) as f32;
    // From one pixel to the next the way through the picture is always the same.
    let di = |x: f64, y: f64| {
        let (x, y) = gira.map(x, y, w, h);
        posto.dentro(x, y)
    };
    let zero = di(0.0, 0.0);
    let (dx, dy) = (di(1.0, 0.0), di(0.0, 1.0));
    let (dx, dy) = (
        (dx.0 - zero.0, dx.1 - zero.1),
        (dy.0 - zero.0, dy.1 - zero.1),
    );
    let largo = o.width;
    o.data
        .par_chunks_mut(largo)
        .enumerate()
        .for_each(|(y, riga)| {
            let y = y as f64 + 0.5;
            for (x, p) in riga.iter_mut().enumerate() {
                let x = x as f64 + 0.5;
                let u = zero.0 + dx.0 * x + dy.0 * y;
                let v = zero.1 + dx.1 * x + dy.1 * y;
                if !(-0.01..=1.01).contains(&u) || !(-0.01..=1.01).contains(&v) {
                    continue;
                }
                let s = q.a(u, v);
                if s[3] <= 0.0 {
                    continue;
                }
                let k = s[3].min(1.0) * forza;
                let b = [s[0], s[1], s[2]].map(|v| (v / s[3]).max(0.0));
                let Some(resa) = resa else {
                    for c in 0..3 {
                        let a = p[c].max(0.0);
                        p[c] = tra(a, mischia(l.blend, a, b[c]), k);
                    }
                    continue;
                };
                // The profile keeps the hue: so does the way there and back.
                let t = rgb_tone(*p, |v| resa.mostra(v));
                let m = std::array::from_fn(|c| {
                    let a = t[c].max(0.0);
                    tra(a, mischia(l.blend, a, b[c]), k)
                });
                let (da, a) = (
                    rgb_tone(t, |v| resa.torna(v)),
                    rgb_tone(m, |v| resa.torna(v)),
                );
                for c in 0..3 {
                    p[c] = (p[c] + a[c] - da[c]).max(0.0);
                }
            }
        });
}

/// From `a` towards `b`, as the eye sees it.
fn tra(a: f32, b: f32, k: f32) -> f32 {
    let (a, b) = (a.sqrt(), b.sqrt());
    let r = a + (b - a) * k;
    r * r
}

/// `b` over `a`, both linear. The mixing is done as the eye sees light, where the middle grey is
/// halfway; light past white stays as it is.
fn mischia(come: Blend, a: f32, b: f32) -> f32 {
    if come == Blend::Normal {
        return b;
    }
    if come == Blend::Add {
        return a + b;
    }
    let (a, b) = (a.sqrt(), b.sqrt().min(1.0));
    let r = match come {
        Blend::Multiply => a * b,
        _ if a >= 1.0 => a,
        Blend::Screen => a + b - a * b,
        Blend::Overlay if a < 0.5 => 2.0 * a * b,
        Blend::Overlay => 1.0 - 2.0 * (1.0 - a) * (1.0 - b),
        _ => (1.0 - 2.0 * b) * a * a + 2.0 * a * b,
    };
    r * r
}

/// Paints our picture number `quale`.
fn dipingi(quale: usize, w: usize, h: usize) -> Quadro {
    let mut px = vec![[0f32; 4]; w * h];
    let alto = h as f32;
    px.par_chunks_mut(w).enumerate().for_each(|(y, riga)| {
        for (x, p) in riga.iter_mut().enumerate() {
            // Both in heights of the picture.
            let (u, v) = ((x as f32 + 0.5) / alto, (y as f32 + 0.5) / alto);
            let c = match quale {
                0 => luce(u, v, w as f32 / alto),
                1 => bokeh(u, v),
                2 => neve(u, v),
                3 => pioggia(u, v),
                4 => graffi(u, v),
                _ => carta(u, v),
            };
            let c = crate::cancella::da_srgb(c).map(|v| v.max(0.0));
            *p = [c[0], c[1], c[2], 1.0];
        }
    });
    Quadro { w, h, px }
}

fn fra(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Light that got into the camera, from its sides.
fn luce(u: f32, v: f32, largo: f32) -> [f32; 3] {
    let onda = frattale(u * 1.3, v * 1.6, 71, 4) - 0.5;
    let da = |lato: f32, fondo: f32, dove: f32| {
        let d = lato + onda * 0.55;
        let lungo = (-((v - dove) / 0.55).powi(2)).exp();
        (-(d.max(0.0) / fondo).powi(2)).exp() * lungo
    };
    let (a, b) = (da(u, 0.34, 0.35), da(largo - u, 0.22, 0.75));
    let cuore = da(u, 0.13, 0.3) + 0.6 * da(largo - u, 0.09, 0.8);
    let rosa = da(u - 0.12, 0.5, 0.95);
    [
        0.95 * a + 0.85 * b + 0.6 * cuore + 0.22 * rosa,
        0.24 * a + 0.12 * b + 0.62 * cuore + 0.03 * rosa,
        0.03 * a + 0.05 * b + 0.22 * cuore + 0.12 * rosa,
    ]
}

/// Goes over the things of a grid of side `passo` that may reach (`u`, `v`): `f` gets which cell
/// it is and how far its middle is, in heights.
fn vicini(u: f32, v: f32, passo: f32, seme: u64, mut f: impl FnMut(&dyn Fn(u64) -> f32, f32, f32)) {
    let (a, b) = ((u / passo).floor() as i64, (v / passo).floor() as i64);
    for j in b - 1..=b + 1 {
        for i in a - 1..=a + 1 {
            let g = |s: u64| caso(i, j, seme + s);
            f(
                &g,
                u - (i as f32 + g(1)) * passo,
                v - (j as f32 + g(2)) * passo,
            );
        }
    }
}

/// Lights far behind, out of focus.
fn bokeh(u: f32, v: f32) -> [f32; 3] {
    let mut c = [0f32; 3];
    let banda = (-((v - 0.52 + 0.12 * (u * 2.0).sin()) / 0.34).powi(2)).exp();
    for (passo, seme, forza) in [(0.21, 300, 0.42), (0.12, 340, 0.30)] {
        vicini(u, v, passo, seme, |g, dx, dy| {
            if g(3) > 0.72 {
                return;
            }
            let r = passo * (0.28 + 0.62 * g(4));
            let d = dx.hypot(dy) / r;
            if d >= 1.0 {
                return;
            }
            // Brighter towards the rim, as lenses draw them.
            let l = forza * g(5).powi(2) * (0.55 + 0.45 * d * d) * fra(1.0, 0.94, d) * banda;
            let t = g(6);
            let tinta = if t < 0.55 {
                [1.0, 0.62, 0.24]
            } else if t < 0.8 {
                [1.0, 0.32, 0.20]
            } else {
                [0.42, 0.68, 1.0]
            };
            for k in 0..3 {
                c[k] += l * tinta[k];
            }
        });
    }
    c
}

fn neve(u: f32, v: f32) -> [f32; 3] {
    let mut l = 0.0;
    for (passo, seme, forza, morbida) in [
        (0.020, 400, 0.45, 0.45),
        (0.052, 420, 0.75, 0.55),
        (0.17, 440, 0.55, 1.0_f32),
    ] {
        // The wind takes them all a little to one side.
        vicini(u, v, passo, seme, |g, dx, dy| {
            if g(3) > 0.6 {
                return;
            }
            let r = passo * (0.07 + 0.20 * g(4));
            let (a, b) = (dx * 0.94 + dy * 0.34, dy * 0.94 - dx * 0.34);
            let d = a.hypot(b / (1.0 + 0.35 * g(6))) / r;
            l += forza * (0.35 + 0.65 * g(5)) * fra(1.0, 1.0 - morbida.min(0.95), d);
        });
    }
    let l = l.min(1.0);
    [l * 0.95, l * 0.97, l]
}

fn pioggia(u: f32, v: f32) -> [f32; 3] {
    let mut l = 0.0;
    // Leaning, and falling in long lines.
    let (a, b) = (u * 0.985 + v * 0.17, v * 0.985 - u * 0.17);
    for (largo, lungo, seme, forza) in [
        (0.0045, 0.07, 500, 0.16),
        (0.011, 0.16, 520, 0.28),
        (0.034, 0.34, 540, 0.34),
    ] {
        let i = (a / largo).floor() as i64;
        for i in i - 1..=i + 1 {
            let sfasa = caso(i, 0, seme) * lungo;
            let j = ((b + sfasa) / lungo).floor();
            let g = |s: u64| caso(i, j as i64, seme + s);
            if g(3) > 0.45 {
                continue;
            }
            let dx = a / largo - i as f32 - 0.2 - 0.6 * g(1);
            let t = (b + sfasa) / lungo - j;
            let fine = 0.35 + 0.6 * g(2);
            let corpo = fra(0.0, 0.25, t) * fra(fine, fine * 0.6, t);
            l += forza * (0.3 + 0.7 * g(4)) * corpo * (-(dx / 0.10).powi(2)).exp();
        }
    }
    [l * 0.86, l * 0.93, l]
}

/// Dust and scratches of an old film.
fn graffi(u: f32, v: f32) -> [f32; 3] {
    let mut l = 0.0;
    // Long scratches along the film, that come and go.
    for k in 0..9 {
        let g = |s: u64| caso(k, 7, 600 + s);
        let x = g(1) * 1.5 + 0.004 * (frattale(v * 2.0, k as f32 * 9.0, 610, 3) - 0.5);
        let c_e = fra(0.45, 0.62, frattale(v * 1.7, k as f32 * 5.0 + 3.0, 620, 3));
        let largo = 0.0005 + 0.0007 * g(2);
        l += (0.10 + 0.45 * g(3)) * c_e * (-((u - x) / largo).powi(2)).exp();
    }
    for (passo, seme, quanti) in [(0.05, 640, 0.35), (0.018, 660, 0.12)] {
        vicini(u, v, passo, seme, |g, dx, dy| {
            if g(3) > quanti {
                return;
            }
            let r = passo * (0.02 + 0.07 * g(4).powi(3));
            let storto =
                1.0 + 0.9 * (frattale(dx / r * 0.6 + g(5) * 50.0, dy / r * 0.6, 680, 2) - 0.5);
            l += (0.35 + 0.6 * g(6)) * fra(1.15, 0.75, dx.hypot(dy) / (r * storto));
        });
    }
    // A hair or two: a piece of a curl.
    vicini(u, v, 0.4, 700, |g, dx, dy| {
        if g(3) > 0.35 {
            return;
        }
        let r = 0.02 + 0.05 * g(4);
        let giro = dy.atan2(dx) / std::f32::consts::TAU + 0.5;
        let parte = fra(g(5), g(5) + 0.03, giro) * fra(g(5) + 0.4, g(5) + 0.37, giro);
        l += 0.55 * parte * (-((dx.hypot(dy) - r) / 0.0009).powi(2)).exp();
    });
    let velo = 0.012 * frattale(u * 3.0, v * 3.0, 690, 4);
    let l = l.min(1.0);
    [l + velo * 1.2, l * 0.97 + velo, l * 0.9 + velo * 0.8]
}

fn carta(u: f32, v: f32) -> [f32; 3] {
    let fibra = frattale(u * 60.0, v * 60.0, 800, 5) - 0.5;
    let fine = frattale(u * 260.0, v * 260.0, 820, 2) - 0.5;
    let macchia = frattale(u * 2.2, v * 2.2, 840, 5);
    // The folds it had, across and down.
    let mut piega = 0.0;
    for (d, seme) in [(u - 0.5, 1), (u - 1.0, 2), (v - 0.5, 3)] {
        let d = d + 0.004 * (frattale(u * 9.0, v * 9.0, 850 + seme, 3) - 0.5);
        piega +=
            0.10 * (-(d / 0.002).powi(2)).exp() - 0.05 * (-((d - 0.005) / 0.006).powi(2)).exp();
    }
    let l = (0.80 + 0.30 * fibra + 0.16 * fine - 0.20 * fra(0.45, 0.8, macchia) + piega)
        .clamp(0.05, 1.0);
    [l, l * 0.93, l * 0.80]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn salva(nome: &str, w: usize, h: usize, px: &[[u8; 3]]) {
        let Some(v) = std::env::var_os("KROMA_VEDI") else {
            return;
        };
        let f = std::fs::File::create(Path::new(&v).join(nome)).expect("file");
        let mut e = png::Encoder::new(f, w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header()
            .and_then(|mut x| x.write_image_data(px.as_flattened()))
            .expect("png");
    }

    #[test]
    fn mixing_leaves_what_it_should() {
        for a in [0.0, 0.04, 0.2, 0.7, 1.0, 3.0] {
            assert!((mischia(Blend::Screen, a, 0.0) - a).abs() < 1e-5);
            assert!((mischia(Blend::Multiply, a, 1.0) - a).abs() < 1e-5);
            assert!((mischia(Blend::Overlay, a, 0.25) - a).abs() < 1e-5);
            assert!((mischia(Blend::SoftLight, a, 0.25) - a).abs() < 1e-5);
            assert!(mischia(Blend::Screen, a, 0.3) >= a);
            assert!(mischia(Blend::Multiply, a, 0.3) <= a);
        }
    }

    /// A layer lands where [`dove`] says, on a photo that is turned, cropped and tilted; the
    /// gestures bring it where the finger is.
    #[test]
    fn a_layer_goes_where_it_is_put() {
        let dir = std::env::temp_dir().join(format!("kroma-livelli-{}", std::process::id()));
        cartella(dir.clone());
        // A red square, with nothing around it.
        let lato = 64usize;
        let px: Vec<u8> = (0..lato * lato)
            .flat_map(|i| {
                let dentro = (16..48).contains(&(i % lato)) && (16..48).contains(&(i / lato));
                if dentro {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 0]
                }
            })
            .collect();
        let file = dir.join("segno.png");
        let mut e = png::Encoder::new(std::fs::File::create(&file).expect("file"), 64, 64);
        e.set_color(png::ColorType::Rgba);
        e.write_header()
            .and_then(|mut x| x.write_image_data(&px))
            .expect("png");
        let nome = aggiungi(&file).expect("kept");
        assert_eq!(miei(), std::slice::from_ref(&nome));
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/razzo.jpg");
        let foto = crate::carica(&p, 900).expect("opens");
        for gira in [1, 6, 3, 5] {
            let mut s = DevelopSettings {
                orientation: lightcraft_geom::Orientation::from_exif(gira),
                ..DevelopSettings::default()
            };
            s.crop.geometry.angle = 4.0;
            let i = metti(&mut s, &nome).expect("room");
            assert_eq!(s.layers[i].size, 40.0, "a drawing starts small");
            sposta(&mut s, &foto, i, 0.6, 0.4);
            tira(&mut s, &foto, i, 1, 0.45, 0.35);
            let d = dove(&s, &foto, i).expect("there");
            assert!((d[0].0 - 0.6).hypot(d[0].1 - 0.4) < 0.01, "{gira} {d:?}");
            assert!((d[1].0 - 0.45).hypot(d[1].1 - 0.35) < 0.01, "{gira} {d:?}");
            let r = crate::sulla_cpu(&foto, &s, &crate::RenderRequest::fit(500, 500));
            let (w, h) = (r.width, r.height);
            let e_rosso = |x: f64, y: f64| {
                let q = r.data[(y * h as f64) as usize * w + (x * w as f64) as usize];
                i32::from(q[0]) > 150 && i32::from(q[1]) < 90 && i32::from(q[2]) < 90
            };
            let verso = |k: usize, t: f64| {
                (
                    d[0].0 + (d[k].0 - d[0].0) * t,
                    d[0].1 + (d[k].1 - d[0].1) * t,
                )
            };
            assert!(e_rosso(d[0].0, d[0].1), "{gira}");
            for k in 1..5 {
                let (a, b) = (verso(k, 0.42), verso(k, 0.62));
                assert!(e_rosso(a.0, a.1), "{gira} {k}");
                assert!(!e_rosso(b.0, b.1), "{gira} {k}");
            }
        }
        togli(&nome);
        assert!(miei().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// On a RAW too a layer is shown nearly with its own colour: the profile adds some.
    #[test]
    fn a_raw_takes_a_layer_as_it_is() {
        let Some(d) = std::env::var_os("KROMA_RAW_SAMPLES") else {
            return;
        };
        let foto = crate::carica(&Path::new(&d).join("IMG_1813.CR2"), 600).expect("opens");
        let r = Resa::di(&foto, &DevelopSettings::default().profile).expect("a RAW is brightened");
        for a in [0.0f32, 0.001, 0.01, 0.1, 0.3] {
            let b = r.torna(r.mostra(a));
            assert!((a - b).abs() < 0.002 + a * 0.03, "{a} {b}");
        }
        let mut s = DevelopSettings::default();
        metti(&mut s, "@carta").expect("room");
        s.layers[0].blend = Blend::Normal;
        s.layers[0].opacity = 100.0;
        let vista = crate::sulla_cpu(&foto, &s, &crate::RenderRequest::fit(300, 300));
        let jpg = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/razzo.jpg");
        let jpg = crate::carica(&jpg, 600).expect("opens");
        let vera = crate::sulla_cpu(&jpg, &s, &crate::RenderRequest::fit(300, 300));
        let medio = |i: &crate::Rgba8, c: usize| {
            i.data.iter().map(|p| f64::from(p[c])).sum::<f64>() / i.data.len() as f64
        };
        for c in 0..3 {
            let (a, b) = (medio(&vista, c), medio(&vera, c));
            eprintln!("MIS paper on a RAW {a:.1}, on a JPEG {b:.1}");
            assert!((a - b).abs() < 22.0, "{c}: {a} {b}");
        }
    }

    #[test]
    fn the_painted_ones_show_on_a_photo() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let foto = crate::carica(&p, 900).expect("opens");
        let prima = foto.quadro(&DevelopSettings::default());
        for (k, (n, _)) in PRONTI.iter().enumerate() {
            let q = dipingi(k, 600, 400);
            assert!(q.px.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
            assert_eq!(anteprima(n, 60, 40).expect("a preview").len(), 2400);
            let mut s = DevelopSettings::default();
            metti(&mut s, n).expect("room");
            let t = std::time::Instant::now();
            let dopo = foto.quadro(&s);
            eprintln!("MIS {n} in {} ms", t.elapsed().as_millis());
            assert!(Arc::ptr_eq(&dopo, &foto.quadro(&s)), "made once");
            assert!(prima.data != dopo.data);
            let r = crate::sulla_cpu(&foto, &s, &crate::RenderRequest::fit(420, 420));
            let px: Vec<_> = r.data.iter().map(|p| [p[0], p[1], p[2]]).collect();
            salva(&format!("livello-{}.png", &n[1..]), r.width, r.height, &px);
            // As it was, without it.
            s.layers[0].opacity = 0.0;
            assert!(prima.data == foto.quadro(&s).data);
        }
    }
}
