//! The look of one photo given to another: how its light is spread and how its darks, middles
//! and lights are tinted, turned into ordinary curves and saturation that can be changed after.
//! What the photo is of does not count: only colours close to grey tell the tint.

use crate::{DevelopSettings, Foto, RenderRequest, Rgba8, sidecar};
use lightcraft_develop::{ToneCurve, Treatment};
use lightcraft_geom::Point;
use std::path::Path;

/// Long side the photos are compared at.
pub const LATO: usize = 220;
/// Shares of the picture darker than the points of the light curve.
const QUOTE: [f64; 6] = [0.02, 0.15, 0.35, 0.6, 0.85, 0.98];
/// How far the light goes towards the other photo's: all the way, it would copy its subject too.
const LUCE: f64 = 0.8;
/// Darks, middles and lights: where the tint is read and given.
const ZONE: [f64; 3] = [0.2, 0.5, 0.8];
/// The strongest tint given.
const TINTA_MAX: f64 = 0.16;
/// Under this the photo has no colours.
const GRIGIA: f64 = 0.008;

/// What makes a photo's look.
#[derive(Clone, Debug, PartialEq)]
pub struct Aspetto {
    luce: [f64; 6],
    tinta: [[f64; 3]; 3],
    colore: f64,
}

impl Aspetto {
    /// The look as plain numbers: six points of light, how coloured it is, the tint of its middles.
    pub(crate) fn numeri(&self) -> Vec<f64> {
        let mut v = self.luce.to_vec();
        v.push(self.colore);
        v.extend(self.tinta[1]);
        v
    }
}

fn luma(p: [f64; 3]) -> f64 {
    p[0].mul_add(0.2126, p[1].mul_add(0.7152, p[2] * 0.0722))
}

/// Reads the look of a picture. `None` when it is empty.
#[must_use]
pub fn aspetto(img: &Rgba8) -> Option<Aspetto> {
    if img.data.is_empty() {
        return None;
    }
    let mut luci = Vec::with_capacity(img.data.len());
    let mut somme = [[0.0; 3]; 3];
    let mut pesi = [0.0; 3];
    let mut colore = 0.0;
    for p in &img.data {
        let p = [p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0);
        let l = luma(p);
        let croma = p.iter().copied().fold(0.0, f64::max) - p.iter().copied().fold(1.0, f64::min);
        luci.push(l);
        colore += croma;
        let grigio = (-(croma / 0.16).powi(2)).exp();
        for (z, su) in ZONE.iter().enumerate() {
            let q = (1.0 - (l - su).abs() / 0.3).max(0.0) * grigio;
            pesi[z] += q;
            for k in 0..3 {
                somme[z][k] += q * (p[k] - l);
            }
        }
    }
    luci.sort_by(f64::total_cmp);
    let n = luci.len();
    // Too little of a tone says nothing: a small share of the picture counts as grey there.
    let fondo = n as f64 * 0.004;
    let tinta = std::array::from_fn(|z| std::array::from_fn(|k| somme[z][k] / (pesi[z] + fondo)));
    Some(Aspetto {
        luce: QUOTE.map(|q| luci[((n - 1) as f64 * q) as usize]),
        tinta,
        colore: colore / n as f64,
    })
}

/// Reads the look of the photo at `p`, with its own edits.
///
/// # Errors
/// The photo cannot be read.
pub fn di(p: &Path) -> Result<Aspetto, String> {
    let salvate = sidecar::leggi(&sidecar::percorso(p))
        .ok()
        .flatten()
        .map(|s| s.impostazioni);
    let foto = match &salvate {
        Some(s) => crate::carica_per(p, LATO * 3, s),
        None => crate::carica(p, LATO * 3),
    }
    .map_err(|e| e.to_string())?;
    let s = salvate.unwrap_or_else(|| foto.impostazioni_iniziali());
    aspetto(&prova(&foto, &s)).ok_or_else(|| "empty".to_owned())
}

pub(crate) fn prova(foto: &Foto, s: &DevelopSettings) -> Rgba8 {
    crate::sulla_cpu(foto, s, &RenderRequest::fit(LATO, LATO))
}

/// Points that always rise, no steeper and no flatter than a photo bears.
fn curva(x: &[f64; 6], y: &[f64; 6]) -> Vec<Point> {
    // A dark that is never quite black, a light that is never quite white: the faded look.
    let nero = (y[0] - x[0]).clamp(0.0, 0.2);
    let bianco = 1.0 + (y[5] - x[5]).clamp(-0.25, 0.0) * 0.8;
    let mut v = vec![Point { x: 0.0, y: nero }];
    for (x, y) in x.iter().zip(y) {
        let u = v[v.len() - 1];
        let dx = x - u.x;
        if dx < 0.05 || *x > 0.95 {
            continue;
        }
        let y = y.clamp(u.y + dx * 0.25, u.y + dx * 2.6);
        v.push(Point {
            x: *x,
            y: y.min(bianco - 0.02),
        });
    }
    v.push(Point { x: 1.0, y: bianco });
    v
}

/// `s` with the look `come` in place of its curves and saturation. Slow: call it on a worker.
#[must_use]
pub fn dai(foto: &Foto, s: &DevelopSettings, come: &Aspetto) -> DevelopSettings {
    let mut s = s.clone();
    s.curve = ToneCurve::default();
    s.color.saturation = 0.0;
    let grigia = come.colore < GRIGIA;
    s.treatment = if grigia {
        Treatment::Bw
    } else {
        Treatment::Color
    };
    let Some(prima) = aspetto(&prova(foto, &s)) else {
        return s;
    };
    let mete: [f64; 6] =
        std::array::from_fn(|i| prima.luce[i] + (come.luce[i] - prima.luce[i]) * LUCE);
    // What the curve gives is not exactly what is asked for: it is corrected by what comes out.
    let mut y = mete;
    let mut tinta = [[0.0; 3]; 3];
    let mut sat = 0.0;
    for giro in 0..5 {
        s.curve.master = curva(&prima.luce, &y);
        let Some(ora) = aspetto(&prova(foto, &s)) else {
            break;
        };
        for i in 0..6 {
            y[i] = (y[i] + (mete[i] - ora.luce[i]) * 0.7).clamp(0.0, 1.0);
        }
        if giro == 0 {
            continue;
        }
        for z in 0..3 {
            for k in 0..3 {
                tinta[z][k] = (tinta[z][k] + (come.tinta[z][k] - ora.tinta[z][k]) * 0.8)
                    .clamp(-TINTA_MAX, TINTA_MAX);
            }
        }
        if !grigia {
            // Half of the way: a photo of grey stones is not to be made as vivid as one of flowers.
            let r = (come.colore / ora.colore.max(0.02)).clamp(0.4, 2.5);
            sat = f64::clamp(sat + r.ln() * 18.0 / f64::from(giro), -45.0, 35.0);
            s.color.saturation = sat.round();
        }
        for (k, c) in [&mut s.curve.red, &mut s.curve.green, &mut s.curve.blue]
            .into_iter()
            .enumerate()
        {
            *c = vec![Point {
                x: 0.0,
                y: (tinta[0][k] * 0.4).max(0.0),
            }];
            c.extend(ZONE.iter().zip(&tinta).map(|(x, t)| Point {
                x: *x,
                y: (x + t[k]).clamp(0.02, 0.98),
            }));
            c.push(Point {
                x: 1.0,
                y: 1.0 + (tinta[2][k] * 0.4).min(0.0),
            });
        }
    }
    s.curve.master = curva(&prima.luce, &y);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apri(n: &str) -> Foto {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/foto")
            .join(n);
        crate::carica(&p, LATO * 3).expect("photo")
    }

    fn lontani(a: &Aspetto, b: &Aspetto) -> (f64, f64) {
        let l = a.luce.iter().zip(&b.luce).map(|(a, b)| (a - b).abs());
        let t = a.tinta.iter().flatten().zip(b.tinta.iter().flatten());
        (l.sum::<f64>() / 6.0, t.map(|(a, b)| (a - b).abs()).sum())
    }

    #[test]
    fn a_look_goes_from_one_photo_to_another() {
        let (a, r) = (apri("astronauta.jpg"), apri("razzo.jpg"));
        // Faded, with warm lights and cold darks.
        let mut s = DevelopSettings::default();
        s.curve.master = [(0.0, 0.12), (0.5, 0.55), (1.0, 0.92)]
            .map(|(x, y)| Point { x, y })
            .to_vec();
        s.curve.blue = [(0.0, 0.08), (0.25, 0.3), (0.75, 0.64), (1.0, 0.9)]
            .map(|(x, y)| Point { x, y })
            .to_vec();
        let base = DevelopSettings::default();
        let voluto = aspetto(&prova(&a, &s)).expect("look");
        for (f, nome) in [(&a, "the same photo"), (&r, "another")] {
            let prima = aspetto(&prova(f, &base)).expect("look");
            let dato = dai(f, &base, &voluto);
            let dopo = aspetto(&prova(f, &dato)).expect("look");
            let ((l0, t0), (l1, t1)) = (lontani(&prima, &voluto), lontani(&dopo, &voluto));
            eprintln!("{nome}: light {l0:.3} -> {l1:.3}, tint {t0:.3} -> {t1:.3}");
            assert!(l1 < l0 * 0.55, "{nome}: light");
            assert!(t1 < t0 * 0.6, "{nome}: tint");
            for w in dato.curve.master.windows(2) {
                assert!(
                    w[1].x > w[0].x && w[1].y > w[0].y,
                    "{:?}",
                    dato.curve.master
                );
            }
        }
        // Black and white goes too.
        let s = DevelopSettings {
            treatment: Treatment::Bw,
            ..DevelopSettings::default()
        };
        let grigio = aspetto(&prova(&a, &s)).expect("look");
        assert_eq!(dai(&r, &base, &grigio).treatment, Treatment::Bw);
    }
}
