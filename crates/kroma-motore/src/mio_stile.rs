//! The user's own style, learnt from the photos they have already developed: for each control, how
//! they set it and how that follows from the photo (a dark one is opened, a dull one coloured).
//! What comes out are ordinary settings, to be changed as any other. Nothing leaves the device.

use crate::{DevelopSettings, Foto, controls, sidecar, stile};
use lightcraft_develop::{Profile, Treatment, WbMode};
use lightcraft_geom::Point;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Fewer photos than this teach nothing.
pub const MINIME: usize = 8;
/// The most looked at, the newest first: tastes change.
pub const MASSIME: usize = 80;

/// The controls learnt. Crop, masks, lens and noise belong to a photo, not to a style.
const CONTROLLI: &[&str] = &[
    "light.exposure",
    "light.contrast",
    "light.highlights",
    "light.shadows",
    "light.whites",
    "light.blacks",
    "curve.highlights",
    "curve.lights",
    "curve.darks",
    "curve.shadows",
    "color.vibrance",
    "color.saturation",
    "effects.texture",
    "effects.clarity",
    "effects.dehaze",
    "vignette.amount",
    "grain.amount",
    "zones.shadows",
    "zones.midtones",
    "zones.highlights",
    "mixer.red.hue",
    "mixer.red.sat",
    "mixer.red.lum",
    "mixer.orange.hue",
    "mixer.orange.sat",
    "mixer.orange.lum",
    "mixer.yellow.hue",
    "mixer.yellow.sat",
    "mixer.yellow.lum",
    "mixer.green.hue",
    "mixer.green.sat",
    "mixer.green.lum",
    "mixer.aqua.hue",
    "mixer.aqua.sat",
    "mixer.aqua.lum",
    "mixer.blue.hue",
    "mixer.blue.sat",
    "mixer.blue.lum",
    "mixer.purple.hue",
    "mixer.purple.sat",
    "mixer.purple.lum",
    "mixer.magenta.hue",
    "mixer.magenta.sat",
    "mixer.magenta.lum",
    "grading.shadows.lum",
    "grading.midtones.lum",
    "grading.highlights.lum",
    "grading.global.lum",
];
/// Colour wheels: a hue turns, so they are learnt as a point on the wheel.
const RUOTE: [&str; 4] = ["shadows", "midtones", "highlights", "global"];
/// Where the point curve is read.
const CURVA: usize = 9;
/// White balance (warmer in mired, magenta), after the controls, the wheels and the curve.
const BIANCO: usize = CONTROLLI.len() + RUOTE.len() * 2 + CURVA;
const VALORI: usize = BIANCO + 2;

/// A photo developed by the user: what it was like, and what they did.
#[derive(Clone, Debug)]
struct Esempio {
    tratti: Vec<f64>,
    valori: Vec<f64>,
    profilo: Profile,
    bianco_nero: bool,
}

/// How a value follows from the photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Regola {
    quale: usize,
    media: f64,
    pesi: Vec<f64>,
    /// The values the user gave: nothing outside them is proposed.
    limiti: (f64, f64),
}

/// A style learnt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MioStile {
    /// From how many photos.
    pub foto: usize,
    centro: Vec<f64>,
    scarto: Vec<f64>,
    regole: Vec<Regola>,
    profilo: Option<Profile>,
    bianco_nero: bool,
}

/// What the photo is like before any edit.
fn tratti(foto: &Foto) -> Option<Vec<f64>> {
    let mut v = stile::aspetto(&stile::prova(foto, &foto.impostazioni_iniziali()))?.numeri();
    v.push(f64::from(foto.meta.iso.unwrap_or(100).max(25)).log2());
    Some(v)
}

fn curva(v: &[Point], x: f64) -> f64 {
    let Some(i) = v.iter().position(|p| p.x >= x) else {
        return v.last().map_or(x, |p| p.y);
    };
    if i == 0 {
        return v[0].y;
    }
    let (a, b) = (v[i - 1], v[i]);
    a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x).max(1e-9)
}

fn leggi(foto: &Foto, s: &DevelopSettings) -> Vec<f64> {
    let g = |id: &str| controls::get(s, id).unwrap_or(0.0);
    let mut v: Vec<f64> = CONTROLLI.iter().map(|id| g(id)).collect();
    for r in RUOTE {
        let a = g(&format!("grading.{r}.hue")).to_radians();
        let q = g(&format!("grading.{r}.sat"));
        v.extend([q * a.cos(), q * a.sin()]);
    }
    v.extend((0..CURVA).map(|i| {
        let x = i as f64 / (CURVA - 1) as f64;
        curva(&s.curve.master, x) - x
    }));
    // From the camera's own white, so that it means the same on every photo.
    if s.wb.mode == WbMode::AsShot || !foto.bianco_in_kelvin() {
        v.extend([0.0, 0.0]);
    } else {
        v.extend([
            1e6 / foto.info.as_shot_temp.max(1000.0) - 1e6 / s.wb.temp.max(1000.0),
            s.wb.tint - foto.info.as_shot_tint,
        ]);
    }
    v
}

fn esempio(p: &Path) -> Option<Esempio> {
    let s = sidecar::leggi(&sidecar::percorso(p))
        .ok()
        .flatten()?
        .impostazioni;
    let foto = crate::carica_per(p, stile::LATO * 3, &s).ok()?;
    let valori = leggi(&foto, &s);
    let iniziali = foto.impostazioni_iniziali();
    // Only cropped or cleaned: it says nothing of the style.
    if valori == leggi(&foto, &iniziali) && s.treatment == iniziali.treatment {
        return None;
    }
    Some(Esempio {
        tratti: tratti(&foto)?,
        valori,
        profilo: s.profile,
        bianco_nero: s.treatment == Treatment::Bw,
    })
}

/// Learns from the developed photos among `foto` (the newest first). `avanza` is told how many of
/// how many were read, and stops it by answering `false`. Slow: call it on a worker.
///
/// # Errors
/// How many useful photos there were, when they are fewer than [`MINIME`]; `None` if stopped.
pub fn impara(
    foto: &[PathBuf],
    avanza: impl Fn(usize, usize) -> bool + Sync,
) -> Result<MioStile, Option<usize>> {
    use rayon::prelude::*;
    let sviluppate: Vec<&PathBuf> = foto
        .iter()
        .filter(|p| sidecar::percorso(p).exists())
        .take(MASSIME)
        .collect();
    let fatte = AtomicUsize::new(0);
    let ferma = std::sync::atomic::AtomicBool::new(false);
    // A few at a time: each holds a whole RAW while it is read.
    let gruppi = sviluppate.len().div_ceil(3).max(1);
    let esempi: Vec<Esempio> = sviluppate
        .par_chunks(gruppi)
        .flat_map_iter(|g| {
            g.iter().filter_map(|p| {
                if ferma.load(Ordering::Relaxed) {
                    return None;
                }
                let e = esempio(p);
                let n = fatte.fetch_add(1, Ordering::Relaxed) + 1;
                if !avanza(n, sviluppate.len()) {
                    ferma.store(true, Ordering::Relaxed);
                }
                e
            })
        })
        .collect();
    if ferma.load(Ordering::Relaxed) {
        return Err(None);
    }
    dagli_esempi(&esempi).ok_or(Some(esempi.len()))
}

/// Solves `a · x = b`, symmetric and positive.
fn risolvi(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for i in 0..n {
        let p = a[i][i].max(1e-9);
        for j in i + 1..n {
            let k = a[j][i] / p;
            let riga = a[i].clone();
            for (x, y) in a[j].iter_mut().zip(&riga).skip(i) {
                *x -= k * y;
            }
            b[j] -= k * b[i];
        }
    }
    for i in (0..n).rev() {
        let resto: f64 = (i + 1..n).map(|j| a[i][j] * b[j]).sum();
        b[i] = (b[i] - resto) / a[i][i].max(1e-9);
    }
    b
}

/// How `y` follows from `x`, cautiously: with few photos the weights stay near nothing.
fn pesi(x: &[Vec<f64>], y: &[f64], salta: Option<usize>) -> (f64, Vec<f64>) {
    let d = x[0].len();
    let righe = || (0..x.len()).filter(|i| Some(*i) != salta);
    let n = righe().count() as f64;
    let media = righe().map(|i| y[i]).sum::<f64>() / n;
    let mut a = vec![vec![0.0; d]; d];
    let mut b = vec![0.0; d];
    for i in righe() {
        for r in 0..d {
            for c in 0..d {
                a[r][c] += x[i][r] * x[i][c];
            }
            b[r] += x[i][r] * (y[i] - media);
        }
    }
    for (r, riga) in a.iter_mut().enumerate() {
        riga[r] += 4.0;
    }
    (media, risolvi(a, b))
}

fn prevedi(media: f64, pesi: &[f64], x: &[f64]) -> f64 {
    media + pesi.iter().zip(x).map(|(p, x)| p * x).sum::<f64>()
}

fn dagli_esempi(e: &[Esempio]) -> Option<MioStile> {
    if e.len() < MINIME {
        return None;
    }
    let n = e.len() as f64;
    let d = e[0].tratti.len();
    let centro: Vec<f64> = (0..d)
        .map(|k| e.iter().map(|e| e.tratti[k]).sum::<f64>() / n)
        .collect();
    let scarto: Vec<f64> = (0..d)
        .map(|k| {
            let q = e
                .iter()
                .map(|e| (e.tratti[k] - centro[k]).powi(2))
                .sum::<f64>()
                / n;
            q.sqrt().max(0.01)
        })
        .collect();
    let x: Vec<Vec<f64>> = e
        .iter()
        .map(|e| normali(&e.tratti, &centro, &scarto))
        .collect();
    let mut regole = Vec::new();
    for quale in 0..VALORI {
        let y: Vec<f64> = e.iter().map(|e| e.valori[quale]).collect();
        // Used now and then: for those photos, not a habit.
        let usato = y.iter().filter(|v| v.abs() > 1e-3).count() as f64 / n;
        if usato < 0.35 {
            continue;
        }
        // Each photo guessed from the others: if the photo's look does not help, only the habit.
        let (mut con, mut senza) = (0.0, 0.0);
        for i in 0..e.len() {
            let (m, p) = pesi(&x, &y, Some(i));
            con += (prevedi(m, &p, &x[i]) - y[i]).powi(2);
            senza += (m - y[i]).powi(2);
        }
        let (media, mut p) = pesi(&x, &y, None);
        if con > senza * 0.95 {
            p.fill(0.0);
        }
        regole.push(Regola {
            quale,
            media,
            pesi: p,
            limiti: y
                .iter()
                .fold((f64::MAX, f64::MIN), |l, v| (l.0.min(*v), l.1.max(*v))),
        });
    }
    // The profile most of them have.
    let profilo = e
        .iter()
        .map(|a| (e.iter().filter(|b| b.profilo == a.profilo).count(), a))
        .max_by_key(|(n, _)| *n)
        .filter(|(n, _)| *n * 10 >= e.len() * 6)
        .map(|(_, a)| a.profilo.clone());
    let grigie = e.iter().filter(|e| e.bianco_nero).count();
    Some(MioStile {
        foto: e.len(),
        centro,
        scarto,
        regole,
        profilo,
        bianco_nero: grigie * 10 >= e.len() * 7,
    })
}

fn normali(tratti: &[f64], centro: &[f64], scarto: &[f64]) -> Vec<f64> {
    tratti
        .iter()
        .zip(centro)
        .zip(scarto)
        // A photo unlike all the others is not carried further than they go.
        .map(|((v, c), s)| ((v - c) / s).clamp(-2.5, 2.5))
        .collect()
}

impl MioStile {
    /// Reads a style kept with [`MioStile::salva`].
    #[must_use]
    pub fn carica(p: &Path) -> Option<Self> {
        let s: Self = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
        let d = s.centro.len();
        let sano = s.scarto.len() == d
            && s.regole
                .iter()
                .all(|r| r.quale < VALORI && r.pesi.len() == d);
        sano.then_some(s)
    }

    /// Keeps it in a file.
    ///
    /// # Errors
    /// When it cannot be written.
    pub fn salva(&self, p: &Path) -> std::io::Result<()> {
        std::fs::write(p, serde_json::to_vec(self)?)
    }

    fn valori(&self, tratti: &[f64]) -> Vec<Option<f64>> {
        let x = normali(tratti, &self.centro, &self.scarto);
        let mut v = vec![None; VALORI];
        for r in &self.regole {
            v[r.quale] = Some(prevedi(r.media, &r.pesi, &x).clamp(r.limiti.0, r.limiti.1));
        }
        v
    }

    /// `s` with the user's style for this photo in place of its light and colours; crop, masks,
    /// lens and detail stay. Slow: call it on a worker, with a small copy of the photo.
    #[must_use]
    pub fn dai(&self, foto: &Foto, s: &DevelopSettings) -> Option<DevelopSettings> {
        let v = self.valori(&tratti(foto)?);
        let mut s = s.clone();
        for (id, v) in CONTROLLI.iter().zip(&v) {
            let Some(c) = controls::find(id) else {
                continue;
            };
            let v = v.map_or(0.0, |v| (v / c.step).round() * c.step);
            controls::set(&mut s, id, v);
        }
        for (r, v) in RUOTE.iter().zip(v[CONTROLLI.len()..].as_chunks::<2>().0) {
            let (a, b) = (v[0].unwrap_or(0.0), v[1].unwrap_or(0.0));
            let hue = b.atan2(a).to_degrees().rem_euclid(360.0).round();
            let sat = a.hypot(b).round();
            controls::set(
                &mut s,
                &format!("grading.{r}.hue"),
                if sat > 0.0 { hue } else { 0.0 },
            );
            controls::set(&mut s, &format!("grading.{r}.sat"), sat);
        }
        let y: Vec<f64> = v[BIANCO - CURVA..BIANCO]
            .iter()
            .map(|v| v.unwrap_or(0.0))
            .collect();
        s.curve.master.clear();
        if y.iter().any(|d| d.abs() > 0.006) {
            let mut prima = 0.0;
            for (i, d) in y.iter().enumerate() {
                let x = i as f64 / (CURVA - 1) as f64;
                // It always rises.
                prima = (x + d).clamp(prima, 1.0);
                s.curve.master.push(Point { x, y: prima });
            }
        }
        if foto.bianco_in_kelvin()
            && let (Some(caldo), tinta) = (v[BIANCO], v[BIANCO + 1].unwrap_or(0.0))
        {
            lightcraft_pipeline::local::normalize_wb(&mut s, &foto.info);
            let mired = 1e6 / foto.info.as_shot_temp.max(1000.0) - caldo;
            s.wb.mode = WbMode::Custom;
            s.wb.temp = (1e6 / mired.max(20.0) / 50.0).round() * 50.0;
            s.wb.temp = s.wb.temp.clamp(2000.0, 50000.0);
            s.wb.tint = (foto.info.as_shot_tint + tinta)
                .round()
                .clamp(-150.0, 150.0);
        }
        if let Some(p) = &self.profilo {
            s.profile = p.clone();
        }
        s.treatment = if self.bianco_nero {
            Treatment::Bw
        } else {
            Treatment::Color
        };
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quale(id: &str) -> usize {
        CONTROLLI.iter().position(|c| *c == id).unwrap()
    }

    #[test]
    fn every_control_exists() {
        for id in CONTROLLI {
            assert!(controls::find(id).is_some(), "{id}");
        }
        for r in RUOTE {
            assert!(controls::find(&format!("grading.{r}.sat")).is_some());
        }
    }

    /// Someone who opens dark photos and darkens bright ones, always adds some contrast, and used
    /// texture once.
    #[test]
    fn habits_are_told_from_what_the_photo_asks_for() {
        let e: Vec<Esempio> = (0..20)
            .map(|i| {
                let luce = f64::from(i) / 20.0;
                let mut valori = vec![0.0; VALORI];
                valori[quale("light.exposure")] = (0.5 - luce) * 2.0;
                valori[quale("light.contrast")] = 20.0 + f64::from((i * 7) % 5);
                valori[quale("effects.texture")] = if i == 3 { 60.0 } else { 0.0 };
                Esempio {
                    tratti: vec![luce, f64::from((i * 13) % 7)],
                    valori,
                    profilo: Profile::default(),
                    bianco_nero: false,
                }
            })
            .collect();
        assert!(dagli_esempi(&e[..5]).is_none());
        let s = dagli_esempi(&e).unwrap();
        let scura = s.valori(&[0.1, 3.0]);
        let chiara = s.valori(&[0.9, 3.0]);
        let esp = quale("light.exposure");
        assert!((scura[esp].unwrap() - 0.8).abs() < 0.2, "{:?}", scura[esp]);
        assert!(
            (chiara[esp].unwrap() + 0.8).abs() < 0.2,
            "{:?}",
            chiara[esp]
        );
        let c = scura[quale("light.contrast")].unwrap();
        assert!((c - 22.0).abs() < 2.5, "{c}");
        assert_eq!(scura[quale("effects.texture")], None);
        // Kept and read back the same.
        let p = std::env::temp_dir().join(format!("kroma-stile-{}.json", std::process::id()));
        s.salva(&p).unwrap();
        assert_eq!(MioStile::carica(&p).unwrap(), s);
        std::fs::write(&p, "{}").unwrap();
        assert!(MioStile::carica(&p).is_none());
        std::fs::remove_file(&p).unwrap();
    }
}
