//! Who is in the photo without being what it is about: passers-by, to be erased.

use super::{Gente, Griglia, SICURO, TUTTA, Vista, Zona, rete_oggetti, soggetto};
use crate::cancella::Erase;

/// Side of what the detector sees.
const N: usize = 416;
/// Below this it is not sure enough.
const FIDUCIA: f32 = 0.42;
/// The same for who is small, [`PICCOLO`] of the photo: a cone or a sign looks like someone.
const FIDUCIA_PICCOLO: f32 = 0.56;
const PICCOLO: f64 = 0.08;
/// Erased in one go, at most.
const QUANTI: usize = 40;

/// Someone found: where, and how surely.
type Uno = (Zona, f32);

fn area(z: &Zona) -> f64 {
    (z[2] - z[0]).max(0.0) * (z[3] - z[1]).max(0.0)
}

fn comune(a: &Zona, b: &Zona) -> f64 {
    area(&[
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}

/// The people in the square of side `lato` pixels whose corner is at `x`, `y`.
fn guarda(v: &Vista, x: f64, y: f64, lato: f64) -> Option<Vec<Uno>> {
    let (w, h) = (v.w as f64, v.h as f64);
    let zona = [x / w, y / h, (x + lato) / w, (y + lato) / h];
    let px = v.ritaglia(zona, N, N);
    const MEDIA: [f32; 3] = [103.53, 116.28, 123.675];
    const PASSO: [f32; 3] = [57.375, 57.12, 58.395];
    let dati: Vec<f32> = (0..3)
        .flat_map(|c| px.iter().map(move |p| (p[c] * 255.0 - MEDIA[c]) / PASSO[c]))
        .collect();
    let out = rete_oggetti().esegui(&dati)?;
    let mut trovati = Vec::new();
    for (k, passo) in [8usize, 16, 32].into_iter().enumerate() {
        let (classi, lati) = (out.get(k)?, out.get(k + 3)?);
        let n = N / passo;
        for (i, (c, l)) in classi.chunks(80).zip(lati.chunks(32)).enumerate() {
            // The first of the eighty things it knows is a person.
            let sicuro = c[0];
            if sicuro < FIDUCIA || c[1..].iter().any(|altro| *altro > sicuro) {
                continue;
            }
            // How far each side is, as the mean of eight possible distances.
            let d: Vec<f64> = l
                .chunks(8)
                .map(|q| {
                    let e: Vec<f32> = q.iter().map(|v| v.exp()).collect();
                    let s: f32 = e.iter().sum();
                    let m: f32 = e.iter().enumerate().map(|(j, v)| j as f32 * v).sum();
                    f64::from(m / s) * passo as f64
                })
                .collect();
            let centro = |j: usize| j as f64 * passo as f64 + 0.5 * (passo as f64 - 1.0);
            let (cx, cy) = (centro(i % n), centro(i / n));
            let r = [cx - d[0], cy - d[1], cx + d[2], cy + d[3]];
            // Cut by a side that is not the photo's: another look has the whole of it.
            let k = lato / N as f64;
            let tagliato = (r[0] < 3.0 && x > 1.0)
                || (r[1] < 3.0 && y > 1.0)
                || (r[2] > N as f64 - 3.0 && x + lato < w - 1.0)
                || (r[3] > N as f64 - 3.0 && y + lato < h - 1.0);
            if tagliato {
                continue;
            }
            let z = [
                ((x + r[0] * k) / w).max(0.0),
                ((y + r[1] * k) / h).max(0.0),
                ((x + r[2] * k) / w).min(1.0),
                ((y + r[3] * k) / h).min(1.0),
            ];
            if area(&z) > 0.0 && (sicuro > FIDUCIA_PICCOLO || z[3] - z[1] > PICCOLO) {
                trovati.push((z, sicuro));
            }
        }
    }
    Some(trovati)
}

/// Everyone in the photo, one place each.
fn tutti(v: &Vista) -> Option<Vec<Uno>> {
    let (w, h) = (v.w as f64, v.h as f64);
    // The whole photo, then closer, in squares that share a third of their side.
    let mut t = guarda(v, (w - w.max(h)) / 2.0, (h - w.max(h)) / 2.0, w.max(h))?;
    let mut da_vicino = |parte: f64| {
        let lato = w.min(h) * parte;
        let passi = |l: f64| ((l - lato) / (lato * 0.66)).ceil().max(1.0) as usize;
        let (nx, ny) = (passi(w), passi(h));
        for j in 0..=ny {
            for i in 0..=nx {
                let x = (w - lato) * i as f64 / nx as f64;
                let y = (h - lato) * j as f64 / ny as f64;
                t.extend(guarda(v, x, y, lato)?);
            }
        }
        // Where there are small ones there may be smaller ones.
        Some(t.iter().filter(|(z, _)| z[3] - z[1] < 0.2).count() > 2)
    };
    if da_vicino(0.6)? {
        da_vicino(0.33)?;
    }
    t.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut unici: Vec<Uno> = Vec::new();
    for (z, s) in t {
        let gia = unici.iter().any(|(u, _)| {
            let c = comune(&z, u);
            c > 0.75 * area(&z).min(area(u)) || c > 0.45 * (area(&z) + area(u) - c)
        });
        if !gia {
            unici.push((z, s));
        }
    }
    Some(unici)
}

/// The part of `z` that `g` takes.
fn quota(g: &Griglia, z: &Zona) -> f64 {
    let n = g.lato;
    let (mut dentro, mut presi) = (0usize, 0usize);
    for (i, l) in g.l.iter().enumerate() {
        let (x, y) = punto(g, i % n, i / n);
        if x >= z[0] && x < z[2] && y >= z[1] && y < z[3] {
            dentro += 1;
            presi += usize::from(*l > 0.0);
        }
    }
    presi as f64 / dentro.max(1) as f64
}

/// Where the cell (`x`, `y`) of `g` is on the photo.
fn punto(g: &Griglia, x: usize, y: usize) -> (f64, f64) {
    let z = &g.zona;
    let n = g.lato as f64;
    (
        z[0] + (z[2] - z[0]) * (x as f64 + 0.5) / n,
        z[1] + (z[3] - z[1]) * (y as f64 + 0.5) / n,
    )
}

/// Whether those in `t` are not one group: further from each other than they are tall.
fn sparsi(v: &Vista, t: &[Uno]) -> bool {
    let k = v.h as f64 / v.w as f64;
    let larghi = t.iter().map(|(z, _)| {
        let a = (z[3] - z[1]) / 2.0;
        [z[0] - a * k, z[1] - a, z[2] + a * k, z[3] + a]
    });
    gruppi(larghi.collect()).len() > 1
}

/// Splits who is in the photo into who it is about, and the others.
fn dividi(v: &Vista, t: &[Uno]) -> (Vec<Zona>, Vec<Zona>) {
    let grande = t.iter().map(|(z, _)| area(z)).fold(0.0, f64::max);
    // All small and many, or here and there: it is about the place. A few together are a family.
    if t.len() > 2 && t.iter().all(|(z, _)| z[3] - z[1] < 0.25) && (t.len() > 4 || sparsi(v, t)) {
        return (Vec::new(), t.iter().map(|t| t.0).collect());
    }
    let tema = soggetto(v, TUTTA);
    let nel_tema: Vec<bool> = t
        .iter()
        .map(|(z, _)| tema.as_ref().is_some_and(|g| quota(g, z) > 0.35))
        .collect();
    let (mut suoi, mut altri) = (Vec::new(), Vec::new());
    for (i, (z, _)) in t.iter().enumerate() {
        let (a, alto) = (area(z), z[3] - z[1]);
        // One of many alike, all small, is not what the photo is about for standing out a little.
        let simili = t
            .iter()
            .zip(&nel_tema)
            .filter(|((u, _), n)| !**n && area(u) > 0.4 * a)
            .count();
        let spicca = nel_tema[i] && a > 0.2 * grande && (alto > 0.3 || simili < 3);
        let z = *z;
        if alto > 0.6 || (a > 0.45 * grande && alto > 0.3) || spicca {
            suoi.push(z);
        } else {
            altri.push(z);
        }
    }
    (suoi, altri)
}

/// Those who touch are taken together: what is behind them is made up once.
fn gruppi(altri: Vec<Zona>) -> Vec<(Zona, Vec<Zona>)> {
    let mut g: Vec<(Zona, Vec<Zona>)> = Vec::new();
    for z in altri {
        let (mut intorno, mut membri) = (z, vec![z]);
        while let Some(i) = g.iter().position(|(u, _)| comune(u, &intorno) > 0.0) {
            let (u, m) = g.swap_remove(i);
            intorno = [
                intorno[0].min(u[0]),
                intorno[1].min(u[1]),
                intorno[2].max(u[2]),
                intorno[3].max(u[3]),
            ];
            membri.extend(m);
        }
        g.push((intorno, membri));
    }
    g
}

/// The shape of the people in `membri`, all inside `intorno`.
fn sagoma(v: &Vista, intorno: &Zona, membri: &[Zona], suoi: &[Zona]) -> Option<Griglia> {
    // A square in pixels, with room around.
    let (w, h) = (v.w as f64, v.h as f64);
    let lato = ((intorno[2] - intorno[0]) * w).max((intorno[3] - intorno[1]) * h) * 0.65;
    let (cx, cy) = (
        (intorno[0] + intorno[2]) / 2.0,
        (intorno[1] + intorno[3]) / 2.0,
    );
    let (dx, dy) = (lato / w, lato / h);
    let zona = [
        (cx - dx).max(0.0),
        (cy - dy).max(0.0),
        (cx + dx).min(1.0),
        (cy + dy).min(1.0),
    ];
    let mut g = Gente::guarda(v, zona)?.persone();
    let n = g.lato;
    let mai = |x: f64, y: f64| {
        suoi.iter()
            .any(|z| x >= z[0] && x < z[2] && y >= z[1] && y < z[3])
    };
    let dentro = |z: &Zona, x: f64, y: f64, agio: f64| {
        let (a, b) = ((z[2] - z[0]) * agio, (z[3] - z[1]) * agio);
        x >= z[0] - a && x < z[2] + a && y >= z[1] - b && y < z[3] + b
    };
    for z in membri {
        // Too small or too dark for its shape to be seen whole: an oval as large as they are.
        if quota(&g, z) < 0.35 {
            for i in 0..n * n {
                let (x, y) = punto(&g, i % n, i / n);
                let u = (x - (z[0] + z[2]) / 2.0) / (z[2] - z[0]) * 2.0;
                let k = (y - (z[1] + z[3]) / 2.0) / (z[3] - z[1]) * 2.0;
                let d = 1.0 - (u.powi(4) + k.powi(4));
                g.l[i] = g.l[i].max(((d * 20.0) as f32).clamp(-SICURO, SICURO));
            }
        }
    }
    for i in 0..n * n {
        let (x, y) = punto(&g, i % n, i / n);
        if mai(x, y) || !membri.iter().any(|z| dentro(z, x, y, 0.08)) {
            g.l[i] = -SICURO;
        }
    }
    g.l.iter().any(|l| *l > 0.0).then_some(g)
}

/// The passers-by in the photo, ready to be erased, the largest first. A few seconds: on a worker.
#[must_use]
pub fn passanti(v: &Vista) -> Vec<Erase> {
    let Some(t) = tutti(v) else {
        return Vec::new();
    };
    let (suoi, altri) = dividi(v, &t);
    let mut g = gruppi(altri);
    g.sort_by(|a, b| area(&b.0).total_cmp(&area(&a.0)));
    g.iter()
        .take(QUANTI)
        .filter_map(|(z, m)| sagoma(v, z, m, &suoi))
        .map(|g| Erase {
            seg: vec![g.maschera()],
            ..Erase::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_stays_and_a_square_empties() {
        let v = Vista::nuova(300, 200, &vec![[90, 120, 90, 255]; 300 * 200]);
        let uno = |x: f64, y: f64| ([x, y, x + 0.03, y + 0.15], 0.9);
        assert!(!sparsi(
            &v,
            &[uno(0.4, 0.5), uno(0.45, 0.5), uno(0.52, 0.52)]
        ));
        let piazza = [uno(0.1, 0.5), uno(0.45, 0.2), uno(0.8, 0.7)];
        assert!(sparsi(&v, &piazza));
        assert_eq!(dividi(&v, &piazza).1.len(), 3);
    }

    /// Draws what was found on the photos of `KROMA_PASSANTI`, to be looked at in `KROMA_VEDI`.
    #[test]
    fn passers_by_on_real_photos() {
        let (Some(da), Some(a)) = (
            std::env::var_os("KROMA_PASSANTI"),
            std::env::var_os("KROMA_VEDI"),
        ) else {
            return;
        };
        for f in std::fs::read_dir(da).expect("a folder").flatten() {
            let p = f.path();
            if p.extension().is_none_or(|e| e != "jpg") {
                continue;
            }
            let foto = crate::carica(&p, usize::MAX).expect("opens");
            let s = crate::DevelopSettings::default();
            let v = super::super::vista(&foto, &s);
            let t = std::time::Instant::now();
            let tutti = tutti(&v).expect("the model");
            let cerca = t.elapsed();
            for (z, s) in &tutti {
                eprintln!(
                    "MIS   {s:.2} at {:.2} {:.2}, {:.2} high",
                    z[0],
                    z[1],
                    z[3] - z[1]
                );
            }
            let (suoi, altri) = dividi(&v, &tutti);
            let mut e = passanti(&v);
            for e in &mut e {
                crate::cancella::con_ombra(&v, e);
            }
            eprintln!(
                "MIS {}: {} its own, {} others, {} erased, looked in {cerca:.0?}",
                p.file_name().unwrap_or_default().display(),
                suoi.len(),
                altri.len(),
                e.len()
            );
            let mut px: Vec<[u8; 3]> = v
                .dati
                .iter()
                .map(|c| c.map(|x| (x * 255.0) as u8))
                .collect();
            for (z, c) in suoi
                .iter()
                .map(|z| (z, [0, 255, 0]))
                .chain(altri.iter().map(|z| (z, [255, 0, 0])))
            {
                let r = [
                    z[0] * v.w as f64,
                    z[1] * v.h as f64,
                    z[2] * v.w as f64,
                    z[3] * v.h as f64,
                ]
                .map(|k| k as usize);
                for x in r[0]..r[2].min(v.w) {
                    px[r[1] * v.w + x] = c;
                    px[(r[3].min(v.h) - 1) * v.w + x] = c;
                }
                for y in r[1]..r[3].min(v.h) {
                    px[y * v.w + r[0]] = c;
                    px[y * v.w + r[2].min(v.w) - 1] = c;
                }
            }
            let nome = p.file_stem().unwrap_or_default().display().to_string();
            let scrivi = |n: String, w: usize, h: usize, px: &[[u8; 3]]| {
                let mut o = format!("P6 {w} {h} 255\n").into_bytes();
                o.extend(px.as_flattened());
                std::fs::write(std::path::Path::new(&a).join(n), o).expect("writes");
            };
            scrivi(format!("{nome}-1.ppm"), v.w, v.h, &px);
            let s = crate::DevelopSettings { erase: e, ..s };
            crate::cancella::assicura(&foto, &s).expect("fills");
            let r = crate::sulla_cpu(&foto, &s, &crate::RenderRequest::fit(1600, 1600));
            let px: Vec<[u8; 3]> = r.data.iter().map(|p| [p[0], p[1], p[2]]).collect();
            scrivi(format!("{nome}-2.ppm"), r.width, r.height, &px);
        }
    }
}
