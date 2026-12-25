//! Which photos of a shoot to look at first: shots alike and the sharpest of them, blurred ones,
//! faces with their eyes shut, copies of the same file. It only tells: nothing is marked or
//! thrown away here.

use crate::{DevelopSettings, Rgba8, miniature};
use lightcraft_pipeline::cull;
use lightcraft_raster::Rgb32f;
use std::collections::HashMap;
use std::path::Path;

/// The long edge a photo is examined at: enough to tell a slight shake.
const LATO: u32 = 2048;

/// Signatures at least this alike are the same scene.
const SIMILI: f32 = 0.965;

/// Seconds between two shots of the same moment, at most.
const VICINE: i64 = 20;

/// Below this nothing in the photo is sharp.
const MOSSA: f32 = 18.0;

/// A shot of a group this much softer than its best one is blurred.
const PEGGIO: f32 = 0.55;

/// Eyes less open than this are shut.
const CHIUSI: f64 = 0.17;

/// What a photo was found to be.
#[derive(Clone, Debug)]
pub struct Esame {
    firma: [f32; 64],
    /// How sharp its sharpest part is, 0…100.
    pub nitida: f32,
    /// How open the least open eyes are; `None` without faces.
    pub occhi: Option<f64>,
    /// Of the file's bytes.
    impronta: (u64, u64),
    /// When it was taken, in seconds.
    quando: Option<i64>,
}

/// Which photos are what, by their place among those examined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdetto {
    /// Shots of the same scene, two or more, the best one first.
    pub gruppi: Vec<Vec<usize>>,
    /// Those where nothing is sharp.
    pub mosse: Vec<usize>,
    /// Those with someone whose eyes are shut.
    pub chiusi: Vec<usize>,
    /// Copies of a file that comes before them.
    pub doppie: Vec<usize>,
}

impl Verdetto {
    /// The shots of the groups that are not their best.
    #[must_use]
    pub fn altre(&self) -> Vec<usize> {
        self.gruppi.iter().flat_map(|g| &g[1..]).copied().collect()
    }
}

/// Looks at one photo. Slow: call it on a worker.
#[must_use]
pub fn esamina(foto: &Path) -> Option<Esame> {
    let quando = crate::esporta::meta_di(foto).capture_time.map(|t| {
        giorni(i64::from(t.year), i64::from(t.month), i64::from(t.day)) * 86400
            + i64::from(t.hour) * 3600
            + i64::from(t.minute) * 60
            + i64::from(t.second)
    });
    let bytes = std::fs::read(foto).ok()?;
    let impronta = impronta(&bytes);
    let img = miniature::rapida(&bytes, LATO)
        .or_else(|| miniature::sviluppata(bytes, &DevelopSettings::default(), LATO).ok())?;
    Some(guarda(&img, impronta, quando))
}

/// Days since the first of March of the year 0.
fn giorni(anno: i64, mese: i64, giorno: i64) -> i64 {
    let (a, m) = if mese > 2 {
        (anno, mese - 3)
    } else {
        (anno - 1, mese + 9)
    };
    a * 365 + a / 4 - a / 100 + a / 400 + (153 * m + 2) / 5 + giorno - 1
}

fn guarda(img: &Rgba8, impronta: (u64, u64), quando: Option<i64>) -> Esame {
    let mut luce = Rgb32f::new(img.width, img.height);
    for (d, s) in luce.data.iter_mut().zip(&img.data) {
        *d = [s[0], s[1], s[2]].map(|v| (f32::from(v) / 255.0).powf(2.2));
    }
    Esame {
        firma: cull::signature(&luce),
        nitida: nitidezza(img),
        occhi: crate::intelligenti::occhi_aperti(img),
        impronta,
        quando,
    }
}

/// How sharp the sharpest part of a photo is, whatever its light and its subject: 100 over how
/// many pixels its edges take to go from dark to light. Along the rows and along the columns, and
/// the wider of the two counts: a shake blurs one way only.
fn nitidezza(img: &Rgba8) -> f32 {
    const PEZZO: usize = 192;
    /// An edge goes at least this far, or it is noise.
    const SALTO: f32 = 28.0;
    let (w, h) = (img.width, img.height);
    let luce: Vec<f32> = img
        .data
        .iter()
        .map(|p| 0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2]))
        .collect();
    // How wide the narrower edges of a part of the photo are, across `passo`.
    let bordi = |x0: usize, y0: usize, righe: bool| -> Option<f32> {
        let (dx, dy) = (PEZZO.min(w - x0), PEZZO.min(h - y0));
        let (n, m, passo, altro) = if righe {
            (dx, dy, 1, w)
        } else {
            (dy, dx, w, 1)
        };
        let mut larghi = Vec::new();
        for j in 0..m {
            let p = |i: usize| luce[y0 * w + x0 + j * altro + i * passo];
            // Runs that only rise or only fall.
            let (mut da, mut su) = (0, true);
            for i in 1..n {
                let sale = p(i) > p(i - 1);
                if sale != su || i == n - 1 {
                    let salto = (p(i - 1) - p(da)).abs();
                    if salto > SALTO {
                        // Between a tenth and nine tenths of the way, the flat ends left out.
                        let (a, b) = (p(da), p(i - 1));
                        let t = |k: usize| (p(k) - a) / (b - a);
                        let largo = (da..i).filter(|k| (0.1..0.9).contains(&t(*k))).count();
                        larghi.push(largo as f32 + 1.0);
                    }
                    (da, su) = (i - 1, sale);
                }
            }
        }
        let k = larghi.len() / 4;
        (larghi.len() > 40).then(|| *larghi.select_nth_unstable_by(k, f32::total_cmp).1)
    };
    let mut parti = Vec::new();
    for y in (0..h).step_by(PEZZO) {
        for x in (0..w).step_by(PEZZO) {
            if let (Some(a), Some(b)) = (bordi(x, y, true), bordi(x, y, false)) {
                parti.push(a.max(b));
            }
        }
    }
    // Not the very best: a glint is sharp in any photo.
    parti.sort_by(f32::total_cmp);
    parti
        .get(parti.len().min(20) / 5)
        .or(parti.last())
        .map_or(0.0, |v| 100.0 / v)
}

/// Two different sums of the bytes: files that share both are the same file.
fn impronta(b: &[u8]) -> (u64, u64) {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(b);
    let fnv = b.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    (h.finish(), fnv)
}

/// Puts together what was found of each photo, in the order they were taken.
#[must_use]
pub fn giudica(esami: &[Option<Esame>]) -> Verdetto {
    let mut v = Verdetto::default();
    let mut viste: HashMap<(u64, u64), usize> = HashMap::new();
    let mut buone: Vec<(usize, &Esame)> = Vec::new();
    for (i, e) in esami.iter().enumerate() {
        let Some(e) = e else { continue };
        if viste.contains_key(&e.impronta) {
            v.doppie.push(i);
            continue;
        }
        viste.insert(e.impronta, i);
        buone.push((i, e));
    }
    buone.sort_by_key(|(i, e)| (e.quando, *i));
    let mut gruppi: Vec<Vec<(usize, &Esame)>> = Vec::new();
    for (i, e) in buone {
        // Like the shot just before: a scene that changes little by little stays one group.
        let insieme = gruppi.last().and_then(|g| g.last()).is_some_and(|(_, p)| {
            let vicine = match (p.quando, e.quando) {
                (Some(a), Some(b)) => (b - a).abs() <= VICINE,
                _ => true,
            };
            vicine && cull::similarity(&p.firma, &e.firma) >= SIMILI
        });
        match gruppi.last_mut() {
            Some(g) if insieme => g.push((i, e)),
            _ => gruppi.push(vec![(i, e)]),
        }
    }
    let chiuso = |e: &Esame| e.occhi.is_some_and(|o| o < CHIUSI);
    for mut g in gruppi {
        let meglio = g.iter().map(|(_, e)| e.nitida).fold(0.0, f32::max);
        for (i, e) in &g {
            if e.nitida < MOSSA || e.nitida < PEGGIO * meglio {
                v.mosse.push(*i);
            }
            if chiuso(e) {
                v.chiusi.push(*i);
            }
        }
        if g.len() > 1 {
            // Open eyes come before a little more sharpness.
            g.sort_by(|(_, a), (_, b)| {
                (chiuso(a) || a.nitida < PEGGIO * meglio)
                    .cmp(&(chiuso(b) || b.nitida < PEGGIO * meglio))
                    .then(b.nitida.total_cmp(&a.nitida))
            });
            v.gruppi.push(g.into_iter().map(|(i, _)| i).collect());
        }
    }
    v.mosse.sort_unstable();
    v.chiusi.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leggi(nome: &str) -> Rgba8 {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/foto")
            .join(nome);
        miniature::sviluppata(
            std::fs::read(p).expect("photo"),
            &DevelopSettings::default(),
            LATO,
        )
        .expect("opens")
    }

    /// `img` as a camera that moved sideways by `n` pixels takes it.
    fn mossa(img: &Rgba8, n: usize) -> Rgba8 {
        let mut m = img.clone();
        for y in 0..img.height {
            for x in 0..img.width {
                let mut s = [0u32; 4];
                for i in 0..n {
                    let p = img.data[y * img.width + (x + i).min(img.width - 1)];
                    for (s, p) in s.iter_mut().zip(p) {
                        *s += u32::from(p);
                    }
                }
                m.data[y * img.width + x] = s.map(|v| (v / n as u32) as u8);
            }
        }
        m
    }

    #[test]
    fn a_burst_its_shaken_shots_and_a_copy() {
        let a = leggi("astronauta.jpg");
        let r = leggi("razzo.jpg");
        let e = |i: &Rgba8, k: u64, t: i64| Some(guarda(i, (k, k), Some(t)));
        let esami = [
            e(&mossa(&a, 9), 1, 100),
            e(&a, 2, 101),
            e(&mossa(&a, 2), 3, 102),
            e(&r, 4, 103),
            e(&a, 2, 104),
            None,
        ];
        for e in esami.iter().flatten() {
            eprintln!("sharp {:.1} eyes {:?}", e.nitida, e.occhi);
        }
        let v = giudica(&esami);
        assert_eq!(v.gruppi, vec![vec![1, 2, 0]]);
        assert_eq!(v.altre(), vec![2, 0]);
        assert_eq!(v.mosse, vec![0]);
        assert_eq!(v.doppie, vec![4]);
        assert!(v.chiusi.is_empty());
        // The same scene an hour later is another shoot.
        let dopo = [e(&a, 1, 0), e(&mossa(&a, 2), 2, 3600)];
        assert!(giudica(&dopo).gruppi.is_empty());
    }

    #[test]
    fn shut_eyes_are_seen() {
        let mut a = leggi("astronauta.jpg");
        let aperti = guarda(&a, (0, 0), None);
        // Lids drawn over the eyes: skin down to a dark line of lashes.
        let k = a.width as f64 / 512.0;
        for (cx, cy) in [(204.0, 101.5), (246.0, 104.0)] {
            let pelle = a.data[((cy + 11.0) * k) as usize * a.width + (cx * k) as usize];
            for y in 0..a.height {
                for x in 0..a.width {
                    let (dx, dy) = (x as f64 / k - cx, y as f64 / k - cy);
                    if (dx / 13.0).powi(2) + (dy / 7.0).powi(2) < 1.0 {
                        let ciglia = (dy - 3.0 + dx * dx / 60.0).abs() < 0.9 && dx.abs() < 10.0;
                        a.data[y * a.width + x] = if ciglia { [60, 35, 30, 255] } else { pelle };
                    }
                }
            }
        }
        let chiusi = guarda(&a, (1, 1), None);
        eprintln!("open {:?} shut {:?}", aperti.occhi, chiusi.occhi);
        assert!(aperti.occhi.expect("a face") > CHIUSI);
        assert!(chiusi.occhi.expect("a face") < CHIUSI);
    }
}
