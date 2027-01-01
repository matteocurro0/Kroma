//! Another sky: found, taken out along its real edge, and replaced by one of ours or by one of the
//! user's photos, whose light the rest of the photo takes. Like what is erased, it changes the
//! photo before anything else is done to it.

use crate::intelligenti::{Cosa, trova, vista};
use crate::{DevelopSettings, Foto};
use lightcraft_develop::MaskShape;
use lightcraft_geom::Orientation;
use lightcraft_raster::Rgb32f;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

pub use lightcraft_develop::Sky;

/// Our skies, by name, in the order they are shown.
pub const PRONTI: [&str; 6] = [
    "@sereno",
    "@nuvole",
    "@alba",
    "@tramonto",
    "@tempesta",
    "@stelle",
];

/// Long edge the edge of the sky is worked out at.
const LATO: usize = 1200;
/// Long edge the user's skies are kept at.
const LATO_CIELO: usize = 3600;

static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// Where the user's skies are kept.
pub fn cartella(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = CARTELLA.set(dir);
}

/// The user's skies, the last one first.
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
            n.ends_with(".cielo").then_some((quando, n))
        })
        .collect();
    v.sort();
    v.into_iter().rev().map(|x| x.1).collect()
}

/// Keeps the sky of `foto` among the user's, and gives its name.
pub fn aggiungi(foto: &Path) -> Result<String, String> {
    let dir = CARTELLA.get().ok_or("no folder")?;
    let f = crate::carica(foto, LATO_CIELO).map_err(|e| e.to_string())?;
    let s = DevelopSettings::default();
    let img = &f.sorgente;
    let (w, h) = (img.width, img.height);
    // Down to where its sky ends, when it has something under it.
    let fondo = trova(&vista(&f, &s), Cosa::Cielo)
        .and_then(|t| maschera(&f, &s, t))
        .map_or(h, |m| {
            let b = (m.fondo * h as f64) as usize;
            if b < h / 6 { h } else { b.min(h) }
        });
    let mut v = Vec::with_capacity(16 + w * fondo * 6);
    v.extend(FIRMA);
    v.extend((w as u32).to_le_bytes());
    v.extend((fondo as u32).to_le_bytes());
    for p in &img.data[..w * fondo] {
        for c in p {
            v.extend(lightcraft_denoise_core::product::to_f16(*c).to_le_bytes());
        }
    }
    let mut chi = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&v, &mut chi);
    let nome = format!("{:016x}.cielo", std::hash::Hasher::finish(&chi));
    std::fs::write(dir.join(&nome), miniz(&v)).map_err(|e| e.to_string())?;
    Ok(nome)
}

const FIRMA: &[u8; 8] = b"KRCIELO1";

pub(crate) fn miniz(v: &[u8]) -> Vec<u8> {
    // Half floats of a sky pack well by their high and low bytes.
    let (testa, dati) = v.split_at(16);
    let mut p = Vec::with_capacity(dati.len());
    p.extend(dati.iter().skip(1).step_by(2));
    p.extend(dati.iter().step_by(2));
    let mut o = testa.to_vec();
    o.extend(miniz_oxide::deflate::compress_to_vec(&p, 3));
    o
}

/// The file of the user's picture `nome`, there or not; `None` when it is not a name of one.
#[must_use]
pub fn file(nome: &str) -> Option<PathBuf> {
    let base = nome.strip_suffix(".cielo")?;
    (base.len() == 16 && base.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| CARTELLA.get().map(|d| d.join(nome)))
        .flatten()
}

/// Takes one of the user's skies away.
pub fn togli(nome: &str) {
    if let Some(d) = CARTELLA.get()
        && miei().iter().any(|m| m == nome)
    {
        let _ = std::fs::remove_file(d.join(nome));
    }
}

/// The sky called `nome`, linear Rec.2020.
fn immagine(nome: &str) -> Option<Arc<Rgb32f>> {
    static ULTIMA: Mutex<Option<(String, Arc<Rgb32f>)>> = Mutex::new(None);
    let mut u = ULTIMA.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((n, i)) = u.as_ref()
        && n == nome
    {
        return Some(i.clone());
    }
    let i = Arc::new(match PRONTI.iter().position(|p| *p == nome) {
        Some(k) => dipingi(k, 2048, 1152),
        None => leggi(nome)?,
    });
    *u = Some((nome.to_owned(), i.clone()));
    Some(i)
}

fn leggi(nome: &str) -> Option<Rgb32f> {
    // The name comes from the photo's settings: it can only be one of the folder.
    if !miei().iter().any(|m| m == nome) {
        return None;
    }
    let v = std::fs::read(CARTELLA.get()?.join(nome)).ok()?;
    let r = v.strip_prefix(FIRMA)?;
    let n = |i: usize| Some(u32::from_le_bytes(r.get(i..i + 4)?.try_into().ok()?) as usize);
    let (w, h) = (n(0)?, n(4)?);
    if w == 0 || h == 0 || w.max(h) > LATO_CIELO + 8 {
        return None;
    }
    let d = miniz_oxide::inflate::decompress_to_vec_with_limit(&r[8..], w * h * 6).ok()?;
    if d.len() != w * h * 6 {
        return None;
    }
    let (alti, bassi) = d.split_at(d.len() / 2);
    let m: Vec<f32> = alti
        .iter()
        .zip(bassi)
        .map(|(a, b)| lightcraft_denoise_core::product::from_f16(u16::from_le_bytes([*b, *a])))
        .collect();
    let mut i = Rgb32f::filled(w, h, [0.0; 3]);
    for (p, c) in i.data.iter_mut().zip(m.as_chunks::<3>().0) {
        *p = *c;
    }
    Some(i)
}

/// A small picture of the sky `nome`, in sRGB.
#[must_use]
pub fn anteprima(nome: &str, w: usize, h: usize) -> Option<Vec<[u8; 4]>> {
    let i = match PRONTI.iter().position(|p| *p == nome) {
        Some(k) => dipingi(k, w * 2, h * 2),
        None => leggi(nome)?,
    };
    let luce = media(&i).1.max(1e-4);
    // As it would be exposed for.
    let k = (0.35 / luce).clamp(1.0, 6.0).sqrt();
    let (kx, ky) = (i.width as f64 / w as f64, i.height as f64 / h as f64);
    Some(
        (0..w * h)
            .map(|j| {
                let (x, y) = ((j % w) as f64 + 0.5, (j / w) as f64 + 0.5);
                let p = crate::cancella::bilineare(&i.data, i.width, i.height, x * kx, y * ky);
                let p = crate::cancella::a_srgb(p.map(|v| v * k));
                let c = p.map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8);
                [c[0], c[1], c[2], 255]
            })
            .collect(),
    )
}

/// The mean of `i`, and its light.
fn media(i: &Rgb32f) -> ([f32; 3], f32) {
    let mut s = [0f64; 3];
    let mut n = 0f64;
    for p in i.data.iter().step_by(37) {
        for c in 0..3 {
            s[c] += f64::from(p[c]);
        }
        n += 1.0;
    }
    let m = s.map(|v| (v / n.max(1.0)) as f32);
    (m, luma(m))
}

fn luma(p: [f32; 3]) -> f32 {
    0.2627 * p[0] + 0.678 * p[1] + 0.0593 * p[2]
}

/// Where the sky of a photo is, along its real edge.
struct Cielo {
    w: usize,
    h: usize,
    /// How much of each point is sky, as a line over the photo's own tones (`guida`).
    a: Vec<f32>,
    b: Vec<f32>,
    /// What the old sky is like around each point.
    vecchio: Vec<[f32; 3]>,
    medio: ([f32; 3], f32),
    /// Where it ends, as the photo is turned, 0…1 from its top.
    fondo: f64,
}

/// The tone edges are followed on: skies are bright in the blue, most else is not.
fn guida(p: [f32; 3]) -> f32 {
    (0.1 * p[0] + 0.3 * p[1] + 0.6 * p[2])
        .max(0.0)
        .powf(1.0 / 2.2)
        .min(1.2)
}

/// The mean of the `2r + 1` square around each point.
fn sfoca(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut a = vec![0f32; w * h];
    a.par_chunks_mut(w).zip(v.par_chunks(w)).for_each(|(o, i)| {
        let mut s: f64 = i[..=r.min(w - 1)].iter().map(|v| f64::from(*v)).sum();
        for x in 0..w {
            let n = (x + r).min(w - 1) + 1 - x.saturating_sub(r);
            o[x] = (s / n as f64) as f32;
            if x + r + 1 < w {
                s += f64::from(i[x + r + 1]);
            }
            if x >= r {
                s -= f64::from(i[x - r]);
            }
        }
    });
    let mut o = vec![0f32; w * h];
    let mut s: Vec<f64> = vec![0.0; w];
    for y in 0..=r.min(h - 1) {
        for x in 0..w {
            s[x] += f64::from(a[y * w + x]);
        }
    }
    for y in 0..h {
        let n = ((y + r).min(h - 1) + 1 - y.saturating_sub(r)) as f64;
        for x in 0..w {
            o[y * w + x] = (s[x] / n) as f32;
            if y + r + 1 < h {
                s[x] += f64::from(a[(y + r + 1) * w + x]);
            }
            if y >= r {
                s[x] -= f64::from(a[(y - r) * w + x]);
            }
        }
    }
    o
}

fn maschera(foto: &Foto, s: &DevelopSettings, trovato: MaskShape) -> Option<Cielo> {
    let MaskShape::Prompt { seg, .. } = trovato else {
        return None;
    };
    let seg = seg?;
    let (n, l) = (seg.side as usize, seg.logits()?);
    let img = &foto.sorgente;
    let k = (LATO as f64 / img.width.max(img.height) as f64).min(1.0);
    let w = ((img.width as f64 * k) as usize).max(8);
    let h = ((img.height as f64 * k) as usize).max(8);
    let piccola = if k < 1.0 {
        lightcraft_raster::resample::resize(img, w, h, lightcraft_raster::resample::Filter::Box)
    } else {
        (**img).clone()
    };
    let gira = s.orientation;
    let rozza: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = gira.map(
                ((i % w) as f64 + 0.5) / w as f64,
                ((i / w) as f64 + 0.5) / h as f64,
                1.0,
                1.0,
            );
            let g = |v: f64| (v * n as f64 - 0.5).clamp(0.0, (n - 1) as f64);
            let (x, y) = (g(x), g(y));
            let (a, b) = (x as usize, y as usize);
            let (c, d) = ((a + 1).min(n - 1), (b + 1).min(n - 1));
            let (u, v) = ((x - a as f64) as f32, (y - b as f64) as f32);
            let z = (l[b * n + a] * (1.0 - u) + l[b * n + c] * u) * (1.0 - v)
                + (l[d * n + a] * (1.0 - u) + l[d * n + c] * u) * v;
            1.0 / (1.0 + (-z).exp())
        })
        .collect();
    // What the sky is like nearby, looked for wider and wider.
    let vicino = |peso: &[f32]| -> Vec<[f32; 3]> {
        let mut o = vec![[0f32; 3]; w * h];
        let mut manca = vec![true; w * h];
        for r in [LATO / 40, LATO / 12, LATO / 4, LATO] {
            let n = sfoca(peso, w, h, r);
            let c: [Vec<f32>; 3] = std::array::from_fn(|c| {
                let v: Vec<f32> = piccola
                    .data
                    .iter()
                    .zip(peso)
                    .map(|(p, k)| p[c] * k)
                    .collect();
                sfoca(&v, w, h, r)
            });
            for i in 0..w * h {
                if manca[i] && n[i] > 0.02 {
                    o[i] = [c[0][i] / n[i], c[1][i] / n[i], c[2][i] / n[i]];
                    manca[i] = false;
                }
            }
        }
        o
    };
    let sicuro: Vec<f32> = rozza
        .iter()
        .map(|v| if *v > 0.9 { 1.0 } else { 0.0 })
        .collect();
    let vecchio = vicino(&sicuro);
    // Between branches and beams the sky goes on: what is near it and just like it is sky too.
    let attorno = sfoca(&sicuro, w, h, LATO / 40);
    let lab = |p: [f32; 3]| lightcraft_color::perceptual::oklab_from_2020(p);
    let p: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            if attorno[i] <= 0.0 {
                return rozza[i];
            }
            let (a, b) = (lab(piccola.data[i]), lab(vecchio[i]));
            let d = (a[0] - b[0]).hypot(2.0 * (a[1] - b[1]).hypot(a[2] - b[2]));
            // Snow and walls can be like it too: only where the sky is at least thinkable.
            let forse = ((rozza[i] - 0.02) / 0.10).clamp(0.0, 1.0);
            let simile = forse * (1.0 - ((d - 0.03) / 0.05).clamp(0.0, 1.0));
            let diverso = ((d - 0.12) / 0.10).clamp(0.0, 1.0);
            (rozza[i].max(simile * (attorno[i] * 6.0).min(1.0)))
                * (1.0 - diverso * (1.0 - sfumato(attorno[i])))
        })
        .collect();
    // The edge, as the photo's own tones draw it (a guided filter).
    let g: Vec<f32> = piccola.data.iter().map(|p| guida(*p)).collect();
    let r = (LATO / 150).max(2);
    let due = |a: &[f32], b: &[f32]| -> Vec<f32> {
        let v: Vec<f32> = a.iter().zip(b).map(|(a, b)| a * b).collect();
        sfoca(&v, w, h, r)
    };
    let (mg, mp) = (sfoca(&g, w, h, r), sfoca(&p, w, h, r));
    let (gg, gp) = (due(&g, &g), due(&g, &p));
    let a: Vec<f32> = (0..w * h)
        .map(|i| (gp[i] - mg[i] * mp[i]) / (gg[i] - mg[i] * mg[i] + 4e-4))
        .collect();
    let b: Vec<f32> = (0..w * h).map(|i| mp[i] - a[i] * mg[i]).collect();
    let (a, b) = (sfoca(&a, w, h, r), sfoca(&b, w, h, r));
    // Where it ends: the row of the turned photo under which almost none of it is.
    let mut righe = vec![0f64; 256];
    let mut tutto = 0f64;
    for (i, v) in p.iter().enumerate().filter(|(_, v)| **v > 0.5) {
        let (_, y) = gira.map(
            ((i % w) as f64 + 0.5) / w as f64,
            ((i / w) as f64 + 0.5) / h as f64,
            1.0,
            1.0,
        );
        righe[((y * 256.0) as usize).min(255)] += f64::from(*v);
        tutto += f64::from(*v);
    }
    if tutto < (w * h) as f64 * 0.005 {
        return None;
    }
    let mut sotto = 0.0;
    let ultima = (0..256).rev().find(|y| {
        sotto += righe[*y];
        sotto > tutto * 0.01
    })?;
    let mut m = [0f64; 3];
    for (p, k) in piccola.data.iter().zip(&sicuro) {
        for c in 0..3 {
            m[c] += f64::from(p[c] * k);
        }
    }
    let quanti: f64 = sicuro.iter().map(|v| f64::from(*v)).sum::<f64>().max(1.0);
    let m = m.map(|v| (v / quanti) as f32);
    Some(Cielo {
        w,
        h,
        a,
        b,
        vecchio,
        medio: (m, luma(m)),
        fondo: (ultima + 1) as f64 / 256.0,
    })
}

/// 1 well inside the sky, 0 out of it.
fn sfumato(v: f32) -> f32 {
    ((v - 0.9) / 0.1).clamp(0.0, 1.0)
}

/// A photo's sky, or that it has none.
type Trovato = (PathBuf, Orientation, Option<Arc<Cielo>>);

static TROVATI: Mutex<Vec<Trovato>> = Mutex::new(Vec::new());

fn noto(foto: &Path, o: Orientation) -> Option<Option<Arc<Cielo>>> {
    TROVATI
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|t| t.0 == foto && t.1 == o)
        .map(|t| t.2.clone())
}

/// Whether the sky `s` asks for can be put, or is known not to fit.
#[must_use]
pub fn pronto(foto: &Path, s: &DevelopSettings) -> bool {
    s.sky.image.is_empty() || noto(foto, s.orientation).is_some()
}

/// Whether the photo was looked at and has no sky.
#[must_use]
pub fn senza_cielo(foto: &Path, s: &DevelopSettings) -> bool {
    matches!(noto(foto, s.orientation), Some(None))
}

/// Finds the sky of `foto`, unless it is known. A second or so: on a worker.
pub fn assicura(foto: &Foto, s: &DevelopSettings) {
    assicura_con(foto, s, &|| trova(&vista(foto, s), Cosa::Cielo));
}

/// [`assicura`], with what finds the sky.
pub fn assicura_con(foto: &Foto, s: &DevelopSettings, trova: &dyn Fn() -> Option<MaskShape>) {
    if pronto(&foto.percorso, s) {
        return;
    }
    let c = trova().and_then(|t| maschera(foto, s, t)).map(Arc::new);
    let mut t = TROVATI.lock().unwrap_or_else(PoisonError::into_inner);
    // A few megabytes each.
    if t.len() >= 4 {
        t.remove(0);
    }
    t.push((foto.percorso.clone(), s.orientation, c));
}

/// The small picture `foto` with the sky `s` asks for, found on it if it is not known yet. What a
/// small picture shows is not kept: the photo open needs better.
pub(crate) fn in_piccolo(foto: &Foto, s: &DevelopSettings) -> Arc<Rgb32f> {
    let img = foto.sorgente.clone();
    if s.sky.image.is_empty() {
        return img;
    }
    let trovato = noto(&foto.percorso, s.orientation).unwrap_or_else(|| {
        let t = trova(&vista(foto, s), Cosa::Cielo)?;
        maschera(foto, s, t).map(Arc::new)
    });
    match (trovato, immagine(&s.sky.image)) {
        (Some(c), Some(i)) => Arc::new(componi(&img, &c, &i, &s.sky, s.orientation)),
        _ => img,
    }
}

/// A picture with its new sky, and what it was made of.
type Ultima = (Weak<Rgb32f>, Sky, Orientation, Arc<Rgb32f>);

/// `img` with the sky `s` asks for, once it is known where it goes.
pub(crate) fn nuovo(foto: &Path, img: Arc<Rgb32f>, s: &DevelopSettings) -> Arc<Rgb32f> {
    static ULTIME: Mutex<Vec<Ultima>> = Mutex::new(Vec::new());
    let mut u = ULTIME.lock().unwrap_or_else(PoisonError::into_inner);
    u.retain(|x| x.0.strong_count() > 0);
    if s.sky.image.is_empty() {
        return img;
    }
    if let Some(x) = u.iter().find(|x| {
        std::ptr::eq(x.0.as_ptr(), Arc::as_ptr(&img)) && x.1 == s.sky && x.2 == s.orientation
    }) {
        return x.3.clone();
    }
    let Some(Some(c)) = noto(foto, s.orientation) else {
        return img;
    };
    let Some(cielo) = immagine(&s.sky.image) else {
        return img;
    };
    let fatta = Arc::new(componi(&img, &c, &cielo, &s.sky, s.orientation));
    // One for the photo as it fits, one for the whole one.
    u.retain(|x| !std::ptr::eq(x.0.as_ptr(), Arc::as_ptr(&img)));
    if u.len() > 1 {
        u.remove(0);
    }
    u.push((
        Arc::downgrade(&img),
        s.sky.clone(),
        s.orientation,
        fatta.clone(),
    ));
    fatta
}

fn componi(img: &Rgb32f, c: &Cielo, cielo: &Rgb32f, s: &Sky, gira: Orientation) -> Rgb32f {
    let q = |v: f64, a: f64, b: f64| if v.is_finite() { v.clamp(a, b) } else { 0.0 };
    let (sposta, ingrandisci) = (
        q(s.shift, -100.0, 100.0) / 100.0,
        q(s.scale, 0.0, 100.0) / 100.0,
    );
    let (luce, foschia) = (
        q(s.light, 0.0, 100.0) as f32 / 100.0,
        q(s.haze, 0.0, 100.0) as f32 / 100.0,
    );
    let (w, h) = (img.width, img.height);
    // The photo as it is turned.
    let (tw, th) = if gira.swaps_axes() { (h, w) } else { (w, h) };
    let (cw, ch) = (cielo.width as f64, cielo.height as f64);
    let alto = c.fondo * th as f64;
    let sc = (tw as f64 / cw).max(alto / ch) * (1.0 + 1.5 * ingrandisci);
    let (nuovo, chiaro) = media(cielo);
    let guadagno = (c.medio.1.max(1e-4) / chiaro.max(1e-4))
        .powf(0.6)
        .clamp(0.3, 2.5);
    // What the scene takes of its light: its colour, and how much of it there is.
    let ora = chiaro * guadagno;
    let forza = (ora / c.medio.1.max(1e-4)).powf(0.45 * luce);
    let tinta: [f32; 3] = std::array::from_fn(|k| {
        let di = |m: [f32; 3], l: f32| (m[k] / l.max(1e-5)).clamp(0.05, 8.0);
        let v = (di(nuovo, chiaro) / di(c.medio.0, c.medio.1)).powf(0.55 * luce);
        v.clamp(0.4, 2.2) * forza
    });
    // The far haze is as its lowest part.
    let basso = {
        let da = cielo.width * (cielo.height - cielo.height / 12 - 1);
        let mut m = [0f32; 3];
        let v = &cielo.data[da..];
        for p in v {
            for k in 0..3 {
                m[k] += p[k] / v.len() as f32;
            }
        }
        m
    };
    let mut o = img.clone();
    let (kx, ky) = (c.w as f64 / w as f64, c.h as f64 / h as f64);
    o.data.par_chunks_mut(w).enumerate().for_each(|(y, riga)| {
        let gy = ((y as f64 + 0.5) * ky - 0.5).clamp(0.0, (c.h - 1) as f64);
        let (r0, r1) = (gy as usize, (gy as usize + 1).min(c.h - 1));
        let v = (gy - r0 as f64) as f32;
        for (x, p) in riga.iter_mut().enumerate() {
            let gx = ((x as f64 + 0.5) * kx - 0.5).clamp(0.0, (c.w - 1) as f64);
            let (c0, c1) = (gx as usize, (gx as usize + 1).min(c.w - 1));
            let t = (gx - c0 as f64) as f32;
            let i = [r0 * c.w + c0, r0 * c.w + c1, r1 * c.w + c0, r1 * c.w + c1];
            let k = [(1.0 - t) * (1.0 - v), t * (1.0 - v), (1.0 - t) * v, t * v];
            let fra = |f: &[f32]| (0..4).map(|j| f[i[j]] * k[j]).sum::<f32>();
            let g = guida(*p);
            let m = ((fra(&c.a) * g + fra(&c.b) - 0.12) / 0.76).clamp(0.0, 1.0);
            // What is in front, without the light of the old sky in its edge.
            let mut davanti = *p;
            if m > 0.0 && m < 1.0 {
                for q in 0..3 {
                    let vecchio: f32 = (0..4).map(|j| c.vecchio[i[j]][q] * k[j]).sum();
                    let e = ((p[q] - m * vecchio) / (1.0 - m)).clamp(0.0, p[q].max(0.0));
                    davanti[q] += (e - davanti[q]) * m;
                }
            }
            for q in 0..3 {
                davanti[q] *= tinta[q];
            }
            if m <= 0.0 {
                *p = davanti;
                continue;
            }
            let (tx, ty) = gira.map(x as f64 + 0.5, y as f64 + 0.5, w as f64, h as f64);
            let mut sx = (tx - tw as f64 / 2.0) / sc;
            if s.flip {
                sx = -sx;
            }
            let sy = ch - (alto - ty) / sc - sposta * 0.6 * ch;
            let n = crate::cancella::bilineare(
                &cielo.data,
                cielo.width,
                cielo.height,
                specchia(sx + cw / 2.0, cw),
                specchia(sy, ch),
            );
            let f = foschia * ((ty / alto.max(1.0)) as f32).clamp(0.0, 1.0).powi(4);
            for q in 0..3 {
                let n = (n[q] + (basso[q] - n[q]) * f) * guadagno;
                p[q] = davanti[q] + (n - davanti[q]) * m;
            }
        }
    });
    o
}

/// Past its edge a sky goes on as in a mirror.
fn specchia(v: f64, l: f64) -> f64 {
    let m = v.rem_euclid(2.0 * l);
    if m > l { 2.0 * l - m } else { m }
}

pub(crate) fn caso(x: i64, y: i64, s: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ s.wrapping_mul(0x1656_67b1_9e37_79f9);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((h ^ (h >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn rumore(x: f32, y: f32, s: u64) -> f32 {
    let (a, b) = (x.floor(), y.floor());
    let (u, v) = (x - a, y - b);
    let (u, v) = (
        u * u * u * (u * (u * 6.0 - 15.0) + 10.0),
        v * v * v * (v * (v * 6.0 - 15.0) + 10.0),
    );
    let (a, b) = (a as i64, b as i64);
    let c = |i, j| caso(a + i, b + j, s);
    (c(0, 0) * (1.0 - u) + c(1, 0) * u) * (1.0 - v) + (c(0, 1) * (1.0 - u) + c(1, 1) * u) * v
}

/// Noise over noise, finer and finer.
pub(crate) fn frattale(x: f32, y: f32, s: u64, ottave: u32) -> f32 {
    let (mut x, mut y, mut k, mut t, mut n) = (x, y, 0.5, 0.0, 0.0);
    for i in 0..ottave {
        t += k * rumore(x, y, s + u64::from(i));
        n += k;
        // Turned each time, so the grid does not show.
        (x, y) = (1.6 * x + 1.2 * y + 3.1, 1.6 * y - 1.2 * x + 7.7);
        k *= 0.52;
    }
    t / n
}

/// What one of our skies is made of, linear sRGB.
struct Ricetta {
    /// Its colour up there, halfway and at the horizon.
    alto: [f32; 3],
    mezzo: [f32; 3],
    basso: [f32; 3],
    /// Where the sun is (across, up), how strong its light and which colour.
    sole: (f32, f32),
    bagliore: f32,
    luce: [f32; 3],
    /// The dark side of the clouds, how many they are and how big.
    ombra: [f32; 3],
    coperto: f32,
    grana: f32,
    stelle: bool,
}

const RICETTE: [Ricetta; 6] = [
    Ricetta {
        alto: [0.055, 0.17, 0.50],
        mezzo: [0.16, 0.36, 0.72],
        basso: [0.55, 0.70, 0.86],
        sole: (0.8, 0.9),
        bagliore: 0.10,
        luce: [1.0, 0.98, 0.94],
        ombra: [0.62, 0.70, 0.80],
        coperto: 0.70,
        grana: 1.3,
        stelle: false,
    },
    Ricetta {
        alto: [0.05, 0.15, 0.44],
        mezzo: [0.14, 0.32, 0.64],
        basso: [0.50, 0.63, 0.76],
        sole: (0.75, 0.8),
        bagliore: 0.12,
        luce: [1.0, 0.97, 0.92],
        ombra: [0.34, 0.40, 0.50],
        coperto: 0.47,
        grana: 1.0,
        stelle: false,
    },
    Ricetta {
        alto: [0.10, 0.17, 0.36],
        mezzo: [0.42, 0.34, 0.44],
        basso: [0.95, 0.56, 0.36],
        sole: (0.35, 0.05),
        bagliore: 0.55,
        luce: [1.0, 0.66, 0.50],
        ombra: [0.26, 0.24, 0.38],
        coperto: 0.55,
        grana: 1.2,
        stelle: false,
    },
    Ricetta {
        alto: [0.045, 0.065, 0.17],
        mezzo: [0.30, 0.13, 0.17],
        basso: [1.0, 0.36, 0.08],
        sole: (0.62, 0.03),
        bagliore: 0.9,
        luce: [1.0, 0.42, 0.13],
        ombra: [0.10, 0.065, 0.12],
        coperto: 0.46,
        grana: 1.1,
        stelle: false,
    },
    Ricetta {
        alto: [0.05, 0.065, 0.085],
        mezzo: [0.13, 0.155, 0.18],
        basso: [0.36, 0.38, 0.37],
        sole: (0.4, 0.25),
        bagliore: 0.12,
        luce: [0.52, 0.54, 0.55],
        ombra: [0.035, 0.045, 0.060],
        coperto: 0.24,
        grana: 0.8,
        stelle: false,
    },
    Ricetta {
        alto: [0.0022, 0.0038, 0.011],
        mezzo: [0.0045, 0.0085, 0.021],
        basso: [0.018, 0.026, 0.040],
        sole: (0.5, -0.4),
        bagliore: 0.0,
        luce: [0.02, 0.02, 0.03],
        ombra: [0.004, 0.005, 0.009],
        coperto: 2.0,
        grana: 1.0,
        stelle: true,
    },
];

/// Paints our sky number `quale`.
fn dipingi(quale: usize, w: usize, h: usize) -> Rgb32f {
    let r = &RICETTE[quale];
    let seme = 101 + 17 * quale as u64;
    let largo = w as f32 / h as f32;
    let fra = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut i = Rgb32f::filled(w, h, [0.0; 3]);
    i.data.par_chunks_mut(w).enumerate().for_each(|(y, riga)| {
        // How high above the horizon.
        let e = 1.0 - (y as f32 + 0.5) / h as f32;
        for (x, p) in riga.iter_mut().enumerate() {
            let u = (x as f32 + 0.5) / w as f32;
            let t = e.powf(0.7);
            let mut c: [f32; 3] = std::array::from_fn(|k| {
                if t < 0.5 {
                    r.basso[k] + (r.mezzo[k] - r.basso[k]) * fra(0.0, 1.0, t * 2.0)
                } else {
                    r.mezzo[k] + (r.alto[k] - r.mezzo[k]) * fra(0.0, 1.0, t * 2.0 - 1.0)
                }
            });
            let (dx, dy) = ((u - r.sole.0) * largo, e - r.sole.1);
            // Flatter than round: near the horizon the light spreads sideways.
            let d = (dx * 0.62).hypot(dy);
            let alone = r.bagliore * ((-d * 3.2).exp() + 0.8 * (-d * 11.0).exp());
            for k in 0..3 {
                c[k] += r.luce[k] * alone;
            }
            if r.stelle {
                stelle(&mut c, x as f32 / w as f32 * largo, e, seme);
            }
            // The clouds are a ceiling: far away they crowd together and flatten.
            let lontano = 1.0 / (e + 0.16);
            let (px, py) = (
                (u - 0.5) * largo * lontano * r.grana * 1.6,
                lontano * r.grana * 2.6,
            );
            let piega = frattale(px * 0.7 + 9.0, py * 0.7, seme + 40, 3) - 0.5;
            let nube = |x: f32, y: f32| frattale(x + piega * 1.4, y + piega, seme, 7);
            let n = nube(px, py);
            let densa = fra(r.coperto, r.coperto + 0.20, n);
            if densa > 0.0 {
                // How much cloud there is towards the sun.
                let l = d.max(0.05);
                let verso = (-dx / l * 0.20, dy / l * 0.24);
                let davanti = fra(
                    r.coperto - 0.04,
                    r.coperto + 0.26,
                    nube(px + verso.0, py + verso.1),
                );
                let chiaro = (1.0 - 0.85 * davanti) * (1.0 - 0.35 * densa) + 0.35 * alone;
                let velo = densa * fra(0.0, 0.10, e) * 0.94;
                for k in 0..3 {
                    let luce = r.luce[k] * (0.85 + 0.6 * alone);
                    let n = r.ombra[k] + (luce - r.ombra[k]) * chiaro.clamp(0.0, 1.0);
                    c[k] += (n - c[k]) * velo;
                }
            }
            *p = crate::cancella::da_srgb(c).map(|v| v.max(0.0));
        }
    });
    i
}

/// Stars, and the band of the galaxy across them.
fn stelle(c: &mut [f32; 3], x: f32, e: f32, seme: u64) {
    let banda = (x - 0.35) * 0.62 - (e - 0.15) * 0.78;
    let polvere = frattale(x * 5.0, e * 5.0, seme + 5, 6);
    let via = (-(banda / 0.13).powi(2)).exp() * (0.35 + 1.1 * polvere);
    let buio = (-((banda - 0.02) / 0.035).powi(2)).exp() * frattale(x * 9.0, e * 9.0, seme + 9, 4);
    let via = (via - 0.75 * buio).max(0.0) * (e * 6.0).min(1.0);
    let toni = [0.050, 0.045, 0.058];
    for k in 0..3 {
        c[k] += toni[k] * via;
    }
    for (passo, forza) in [(260.0, 0.10), (120.0, 0.35), (46.0, 1.0)] {
        let (a, b) = ((x * passo).floor(), (e * passo).floor());
        let g = |s| caso(a as i64, b as i64, seme + s + passo as u64);
        if g(1) > 0.32 + 0.25 * via {
            continue;
        }
        let (sx, sy) = (0.2 + 0.6 * g(2), 0.2 + 0.6 * g(3));
        let d = (x * passo - a - sx).hypot(e * passo - b - sy) / passo;
        let raggio = 0.00055 + 0.0006 * forza * g(4);
        let l = forza * g(5).powi(3) * (-(d / raggio).powi(2)).exp() * (e * 5.0).min(1.0);
        let caldo = g(6);
        for (k, t) in [0.75 + 0.35 * caldo, 0.9, 1.15 - 0.35 * caldo]
            .iter()
            .enumerate()
        {
            c[k] += l * t;
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    fn salva(nome: &str, i: &Rgb32f) {
        let Some(v) = std::env::var_os("KROMA_VEDI") else {
            return;
        };
        let f = std::fs::File::create(Path::new(&v).join(nome)).expect("file");
        let mut e = png::Encoder::new(f, i.width as u32, i.height as u32);
        e.set_color(png::ColorType::Rgb);
        let px: Vec<u8> = i
            .data
            .iter()
            .flat_map(|p| {
                crate::cancella::a_srgb(*p)
                    .map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8)
            })
            .collect();
        e.write_header()
            .and_then(|mut w| w.write_image_data(&px))
            .expect("png");
    }

    #[test]
    fn every_sky_goes_behind_what_is_in_front() {
        for (k, n) in PRONTI.iter().enumerate() {
            let i = dipingi(k, 640, 360);
            assert!(i.data.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
            salva(&format!("cielo-{}.png", &n[1..]), &i);
            assert_eq!(anteprima(n, 60, 40).expect("a preview").len(), 2400);
        }
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/razzo.jpg");
        let f = crate::carica(&p, usize::MAX).expect("opens");
        let (w, h) = (f.sorgente.width, f.sorgente.height);
        let mut s = DevelopSettings::default();
        s.sky.image = "@tramonto".into();
        s.sky.light = 0.0;
        assert!(!pronto(&f.percorso, &s));
        assert!(Arc::ptr_eq(&f.quadro(&s), &f.sorgente));
        let t = std::time::Instant::now();
        assicura(&f, &s);
        eprintln!("MIS sky found in {} ms", t.elapsed().as_millis());
        assert!(pronto(&f.percorso, &s) && !senza_cielo(&f.percorso, &s));
        let q = f.quadro(&s);
        assert!(Arc::ptr_eq(&q, &f.quadro(&s)), "made once");
        let a = |i: &Rgb32f, x: f64, y: f64| {
            i.data[(y * h as f64) as usize * w + (x * w as f64) as usize]
        };
        let d = |a: [f32; 3], b: [f32; 3]| (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f32>();
        // The sky changed, the rocket did not.
        assert!(d(a(&q, 0.6, 0.1), a(&f.sorgente, 0.6, 0.1)) > 0.01);
        let (r0, r1) = (a(&f.sorgente, 0.505, 0.5), a(&q, 0.505, 0.5));
        assert!(d(r0, r1) < 0.1 * luma(r0), "{r0:?} {r1:?}");
        for n in PRONTI {
            s.sky.image = n.into();
            s.sky.light = 60.0;
            s.sky.haze = 30.0;
            salva(&format!("con-{}.png", &n[1..]), &f.quadro(&s));
        }
        if let Some(v) = std::env::var_os("KROMA_FOTO") {
            let f = crate::carica(Path::new(&v), 1400).expect("opens");
            s.sky.image = "@alba".into();
            assicura(&f, &s);
            salva("con-foto.png", &f.quadro(&s));
        }
        let dir = std::env::temp_dir().join(format!("kroma-cieli-{}", std::process::id()));
        cartella(dir.clone());
        let mio = aggiungi(&p).expect("kept");
        assert!(miei().iter().eq([&mio]));
        let i = immagine(&mio).expect("reads back");
        assert!(i.width == w && i.height <= h && i.height > h / 2);
        assert!(immagine("../altro").is_none());
        togli(&mio);
        assert!(miei().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
