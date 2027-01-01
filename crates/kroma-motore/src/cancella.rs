//! Things erased from the photo: what was behind them is imagined by a model (MI-GAN, MIT) and
//! put in the photo before anything else is done to it, so every later edit treats it as its own.
//! The fillings are made once, on a worker, and kept on the disk.

mod ombra;

use crate::intelligenti::{Vista, rete_cancella, tocca, vista};
use crate::{DevelopSettings, Foto};
use lightcraft_geom::Point;
use lightcraft_raster::Rgb32f;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

pub use lightcraft_develop::{Erase, EraseStroke};

/// Side of what the model sees.
const N: usize = 512;
/// How many fillings there are for the same place: the model sees it mirrored or upside down.
pub const VERSIONI: u32 = 4;
/// Room for the fillings on the disk.
const SPAZIO: u64 = 400 << 20;
const FIRMA: &[u8; 8] = b"KRTOPPA2";

static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// Where the fillings are kept. Without a folder they last as long as the app.
pub fn cartella(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    sfoltisci(&dir);
    let _ = CARTELLA.set(dir);
}

/// The oldest go when they take too much room: they can be made again.
fn sfoltisci(dir: &Path) {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut tutto: u64 = v.iter().map(|x| x.1).sum();
    v.sort();
    for (_, n, p) in v {
        if tutto <= SPAZIO {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            tutto -= n;
        }
    }
}

/// A filling: a square part of the photo as it is with the thing gone.
pub(crate) struct Toppa {
    /// Which part, normalized: x0, y0, x1, y1.
    zona: [f64; 4],
    /// `N × N`, linear Rec.2020.
    px: Vec<[f32; 3]>,
    /// How much of it is used, 0…1.
    peso: Vec<f32>,
}

fn pronte() -> &'static Mutex<HashMap<u64, Arc<Toppa>>> {
    static PRONTE: OnceLock<Mutex<HashMap<u64, Arc<Toppa>>>> = OnceLock::new();
    PRONTE.get_or_init(Mutex::default)
}

/// A name for each thing erased from `foto`: it depends on the ones before it, which it sees done.
fn chiavi(foto: &Path, v: &[Erase]) -> Vec<u64> {
    let m = std::fs::metadata(foto).ok();
    let mut h = std::hash::DefaultHasher::new();
    foto.hash(&mut h);
    m.map(|m| (m.len(), m.modified().ok())).hash(&mut h);
    v.iter()
        .map(|e| {
            serde_json::to_string(e).unwrap_or_default().hash(&mut h);
            h.finish()
        })
        .collect()
}

fn file(k: u64) -> Option<PathBuf> {
    Some(CARTELLA.get()?.join(format!("{k:016x}")))
}

/// The filling `k`, if it was made.
fn trovata(k: u64) -> Option<Arc<Toppa>> {
    let blocca = || pronte().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(t) = blocca().get(&k) {
        return Some(t.clone());
    }
    let t = Arc::new(Toppa::da_byte(&std::fs::read(file(k)?).ok()?)?);
    blocca().insert(k, t.clone());
    Some(t)
}

/// Whether everything erased from `foto` has its filling.
#[must_use]
pub fn pronta(foto: &Path, s: &DevelopSettings) -> bool {
    chiavi(foto, &s.erase).iter().all(|k| trovata(*k).is_some())
}

/// The fillings `s` has on `foto`, for another device that has the photo smaller; those not made
/// are left out from the first.
#[must_use]
pub fn toppe(foto: &Path, s: &DevelopSettings) -> Vec<Vec<u8>> {
    chiavi(foto, &s.erase)
        .iter()
        .map_while(|k| trovata(*k).map(|t| t.a_byte()))
        .collect()
}

/// Keeps the fillings another device made for `foto` with settings `s` ([`toppe`]).
pub fn metti_toppe(foto: &Path, s: &DevelopSettings, toppe: &[Vec<u8>]) {
    for (k, b) in chiavi(foto, &s.erase).into_iter().zip(toppe) {
        let Some(t) = Toppa::da_byte(b) else { return };
        if let Some(f) = file(k) {
            let _ = std::fs::write(f, b);
        }
        pronte()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(k, Arc::new(t));
    }
}

/// Makes the fillings `s` asks for that are not there yet. A few seconds each: on a worker.
/// `foto` read smaller than it is will do, but its fillings are softer.
pub fn assicura(foto: &Foto, s: &DevelopSettings) -> Result<(), String> {
    static UNA: Mutex<()> = Mutex::new(());
    if s.erase.is_empty() {
        return Ok(());
    }
    let _una = UNA.lock().unwrap_or_else(PoisonError::into_inner);
    let chiavi = chiavi(&foto.percorso, &s.erase);
    if chiavi.iter().all(|k| trovata(*k).is_some()) {
        return Ok(());
    }
    let mut img = (*foto.sorgente).clone();
    for (k, e) in chiavi.into_iter().zip(&s.erase) {
        let t = match trovata(k) {
            Some(t) => t,
            None => {
                let t = Arc::new(riempi(&img, e).ok_or("nothing to fill")?);
                if let Some(f) = file(k) {
                    let prova = f.with_extension("tmp");
                    std::fs::write(&prova, t.a_byte())
                        .and_then(|()| std::fs::rename(&prova, &f))
                        .map_err(|e| e.to_string())?;
                }
                pronte()
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(k, t.clone());
                t
            }
        };
        t.metti(&mut img);
    }
    Ok(())
}

/// A picture put together, and what it was made of.
type Ultima = (Weak<Rgb32f>, Vec<u64>, Arc<Rgb32f>);

/// `img` with the fillings there are; the same one while nothing changes.
pub(crate) fn senza(foto: &Path, img: Arc<Rgb32f>, v: &[Erase]) -> Arc<Rgb32f> {
    static ULTIME: Mutex<Vec<Ultima>> = Mutex::new(Vec::new());
    // Those of photos that are closed go.
    let mut u = ULTIME.lock().unwrap_or_else(PoisonError::into_inner);
    u.retain(|x| x.0.strong_count() > 0);
    if v.is_empty() {
        return img;
    }
    // One after another: past a missing one the others were not made for this photo.
    let toppe: Vec<_> = chiavi(foto, v)
        .into_iter()
        .map_while(|k| Some((k, trovata(k)?)))
        .collect();
    if toppe.is_empty() {
        return img;
    }
    let nomi: Vec<u64> = toppe.iter().map(|t| t.0).collect();
    if let Some(x) = u
        .iter()
        .find(|x| std::ptr::eq(x.0.as_ptr(), Arc::as_ptr(&img)) && x.1 == nomi)
    {
        return x.2.clone();
    }
    let mut nuova = (*img).clone();
    for (_, t) in &toppe {
        t.metti(&mut nuova);
    }
    let nuova = Arc::new(nuova);
    // The fitted photo and the full one take turns while zooming.
    u.push((Arc::downgrade(&img), nomi, nuova.clone()));
    if u.len() > 2 {
        u.remove(0);
    }
    nuova
}

/// What is under the touch `p` (normalized on the photo as shot), ready to be erased; with its
/// shadow, if it has one and `ombra` asks for it.
#[must_use]
pub fn al_tocco(foto: &Foto, p: Point, ombra: bool) -> Option<Erase> {
    let v = vista(foto, &DevelopSettings::default());
    let crate::maschere::MaskShape::Object { seg, detail, .. } = tocca(&v, &[p], &[])? else {
        return None;
    };
    let mut e = Erase {
        strokes: Vec::new(),
        seg: seg.into_iter().chain(detail).collect(),
        variant: 0,
    };
    if ombra {
        con_ombra(&v, &mut e);
    }
    Some(e)
}

/// Adds its shadow to `e`, a thing found on `v`, when there is one.
pub fn con_ombra(v: &Vista, e: &mut Erase) {
    use lightcraft_develop::SegMask;
    const K: usize = ombra::K;
    let (w, h) = v.lati();
    let (w, h) = (w as f64, h as f64);
    let Some([x0, y0, x1, y1]) = estensione(e, w, h) else {
        return;
    };
    // Around it, more to the sides and below.
    let (lx, ly) = (x1 - x0, y1 - y0);
    let largo = (lx * w).max(ly * h * 0.7) / w;
    let z = [
        (x0 - largo * 0.9).max(0.0),
        (y0 - ly * 0.15).max(0.0),
        (x1 + largo * 0.9).min(1.0),
        (y1 + (ly * 0.6).max(lx * w / h * 0.5)).min(1.0),
    ];
    let px: Vec<[f32; 3]> = v
        .ritaglia(z, K, K)
        .into_iter()
        .map(|p| p.map(|v| v.max(0.0).powf(2.2)))
        .collect();
    let Some(o) = ombra::ombra(&px, &copre(e, z, K, w, h)) else {
        return;
    };
    let in_ombra = |x: f64, y: f64| {
        let (a, b) = ((x - z[0]) / (z[2] - z[0]), (y - z[1]) / (z[3] - z[1]));
        (0.0..1.0).contains(&a)
            && (0.0..1.0).contains(&b)
            && o[(b * K as f64) as usize * K + (a * K as f64) as usize]
    };
    // The closest look at a place decides: it goes in all of them. The first has to hold it.
    let n = 256usize;
    let cella = |z: [f64; 4], n: usize, i: usize| {
        (
            z[0] + (z[2] - z[0]) * ((i % n) as f64 + 0.5) / n as f64,
            z[1] + (z[3] - z[1]) * ((i / n) as f64 + 0.5) / n as f64,
        )
    };
    let tutto = copre(e, z, n, w, h);
    let base: Vec<f32> = (0..n * n)
        .map(|i| {
            let (x, y) = cella(z, n, i);
            if tutto[i] || in_ombra(x, y) {
                8.0
            } else {
                -8.0
            }
        })
        .collect();
    let mut nuove = vec![SegMask::from_logits_in(n, &base, z)];
    for s in e.seg.drain(..) {
        let (Some(r), Some(mut l)) = (s.bounds(), s.logits()) else {
            continue;
        };
        let n = s.side as usize;
        // What looked at more than this place would hide it.
        let piccola = (r[2] - r[0]) * (r[3] - r[1]) < (z[2] - z[0]) * (z[3] - z[1]);
        for (i, v) in l.iter_mut().enumerate() {
            let (x, y) = cella(r, n, i);
            if in_ombra(x, y) {
                *v = v.max(8.0);
            }
        }
        let m = SegMask::from_logits_in(n, &l, r);
        if piccola {
            nuove.push(m);
        } else {
            nuove.insert(nuove.len() - 1, m);
        }
    }
    e.seg = nuove;
}

/// The outline of what `e` takes, in pieces, and its middle, on the photo as the camera turned
/// it; `aspetto` is that photo's width over its height.
#[must_use]
pub fn bordo(e: &Erase, aspetto: f64) -> (Vec<[Point; 2]>, Option<Point>) {
    const K: usize = 200;
    let (w, h) = (aspetto * 1000.0, 1000.0);
    let Some(z) = estensione(e, w, h) else {
        return (Vec::new(), None);
    };
    let z = [
        z[0] - 0.05 * (z[2] - z[0]),
        z[1] - 0.05 * (z[3] - z[1]),
        z[2] + 0.05 * (z[2] - z[0]),
        z[3] + 0.05 * (z[3] - z[1]),
    ];
    let c = copre(e, z, K, w, h);
    let v: Vec<f32> = c.iter().map(|b| f32::from(u8::from(*b)) - 0.5).collect();
    // Rounded: the grid's steps would show.
    let v: Vec<f32> = (0..K * K)
        .map(|i| {
            let (x, y) = (i % K, i / K);
            let (mut s, mut n) = (0.0, 0.0);
            for b in y.saturating_sub(2)..=(y + 2).min(K - 1) {
                for a in x.saturating_sub(2)..=(x + 2).min(K - 1) {
                    s += v[b * K + a];
                    n += 1.0;
                }
            }
            s / n
        })
        .collect();
    let posto = |x: f64, y: f64| {
        Point::new(
            z[0] + (z[2] - z[0]) * (x + 0.5) / K as f64,
            z[1] + (z[3] - z[1]) * (y + 0.5) / K as f64,
        )
    };
    let mut pezzi = Vec::new();
    for y in 0..K - 1 {
        for x in 0..K - 1 {
            let g = |a: usize, b: usize| f64::from(v[(y + b) * K + x + a]);
            let (a, b, c, d) = (g(0, 0), g(1, 0), g(0, 1), g(1, 1));
            let t = |p: f64, q: f64| p / (p - q);
            let (fx, fy) = (x as f64, y as f64);
            let mut tagli = Vec::new();
            if (a > 0.0) != (b > 0.0) {
                tagli.push(posto(fx + t(a, b), fy));
            }
            if (b > 0.0) != (d > 0.0) {
                tagli.push(posto(fx + 1.0, fy + t(b, d)));
            }
            if (c > 0.0) != (d > 0.0) {
                tagli.push(posto(fx + t(c, d), fy + 1.0));
            }
            if (a > 0.0) != (c > 0.0) {
                tagli.push(posto(fx, fy + t(a, c)));
            }
            pezzi.extend(tagli.as_chunks::<2>().0);
        }
    }
    // The covered cell nearest to the middle of them all: always on the thing.
    let dentro = || (0..K * K).filter(|i| c[*i]);
    let n = dentro().count().max(1);
    let (mx, my) = dentro().fold((0, 0), |(a, b), i| (a + i % K, b + i / K));
    let (mx, my) = ((mx / n) as f64, (my / n) as f64);
    let centro = dentro()
        .map(|i| ((i % K) as f64, (i / K) as f64))
        .min_by(|a, b| {
            let d = |p: &(f64, f64)| (p.0 - mx).hypot(p.1 - my);
            d(a).total_cmp(&d(b))
        })
        .map(|(x, y)| posto(x, y));
    (pezzi, centro)
}

/// Whether `e` takes the point `p` of a photo `aspetto` wide for its height.
#[must_use]
pub fn prende(e: &Erase, p: Point, aspetto: f64) -> bool {
    let d = 1e-6;
    copre(
        e,
        [p.x - d, p.y - d, p.x + d, p.y + d],
        1,
        aspetto * 1000.0,
        1000.0,
    )[0]
}

/// How far (`x`, `y`) is from the line through `v`.
fn dalla_linea(v: &[(f64, f64)], x: f64, y: f64) -> f64 {
    if let [(a, b)] = v {
        return (x - a).hypot(y - b);
    }
    v.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx * dx + dy * dy;
            let t = if l > 0.0 {
                (((x - a.0) * dx + (y - a.1) * dy) / l).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
        })
        .fold(f64::INFINITY, f64::min)
}

/// What is erased, on a grid of `n × n` over `z`.
fn copre(e: &Erase, z: [f64; 4], n: usize, w: f64, h: f64) -> Vec<bool> {
    let lungo = w.max(h);
    let linee: Vec<(Vec<(f64, f64)>, f64)> = e
        .strokes
        .iter()
        .filter(|s| !s.points.is_empty())
        .map(|s| {
            let v = s.points.iter().map(|p| (p.x * w, p.y * h)).collect();
            (v, s.size * lungo)
        })
        .collect();
    let griglie: Vec<(usize, [f64; 4], Vec<f32>)> = e
        .seg
        .iter()
        .filter_map(|s| Some((s.side as usize, s.bounds()?, s.logits()?)))
        .collect();
    (0..n * n)
        .into_par_iter()
        .map(|i| {
            let x = z[0] + (z[2] - z[0]) * ((i % n) as f64 + 0.5) / n as f64;
            let y = z[1] + (z[3] - z[1]) * ((i / n) as f64 + 0.5) / n as f64;
            if linee
                .iter()
                .any(|(v, r)| dalla_linea(v, x * w, y * h) <= *r)
            {
                return true;
            }
            // The closest look at it decides where it reaches.
            griglie
                .iter()
                .rev()
                .find(|(_, b, _)| x >= b[0] && x < b[2] && y >= b[1] && y < b[3])
                .is_some_and(|(k, b, l)| {
                    let a = ((x - b[0]) / (b[2] - b[0]) * *k as f64) as usize;
                    let c = ((y - b[1]) / (b[3] - b[1]) * *k as f64) as usize;
                    l[c.min(k - 1) * k + a.min(k - 1)] > 0.0
                })
        })
        .collect()
}

/// Rec.2020 to sRGB, linear, and back.
const A_SRGB: [[f32; 3]; 3] = [
    [1.6605, -0.5876, -0.0728],
    [-0.1246, 1.1329, -0.0083],
    [-0.0182, -0.1006, 1.1187],
];
const DA_SRGB: [[f32; 3]; 3] = [
    [0.6274, 0.3293, 0.0433],
    [0.0691, 0.9195, 0.0114],
    [0.0164, 0.0880, 0.8956],
];

fn per(m: &[[f32; 3]; 3], p: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2])
}

/// The part of the photo `e` is in.
fn estensione(e: &Erase, w: f64, h: f64) -> Option<[f64; 4]> {
    const K: usize = 256;
    let c = copre(e, [0.0, 0.0, 1.0, 1.0], K, w, h);
    let (mut a, mut b, mut c1, mut d) = (K, K, 0, 0);
    for (i, _) in c.iter().enumerate().filter(|(_, v)| **v) {
        (a, b) = (a.min(i % K), b.min(i / K));
        (c1, d) = (c1.max(i % K + 1), d.max(i / K + 1));
    }
    let k = K as f64;
    let (mut x0, mut y0, mut x1, mut y1) =
        (a as f64 / k, b as f64 / k, c1 as f64 / k, d as f64 / k);
    // What is smaller than a cell shows only in its points.
    for s in &e.strokes {
        let r = s.size * w.max(h);
        for p in &s.points {
            (x0, y0) = (x0.min(p.x - r / w), y0.min(p.y - r / h));
            (x1, y1) = (x1.max(p.x + r / w), y1.max(p.y + r / h));
        }
    }
    let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(1.0), y1.min(1.0));
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

pub(crate) fn a_srgb(p: [f32; 3]) -> [f32; 3] {
    per(&A_SRGB, p)
}

pub(crate) fn da_srgb(p: [f32; 3]) -> [f32; 3] {
    per(&DA_SRGB, p)
}

/// The square of the photo the model looks at: twice what is erased, never enlarged.
fn dintorni(e: &Erase, w: f64, h: f64) -> Option<[f64; 4]> {
    let [x0, y0, x1, y1] = estensione(e, w, h)?;
    let lato = (((x1 - x0) * w).max((y1 - y0) * h) * 2.0).max(N as f64);
    // As much of the photo as there is, without going out of it.
    let (lx, ly) = (lato.min(w), lato.min(h));
    let da = |a: f64, b: f64, l: f64, tutto: f64| {
        (((a + b) / 2.0 * tutto - l / 2.0).clamp(0.0, tutto - l) / tutto).max(0.0)
    };
    let (zx, zy) = (da(x0, x1, lx, w), da(y0, y1, ly, h));
    Some([zx, zy, (zx + lx / w).min(1.0), (zy + ly / h).min(1.0)])
}

/// `v` grown by `r` cells around.
fn allarga(v: &[bool], r: usize) -> Vec<bool> {
    let riga = |v: &[bool], passo: usize, via: usize| -> Vec<bool> {
        (0..N * N)
            .into_par_iter()
            .map(|i| {
                let k = i / passo % N;
                let da = k.saturating_sub(r);
                let a = (k + r).min(N - 1);
                (da..=a).any(|j| v[i + j * passo - k * passo])
            })
            .with_min_len(via)
            .collect()
    };
    let a = riga(v, 1, 4096);
    riga(&a, N, 4096)
}

fn sfuma(v: &[f32], r: usize) -> Vec<f32> {
    let riga = |v: &[f32], passo: usize| -> Vec<f32> {
        (0..N * N)
            .into_par_iter()
            .map(|i| {
                let k = i / passo % N;
                let (da, a) = (k.saturating_sub(r), (k + r).min(N - 1));
                (da..=a).map(|j| v[i + j * passo - k * passo]).sum::<f32>() / (a - da + 1) as f32
            })
            .collect()
    };
    riga(&riga(v, 1), N)
}

/// `e` taken away from `img`.
fn riempi(img: &Rgb32f, e: &Erase) -> Option<Toppa> {
    let (w, h) = (img.width as f64, img.height as f64);
    let z = dintorni(e, w, h)?;
    // Closed: a crumb of the thing left inside would grow into another one.
    let suo = {
        let v: Vec<bool> = allarga(&copre(e, z, N, w, h), 12)
            .into_iter()
            .map(|b| !b)
            .collect();
        let v: Vec<bool> = allarga(&v, 12).into_iter().map(|b| !b).collect();
        v
    };
    if !suo.contains(&true) {
        return None;
    }
    // Edges hold a trace of what goes: they go with it.
    let buco = allarga(&suo, 7);
    let peso = {
        let v: Vec<f32> = allarga(&suo, 4)
            .into_iter()
            .map(|b| f32::from(u8::from(b)))
            .collect();
        sfuma(&v, 3)
    };
    let vivo = campione(img, z);
    // To what a screen would show, as bright as the photos the model learnt from.
    let srgb: Vec<[f32; 3]> = vivo.iter().map(|p| per(&A_SRGB, *p)).collect();
    let mut luci: Vec<f32> = srgb
        .iter()
        .zip(&buco)
        .filter(|(_, b)| !**b)
        .map(|(p, _)| p[0].max(p[1]).max(p[2]))
        .collect();
    let cima = if luci.is_empty() {
        1.0
    } else {
        let i = (luci.len() - 1) * 99 / 100;
        *luci.select_nth_unstable_by(i, f32::total_cmp).1
    }
    .max(1e-4);
    let codifica = |v: f32| (v / cima * 0.9).clamp(0.0, 1.0).powf(1.0 / 2.2) * 2.0 - 1.0;
    let decodifica = |v: f32| ((v + 1.0) / 2.0).clamp(0.0, 1.0).powf(2.2) * cima / 0.9;
    let gira = |i: usize| {
        let (x, y) = (i % N, i / N);
        let x = if e.variant & 1 == 1 { N - 1 - x } else { x };
        let y = if e.variant & 2 == 2 { N - 1 - y } else { y };
        y * N + x
    };
    let mut dati = vec![0f32; 4 * N * N];
    for i in 0..N * N {
        let k = gira(i);
        dati[i] = if buco[k] { -0.5 } else { 0.5 };
        if !buco[k] {
            for c in 0..3 {
                dati[(c + 1) * N * N + i] = codifica(srgb[k][c]);
            }
        }
    }
    let o = rete_cancella().esegui(&dati)?;
    let o = o.first().filter(|o| o.len() == 3 * N * N)?;
    let visto = |p: [f32; 3]| p.map(|v| (codifica(v) + 1.0) / 2.0);
    let vivi = Vivezza::di(
        srgb.iter()
            .zip(&buco)
            .filter(|(_, b)| !**b)
            .map(|(p, _)| visto(*p)),
    );
    let mut px = vivo;
    for i in 0..N * N {
        let k = gira(i);
        if buco[k] {
            let p =
                vivi.limita([0, 1, 2].map(|c| ((o[c * N * N + i] + 1.0) / 2.0).clamp(0.0, 1.0)));
            let p = p.map(|v| decodifica(v * 2.0 - 1.0));
            px[k] = per(&DA_SRGB, p).map(|v| v.max(0.0));
        }
    }
    Some(Toppa { zona: z, px, peso })
}

/// How vivid each tint is around what is erased. The model at times makes up spots of a colour
/// nothing there has.
struct Vivezza([f32; Self::TINTE]);

impl Vivezza {
    const TINTE: usize = 12;

    /// Where `p` is around the wheel, 0…[`Self::TINTE`], and how far it is from grey.
    fn tinta(p: [f32; 3]) -> (f32, f32) {
        let (a, b) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        let c = a - b;
        let t = if c <= 0.0 {
            0.0
        } else if a == p[0] {
            ((p[1] - p[2]) / c).rem_euclid(6.0)
        } else if a == p[1] {
            (p[2] - p[0]) / c + 2.0
        } else {
            (p[0] - p[1]) / c + 4.0
        };
        (t * Self::TINTE as f32 / 6.0, c)
    }

    fn di(px: impl Iterator<Item = [f32; 3]>) -> Self {
        const PASSI: usize = 64;
        let mut conta = vec![[0usize; PASSI]; Self::TINTE];
        let mut tutti = 0;
        for p in px {
            let (t, c) = Self::tinta(p);
            conta[t as usize % Self::TINTE][((c * PASSI as f32) as usize).min(PASSI - 1)] += 1;
            tutti += 1;
        }
        // What only a few dots have does not count.
        let pochi = tutti / 2000 + 1;
        let max: [f32; Self::TINTE] = std::array::from_fn(|t| {
            let mut n = 0;
            (0..PASSI)
                .rev()
                .find(|c| {
                    n += conta[t][*c];
                    n > pochi
                })
                .map_or(0.0, |c| (c + 1) as f32 / PASSI as f32)
        });
        // A tint close to one that is there may be there too, but less.
        Self(std::array::from_fn(|t| {
            let n = Self::TINTE;
            max[t].max(max[(t + 1) % n].max(max[(t + n - 1) % n]) * 0.4)
        }))
    }

    /// `p`, no more vivid than what is around.
    fn limita(&self, p: [f32; 3]) -> [f32; 3] {
        let (t, c) = Self::tinta(p);
        let m = self.0[t as usize % Self::TINTE] + 0.06;
        if c <= m {
            return p;
        }
        let y = 0.3 * p[0] + 0.59 * p[1] + 0.11 * p[2];
        p.map(|v| y + (v - y) * m / c)
    }
}

/// The part `z` of `img` on `N × N`, averaged when it shrinks.
fn campione(img: &Rgb32f, z: [f64; 4]) -> Vec<[f32; 3]> {
    let (w, h) = (img.width as f64, img.height as f64);
    let (kx, ky) = ((z[2] - z[0]) * w / N as f64, (z[3] - z[1]) * h / N as f64);
    let (nx, ny) = ((kx.ceil() as usize).max(1), (ky.ceil() as usize).max(1));
    (0..N * N)
        .into_par_iter()
        .map(|i| {
            let mut s = [0f32; 3];
            for b in 0..ny {
                for a in 0..nx {
                    let x = z[0] * w + ((i % N) as f64 + (a as f64 + 0.5) / nx as f64) * kx;
                    let y = z[1] * h + ((i / N) as f64 + (b as f64 + 0.5) / ny as f64) * ky;
                    let p = bilineare(&img.data, img.width, img.height, x, y);
                    for c in 0..3 {
                        s[c] += p[c];
                    }
                }
            }
            s.map(|v| v / (nx * ny) as f32)
        })
        .collect()
}

/// The value at (`x`, `y`), in pixels from the corner.
pub(crate) fn bilineare(d: &[[f32; 3]], w: usize, h: usize, x: f64, y: f64) -> [f32; 3] {
    let x = (x - 0.5).clamp(0.0, (w - 1) as f64);
    let y = (y - 0.5).clamp(0.0, (h - 1) as f64);
    let (a, b) = (x as usize, y as usize);
    let (c, e) = ((a + 1).min(w - 1), (b + 1).min(h - 1));
    let (u, v) = ((x - a as f64) as f32, (y - b as f64) as f32);
    std::array::from_fn(|k| {
        (d[b * w + a][k] * (1.0 - u) + d[b * w + c][k] * u) * (1.0 - v)
            + (d[e * w + a][k] * (1.0 - u) + d[e * w + c][k] * u) * v
    })
}

impl Toppa {
    /// Puts it in `img`, whatever its size.
    fn metti(&self, img: &mut Rgb32f) {
        let (w, h) = (img.width, img.height);
        let z = self.zona;
        let (x0, y0) = (z[0] * w as f64, z[1] * h as f64);
        let (lx, ly) = ((z[2] - z[0]) * w as f64, (z[3] - z[1]) * h as f64);
        let (kx, ky) = (N as f64 / lx.max(1e-9), N as f64 / ly.max(1e-9));
        let (da_x, a_x) = (x0.floor() as usize, ((x0 + lx).ceil() as usize).min(w));
        let (da_y, a_y) = (y0.floor() as usize, ((y0 + ly).ceil() as usize).min(h));
        let grana = Grana::di(self, img, 1.0 / kx.max(ky));
        // Averaged where the photo is smaller than it.
        let n = (kx.max(ky).ceil() as usize).clamp(1, 8);
        let peso = |x: f64, y: f64| {
            let (x, y) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
            let (a, b) = ((x as usize).min(N - 1), (y as usize).min(N - 1));
            let (c, e) = ((a + 1).min(N - 1), (b + 1).min(N - 1));
            let (u, v) = (
                (x - a as f64).min(1.0) as f32,
                (y - b as f64).min(1.0) as f32,
            );
            let p = |x: usize, y: usize| self.peso[y * N + x];
            (p(a, b) * (1.0 - u) + p(c, b) * u) * (1.0 - v)
                + (p(a, e) * (1.0 - u) + p(c, e) * u) * v
        };
        img.data
            .par_chunks_mut(w)
            .enumerate()
            .skip(da_y)
            .take(a_y.saturating_sub(da_y))
            .for_each(|(y, riga)| {
                for (x, p) in riga.iter_mut().enumerate().take(a_x).skip(da_x) {
                    let (mut s, mut t) = ([0f32; 3], 0f32);
                    for b in 0..n {
                        for a in 0..n {
                            let q = (x as f64 + (a as f64 + 0.5) / n as f64 - x0) * kx;
                            let r = (y as f64 + (b as f64 + 0.5) / n as f64 - y0) * ky;
                            t += peso(q, r);
                            let v = bilineare(&self.px, N, N, q, r);
                            for c in 0..3 {
                                s[c] += v[c];
                            }
                        }
                    }
                    let k = 1.0 / (n * n) as f32;
                    let t = t * k;
                    if t <= 0.0 {
                        continue;
                    }
                    let g = grana.qui(x, y);
                    for c in 0..3 {
                        let nuovo = (s[c] * k * (1.0 + g)).max(0.0);
                        p[c] += (nuovo - p[c]) * t;
                    }
                }
            });
    }

    fn a_byte(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(48 + N * N * 7);
        v.extend(FIRMA);
        v.extend(self.zona.iter().flat_map(|z| z.to_le_bytes()));
        v.extend(self.peso.iter().map(|p| (p * 255.0).round() as u8));
        for p in &self.px {
            for c in p {
                v.extend(lightcraft_denoise_core::product::to_f16(*c).to_le_bytes());
            }
        }
        v
    }

    fn da_byte(v: &[u8]) -> Option<Self> {
        let v = v.strip_prefix(FIRMA)?;
        if v.len() != 32 + N * N * 7 {
            return None;
        }
        let (z, v) = v.split_at(32);
        let (peso, px) = v.split_at(N * N);
        let mut zona = [0f64; 4];
        for (a, b) in zona.iter_mut().zip(z.as_chunks::<8>().0) {
            *a = f64::from_le_bytes(*b);
        }
        let m: Vec<f32> = px
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| lightcraft_denoise_core::product::from_f16(u16::from_le_bytes([b[0], b[1]])))
            .collect();
        Some(Self {
            zona,
            px: m.as_chunks::<3>().0.to_vec(),
            peso: peso.iter().map(|p| f32::from(*p) / 255.0).collect(),
        })
    }
}

/// The photo's own fine texture, for fillings larger than the model draws: without it they would
/// be smoother than what is around them.
struct Grana {
    quanto: f32,
}

impl Grana {
    /// Measures it around `t`; `scala` is how many of the photo's pixels are in one of its own.
    fn di(t: &Toppa, img: &Rgb32f, scala: f64) -> Self {
        if scala < 1.25 {
            return Self { quanto: 0.0 };
        }
        let (w, h) = (img.width, img.height);
        let mut v: Vec<f32> = Vec::new();
        for i in (0..N * N).step_by(61) {
            if t.peso[i] > 0.0 {
                continue;
            }
            let x = ((t.zona[0] + (t.zona[2] - t.zona[0]) * (i % N) as f64 / N as f64) * w as f64)
                as usize;
            let y = ((t.zona[1] + (t.zona[3] - t.zona[1]) * (i / N) as f64 / N as f64) * h as f64)
                as usize;
            if x + 1 >= w || y + 1 >= h {
                continue;
            }
            let g = |x: usize, y: usize| img.data[y * w + x][1];
            let m = 0.25 * (g(x, y) + g(x + 1, y) + g(x, y + 1) + g(x + 1, y + 1));
            if m > 1e-4 {
                v.push((g(x, y) - g(x + 1, y) - g(x, y + 1) + g(x + 1, y + 1)).abs() / 2.0 / m);
            }
        }
        if v.is_empty() {
            return Self { quanto: 0.0 };
        }
        // The flatter half: noise, not edges.
        let i = v.len() * 2 / 5;
        let quanto = *v.select_nth_unstable_by(i, f32::total_cmp).1;
        Self {
            quanto: (quanto * 1.9).min(0.12),
        }
    }

    /// Always the same at the same place.
    fn qui(&self, x: usize, y: usize) -> f32 {
        if self.quanto <= 0.0 {
            return 0.0;
        }
        let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
        let mut s = 0.0;
        // Three together are close enough to a bell.
        for _ in 0..3 {
            h = (h ^ (h >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            s += (h >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        s * 2.0 * self.quanto
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    fn foto(nome: &str) -> Foto {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/foto")
            .join(nome);
        crate::carica(&p, usize::MAX).expect("opens")
    }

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
                per(&A_SRGB, *p).map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8)
            })
            .collect();
        e.write_header()
            .and_then(|mut w| w.write_image_data(&px))
            .expect("png");
    }

    #[test]
    fn an_erased_thing_is_filled_and_nothing_else_changes() {
        let f = foto("razzo.jpg");
        let (w, h) = (f.sorgente.width, f.sorgente.height);
        eprintln!("MIS {w}x{h}");
        let riga = |x: f64, y0: f64, y1: f64, r: f64| EraseStroke {
            points: vec![Point::new(x, y0), Point::new(x, y1)],
            size: r,
        };
        let mut s = DevelopSettings::default();
        s.erase.push(Erase {
            strokes: vec![riga(0.505, 0.29, 0.97, 0.05)],
            ..Erase::default()
        });
        assert!(!pronta(&f.percorso, &s));
        assert!(Arc::ptr_eq(&f.quadro(&s), &f.sorgente), "not made yet");
        let t = std::time::Instant::now();
        assicura(&f, &s).expect("filled");
        eprintln!("MIS made in {:.1} s", t.elapsed().as_secs_f32());
        assert!(pronta(&f.percorso, &s));
        let q = f.quadro(&s);
        assert!(Arc::ptr_eq(&q, &f.quadro(&s)), "put together once");
        salva("cancella-1.png", &q);
        let a = |i: &Rgb32f, x: f64, y: f64| {
            i.data[(y * h as f64) as usize * w + (x * w as f64) as usize]
        };
        // The rocket was there; now it is as the sky beside it.
        let (razzo, cielo) = (a(&f.sorgente, 0.505, 0.5), a(&f.sorgente, 0.6, 0.5));
        let ora = a(&q, 0.505, 0.5);
        eprintln!("MIS rocket {razzo:?} sky {cielo:?} now {ora:?}");
        let d = |a: [f32; 3], b: [f32; 3]| (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f32>();
        assert!(d(ora, cielo) < 0.25 * d(razzo, cielo));
        for (x, y) in [(0.1, 0.1), (0.3, 0.6), (0.9, 0.9), (0.7, 0.3)] {
            assert_eq!(a(&q, x, y), a(&f.sorgente, x, y), "touched at {x} {y}");
        }
        // Another one is another one, and the disk gives back the same.
        let primo = trovata(chiavi(&f.percorso, &s.erase)[0]).expect("there");
        s.erase[0].variant = 1;
        assert!(!pronta(&f.percorso, &s));
        assicura(&f, &s).expect("filled");
        salva("cancella-2.png", &f.quadro(&s));
        let secondo = trovata(chiavi(&f.percorso, &s.erase)[0]).expect("there");
        assert!(primo.px != secondo.px);
        let r = Toppa::da_byte(&primo.a_byte()).expect("reads back");
        assert_eq!(r.zona, primo.zona);
        assert!(Toppa::da_byte(&primo.a_byte()[..999]).is_none());
        assert!(
            r.px.iter()
                .zip(&primo.px)
                .all(|(a, b)| (0..3).all(|c| (a[c] - b[c]).abs() < 1e-3 + b[c] * 1e-3))
        );
        // On a smaller copy too.
        let mut piccola = (*f.sorgente).clone();
        piccola = lightcraft_raster::resample::resize(
            &piccola,
            w / 4,
            h / 4,
            lightcraft_raster::resample::Filter::Box,
        );
        r.metti(&mut piccola);
        let p = piccola.data[(h / 8) * (w / 4) + (0.505 * (w / 4) as f64) as usize];
        assert!(d(p, cielo) < 0.2 * d(razzo, cielo), "{p:?}");

        // The whole thing at a touch.
        let e = al_tocco(&f, Point::new(0.505, 0.5), true).expect("something is there");
        assert!(prende(&e, Point::new(0.505, 0.5), w as f64 / h as f64));
        assert!(!prende(&e, Point::new(0.2, 0.2), w as f64 / h as f64));
        let (pezzi, centro) = bordo(&e, w as f64 / h as f64);
        let centro = centro.expect("a middle");
        assert!(pezzi.len() > 100 && (centro.x - 0.505).abs() < 0.05);
        s.erase = vec![e];
        assicura(&f, &s).expect("filled");
        salva("cancella-3.png", &f.quadro(&s));
    }

    #[test]
    fn no_colour_that_is_not_around() {
        let prato = (0..4000).map(|i| [0.5, 0.42, 0.3 + (i % 10) as f32 * 0.01]);
        let v = Vivezza::di(prato);
        let bruno = [0.45, 0.38, 0.27];
        assert_eq!(v.limita(bruno), bruno);
        let p = v.limita([0.9, 0.05, 0.1]);
        assert!(p[0] - p[1] < 0.3, "{p:?}");
        let v = Vivezza::di((0..4000).map(|i| [0.9, 0.05, 0.1 + (i % 3) as f32 * 0.01]));
        assert_eq!(v.limita([0.9, 0.05, 0.1]), [0.9, 0.05, 0.1]);
    }

    /// Things erased with their shadow from the photos of `KROMA_OMBRE` (`file@x,y`, one after
    /// another with `;`): to be looked at, in `KROMA_VEDI`.
    #[test]
    fn shadows_for_the_eye() {
        let (Ok(foto), Some(v)) = (std::env::var("KROMA_OMBRE"), std::env::var_os("KROMA_VEDI"))
        else {
            return;
        };
        let _ = crate::acceleratore::tests::pronto();
        for (n, f) in foto.split(';').enumerate() {
            let (f, p) = f.split_once('@').expect("file@x,y");
            let (x, y) = p.split_once(',').expect("x,y");
            let p = Point::new(x.parse().expect("x"), y.parse().expect("y"));
            let f = crate::carica(Path::new(f), usize::MAX).expect("opens");
            let (w, h) = (f.sorgente.width, f.sorgente.height);
            let salva = |nome: &str, i: &Rgb32f| {
                let req = crate::RenderRequest::fit(w.min(900), h.min(900));
                let i = crate::immagine(
                    &Arc::new(i.clone()),
                    &f.info,
                    &DevelopSettings::default(),
                    &req,
                );
                let px: Vec<u8> = i.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
                let o = std::fs::File::create(Path::new(&v).join(nome)).expect("file");
                let mut e = png::Encoder::new(o, i.width as u32, i.height as u32);
                e.set_color(png::ColorType::Rgb);
                let mut e = e.write_header().expect("header");
                e.write_image_data(&px).expect("pixels");
            };
            for ombra in [false, true] {
                let Some(e) = al_tocco(&f, p, ombra) else {
                    eprintln!("MIS {n}: nothing there");
                    continue;
                };
                let c = copre(&e, [0.0, 0.0, 1.0, 1.0], 400, w as f64, h as f64);
                let mut presa = (*f.sorgente).clone();
                for (i, q) in presa.data.iter_mut().enumerate() {
                    if c[(i / w * 400 / h) * 400 + i % w * 400 / w] {
                        *q = [q[0] * 0.5 + 0.5, q[1] * 0.5, q[2] * 0.5];
                    }
                }
                let quante = c.iter().filter(|c| **c).count();
                eprintln!("MIS {n} shadow {ombra}: {quante} cells");
                salva(&format!("ombra-{n}-{}-presa.png", u8::from(ombra)), &presa);
                let t = riempi(&f.sorgente, &e).expect("fills");
                let mut i = (*f.sorgente).clone();
                t.metti(&mut i);
                salva(&format!("ombra-{n}-{}-via.png", u8::from(ombra)), &i);
            }
        }
    }
}
