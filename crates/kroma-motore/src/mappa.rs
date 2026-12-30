//! The map: the world drawn from data kept inside Kroma (no server is asked, and nobody learns
//! where the photos were taken), photos gathered where they are close, and the track of a GPS.
//!
//! The data is Natural Earth's, public domain; `tools/mappa.py` makes `dati/mondo.bin` from it.

use crate::Rgba8;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::OnceLock;

static DATI: &[u8] = include_bytes!("../dati/mondo.bin");

/// Steps of the data in a degree.
const GIRO: f64 = 20_000.0;
/// The world's width in pixels, at most: past this there is nothing more to see.
pub const VICINO: f64 = 256.0 * 16_384.0;
/// A place farther than this names nothing, in kilometres.
const LONTANO: f64 = 60.0;

/// The languages the names are in, besides English.
const LINGUE: [&str; 7] = ["es", "fr", "it", "pt", "hi", "bn", "zh"];

/// A town.
#[derive(Clone, Debug, PartialEq)]
pub struct Luogo {
    /// Its name, in English.
    pub nome: String,
    /// Its names in [`LINGUE`], empty where it is the English one.
    nomi: Vec<String>,
    /// The region it is in.
    pub regione: String,
    /// The country, in English.
    pub stato: String,
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// How many live there.
    pub abitanti: u64,
}

/// A line or an outline on the map, in fractions of the world.
struct Forma {
    rango: u8,
    limiti: [f32; 4],
    punti: Vec<[f32; 2]>,
}

struct Mondo {
    /// Land, lakes, towns' ground, rivers, borders, roads.
    strati: Vec<Vec<Forma>>,
    luoghi: Vec<Luogo>,
    /// The countries' names, by the English one.
    stati: HashMap<String, Vec<String>>,
}

/// The one of `nomi` in the language `codice` ("it", "zh_CN"), else `inglese`.
fn in_lingua<'a>(nomi: &'a [String], inglese: &'a str, codice: &str) -> &'a str {
    LINGUE
        .iter()
        .position(|l| codice.starts_with(l))
        .and_then(|i| nomi.get(i))
        .filter(|n| !n.is_empty())
        .map_or(inglese, String::as_str)
}

impl Luogo {
    /// Its name in the language `codice` ("it", "zh_CN").
    #[must_use]
    pub fn nome_in(&self, codice: &str) -> &str {
        in_lingua(&self.nomi, &self.nome, codice)
    }

    /// The country's name in the language `codice`.
    #[must_use]
    pub fn stato_in(&self, codice: &str) -> &str {
        mondo()
            .and_then(|m| m.stati.get(&self.stato))
            .map_or(&self.stato, |n| in_lingua(n, &self.stato, codice))
    }

    /// All its names and its country's, in every language: what a search looks in.
    #[must_use]
    pub fn cercabile(&self) -> String {
        let stato = mondo().and_then(|m| m.stati.get(&self.stato));
        let mut v = vec![&self.nome, &self.regione, &self.stato];
        for n in self.nomi.iter().chain(stato.into_iter().flatten()) {
            if !n.is_empty() && !v.contains(&n) {
                v.push(n);
            }
        }
        v.into_iter().cloned().collect::<Vec<_>>().join(" ")
    }
}

/// What part of the world is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vista {
    /// The middle, in fractions of the world ([`a_mondo`]).
    pub x: f64,
    /// The middle, downwards.
    pub y: f64,
    /// How wide the whole world would be, in pixels.
    pub lato: f64,
}

/// Where a place is on the map, in fractions of the world.
#[must_use]
pub fn a_mondo(lat: f64, lon: f64) -> (f64, f64) {
    let s = lat.clamp(-85.05, 85.05).to_radians().sin();
    (
        (lon + 180.0) / 360.0,
        0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * PI),
    )
}

/// Latitude and longitude of a point of the map.
#[must_use]
pub fn da_mondo(x: f64, y: f64) -> (f64, f64) {
    let lat = (PI * (1.0 - 2.0 * y)).sinh().atan().to_degrees();
    (lat, (x * 360.0 - 180.0).clamp(-180.0, 180.0))
}

impl Vista {
    /// The same view kept inside the world, for a map of `w × h` pixels.
    #[must_use]
    pub fn dentro(mut self, w: f64, h: f64) -> Self {
        // The poles are out of reach: a little less than the whole height is enough.
        let minimo = w.max(h * 1.02);
        self.lato = self.lato.clamp(minimo, VICINO.max(minimo));
        let (mx, my) = (w / 2.0 / self.lato, h / 2.0 / self.lato);
        self.x = self.x.clamp(mx, 1.0 - mx);
        self.y = self.y.clamp(my, 1.0 - my);
        self
    }

    /// The view that shows all of `punti` (fractions of the world), with room around.
    #[must_use]
    pub fn di_tutti(punti: &[(f64, f64)], w: f64, h: f64) -> Self {
        let mut z = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (x, y) in punti {
            z = [z[0].min(*x), z[1].min(*y), z[2].max(*x), z[3].max(*y)];
        }
        if punti.is_empty() {
            return Self {
                x: 0.5,
                y: 0.4,
                lato: 0.0,
            }
            .dentro(w, h);
        }
        let k = |lungo: f64, spazio: f64| spazio * 0.72 / lungo.max(1e-9);
        Self {
            x: (z[0] + z[2]) / 2.0,
            y: (z[1] + z[3]) / 2.0,
            // One place is shown with what is around it.
            lato: k(z[2] - z[0], w).min(k(z[3] - z[1], h)).min(256.0 * 1024.0),
        }
        .dentro(w, h)
    }

    /// Where a point of the world is, in pixels from the corner of a map of `w × h`.
    #[must_use]
    pub fn posto(&self, p: (f64, f64), w: f64, h: f64) -> (f64, f64) {
        (
            (p.0 - self.x).mul_add(self.lato, w / 2.0),
            (p.1 - self.y).mul_add(self.lato, h / 2.0),
        )
    }

    /// The point of the world under a pixel.
    #[must_use]
    pub fn sotto(&self, px: f64, py: f64, w: f64, h: f64) -> (f64, f64) {
        (
            self.x + (px - w / 2.0) / self.lato,
            self.y + (py - h / 2.0) / self.lato,
        )
    }

    /// Nearer or farther `k` times, with the point under (`px`, `py`) staying there.
    #[must_use]
    pub fn verso(self, k: f64, px: f64, py: f64, w: f64, h: f64) -> Self {
        let p = self.sotto(px, py, w, h);
        let minimo = w.max(h * 1.02);
        let lato = (self.lato * k).clamp(minimo, VICINO.max(minimo));
        Self {
            x: p.0 - (px - w / 2.0) / lato,
            y: p.1 - (py - h / 2.0) / lato,
            lato,
        }
        .dentro(w, h)
    }
}

fn leggi() -> Option<Mondo> {
    let d = miniz_oxide::inflate::decompress_to_vec_zlib(DATI).ok()?;
    let mut i = 0;
    let quattro = |i: &mut usize| -> Option<u32> {
        let v = u32::from_le_bytes(d.get(*i..*i + 4)?.try_into().ok()?);
        *i += 4;
        Some(v)
    };
    let varint = |i: &mut usize| -> Option<i64> {
        let (mut v, mut s) = (0u64, 0);
        loop {
            let b = *d.get(*i)?;
            *i += 1;
            v |= u64::from(b & 127) << s;
            if b < 128 {
                break;
            }
            s += 7;
        }
        Some((v >> 1) as i64 ^ -((v & 1) as i64))
    };
    let mut strati = Vec::new();
    for _ in 0..6 {
        let n = quattro(&mut i)? as usize;
        let mut forme = Vec::with_capacity(n);
        for _ in 0..n {
            let rango = *d.get(i)?;
            i += 1;
            let quanti = quattro(&mut i)? as usize;
            let mut punti = Vec::with_capacity(quanti);
            let (mut x, mut y) = (0i64, 0i64);
            let mut limiti = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for _ in 0..quanti {
                x += varint(&mut i)?;
                y += varint(&mut i)?;
                let p = a_mondo(y as f64 / GIRO, x as f64 / GIRO);
                let p = [p.0 as f32, p.1 as f32];
                limiti = [
                    limiti[0].min(p[0]),
                    limiti[1].min(p[1]),
                    limiti[2].max(p[0]),
                    limiti[3].max(p[1]),
                ];
                punti.push(p);
            }
            forme.push(Forma {
                rango,
                limiti,
                punti,
            });
        }
        strati.push(forme);
    }
    let testo = std::str::from_utf8(d.get(i..)?).ok()?;
    let stati = testo
        .lines()
        .filter_map(|r| {
            let mut c = r.strip_prefix('=')?.split('\t').map(str::to_owned);
            Some((c.next()?, c.collect()))
        })
        .collect();
    let luoghi = testo
        .lines()
        .filter(|r| !r.starts_with('='))
        .filter_map(|r| {
            let mut c = r.split('\t');
            let mut testo = || c.next().map(str::to_owned);
            Some(Luogo {
                nome: testo()?,
                regione: testo()?,
                stato: testo()?,
                lat: testo()?.parse().ok()?,
                lon: testo()?.parse().ok()?,
                abitanti: testo()?.parse().ok()?,
                nomi: c.map(str::to_owned).collect(),
            })
        })
        .collect();
    Some(Mondo {
        strati,
        luoghi,
        stati,
    })
}

fn mondo() -> Option<&'static Mondo> {
    static M: OnceLock<Option<Mondo>> = OnceLock::new();
    M.get_or_init(leggi).as_ref()
}

fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let s = ((lb - la) / 2.0).sin().powi(2)
        + la.cos() * lb.cos() * ((b.1 - a.1).to_radians() / 2.0).sin().powi(2);
    12_742.0 * s.sqrt().min(1.0).asin()
}

/// The town nearest to a place, or `None` far from any the data knows.
#[must_use]
pub fn vicino(lat: f64, lon: f64) -> Option<&'static Luogo> {
    mondo()?
        .luoghi
        .iter()
        .filter(|l| (l.lat - lat).abs() < 1.0)
        .map(|l| (km((lat, lon), (l.lat, l.lon)), l))
        .filter(|(d, _)| *d < LONTANO)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, l)| l)
}

/// The towns to name on a map of `w × h`, the biggest first, none over another; `largo` tells
/// how wide a name is written.
#[must_use]
pub fn luoghi(
    v: &Vista,
    w: f64,
    h: f64,
    codice: &str,
    largo: impl Fn(&str) -> f64,
) -> Vec<(&'static Luogo, f64, f64)> {
    let Some(m) = mondo() else {
        return Vec::new();
    };
    let quanti = (w * h / 26_000.0).clamp(6.0, 60.0) as usize;
    let mut prese: Vec<[f64; 4]> = Vec::new();
    let mut fuori = Vec::new();
    for l in &m.luoghi {
        let (x, y) = v.posto(a_mondo(l.lat, l.lon), w, h);
        if !(4.0..w - 4.0).contains(&x) || !(10.0..h - 10.0).contains(&y) {
            continue;
        }
        let q = [
            x - 8.0,
            y - 12.0,
            x + 14.0 + largo(l.nome_in(codice)),
            y + 12.0,
        ];
        if q[2] > w
            || prese
                .iter()
                .any(|p| p[0] < q[2] && q[0] < p[2] && p[1] < q[3] && q[1] < p[3])
        {
            continue;
        }
        prese.push(q);
        fuori.push((l, x, y));
        if fuori.len() == quanti {
            break;
        }
    }
    fuori
}

/// Photos close to each other on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Mucchio {
    /// Their middle, in fractions of the world.
    pub dove: (f64, f64),
    /// Which ones, by their place in what was given.
    pub foto: Vec<usize>,
}

/// Gathers the points nearer than about `passo` pixels at this zoom. What is together does not
/// depend on where the map is moved to.
#[must_use]
pub fn mucchi(punti: &[(f64, f64)], lato: f64, passo: f64) -> Vec<Mucchio> {
    // Halving steps, so that zooming splits a pile and never reshuffles it.
    let celle = 2f64.powf((lato / passo).log2().floor().clamp(0.0, 24.0));
    let mut m: std::collections::BTreeMap<(i64, i64), Mucchio> = std::collections::BTreeMap::new();
    for (i, (x, y)) in punti.iter().enumerate() {
        let c = m
            .entry(((x * celle) as i64, (y * celle) as i64))
            .or_insert(Mucchio {
                dove: (0.0, 0.0),
                foto: Vec::new(),
            });
        c.dove.0 += x;
        c.dove.1 += y;
        c.foto.push(i);
    }
    let mut v: Vec<Mucchio> = m
        .into_values()
        .map(|mut c| {
            let n = c.foto.len() as f64;
            c.dove = (c.dove.0 / n, c.dove.1 / n);
            c
        })
        .collect();
    // Two piles on the two sides of a cell's edge are one.
    let vicini = passo * 0.6 / lato;
    let mut i = 0;
    while i < v.len() {
        if let Some(j) = (i + 1..v.len())
            .find(|j| (v[i].dove.0 - v[*j].dove.0).hypot(v[i].dove.1 - v[*j].dove.1) < vicini)
        {
            let b = v.remove(j);
            let a = &mut v[i];
            let (n, k) = (a.foto.len() as f64, b.foto.len() as f64);
            a.dove = (
                (a.dove.0 * n + b.dove.0 * k) / (n + k),
                (a.dove.1 * n + b.dove.1 * k) / (n + k),
            );
            a.foto.extend(b.foto);
        } else {
            i += 1;
        }
    }
    v
}

/// How much of each pixel something covers.
struct Tela {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Tela {
    fn nuova(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            a: vec![0.0; (w + 1) * h],
        }
    }

    /// An edge of a filled shape: what is right of it changes by its height, signed.
    fn lato(&mut self, a: [f32; 2], b: [f32; 2]) {
        let (verso, a, b) = if a[1] <= b[1] {
            (1.0, a, b)
        } else {
            (-1.0, b, a)
        };
        let alto = b[1] - a[1];
        if alto <= 0.0 || b[1] <= 0.0 || a[1] >= self.h as f32 {
            return;
        }
        let pendenza = (b[0] - a[0]) / alto;
        let (y0, y1) = (a[1].max(0.0), b[1].min(self.h as f32));
        let w = self.w as f32;
        for y in y0 as usize..(y1.ceil() as usize).min(self.h) {
            let (s, e) = (y0.max(y as f32), y1.min(y as f32 + 1.0));
            let d = (e - s) * verso;
            let xs = (s - a[1]).mul_add(pendenza, a[0]).clamp(0.0, w);
            let xe = (e - a[1]).mul_add(pendenza, a[0]).clamp(0.0, w);
            let (p, q) = if xs < xe { (xs, xe) } else { (xe, xs) };
            let riga = &mut self.a[y * (self.w + 1)..(y + 1) * (self.w + 1)];
            let (i, j) = (p as usize, (q.ceil() as usize).max(p as usize + 1));
            if j == i + 1 {
                // Within one pixel: it is covered from the edge on.
                let dentro = 1.0 - ((p + q) / 2.0 - i as f32);
                riga[i] += d * dentro;
                if i < self.w {
                    riga[i + 1] += d * (1.0 - dentro);
                }
            } else {
                let k = 1.0 / (q - p);
                let mut prima = 0.0;
                for (x, r) in riga.iter_mut().enumerate().take(j.min(self.w) + 1).skip(i) {
                    // How much of the pixels up to this one lies right of the edge.
                    let area = |x: f32| {
                        let t = (x - p).clamp(0.0, q - p);
                        (t * t).mul_add(k * 0.5, (x - q).max(0.0))
                    };
                    let ora = area(x as f32 + 1.0) - area(x as f32);
                    *r += d * (ora - prima);
                    prima = ora;
                }
            }
        }
    }

    /// From the changes along each row to what is covered.
    fn chiudi(&mut self) {
        for r in self.a.chunks_mut(self.w + 1) {
            let mut s = 0.0;
            for v in r {
                s += *v;
                *v = s.abs().min(1.0);
            }
        }
    }

    /// A line `spesso` pixels wide.
    fn linea(&mut self, a: [f32; 2], b: [f32; 2], spesso: f32) {
        let r = spesso / 2.0 + 0.5;
        let (w, h) = (self.w as f32, self.h as f32);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let q = dx.mul_add(dx, dy * dy).max(1e-9);
        let y0 = (a[1].min(b[1]) - r).max(0.0) as usize;
        let y1 = (a[1].max(b[1]) + r + 1.0).min(h).max(0.0) as usize;
        for y in y0..y1 {
            let cy = y as f32 + 0.5;
            // Only the pixels of this row the line comes near.
            let (mut da, mut fino) = (a[0].min(b[0]) - r, a[0].max(b[0]) + r + 1.0);
            if dy.abs() > 1e-3 {
                let x = (cy - a[1]).mul_add(dx / dy, a[0]);
                let largo = r * (1.0 + (dx / dy).abs());
                da = da.max(x - largo);
                fino = fino.min(x + largo + 1.0);
            }
            for x in da.max(0.0) as usize..fino.min(w).max(0.0) as usize {
                let cx = x as f32 + 0.5;
                let t = (((cx - a[0]) * dx + (cy - a[1]) * dy) / q).clamp(0.0, 1.0);
                let d = (cx - a[0] - dx * t).hypot(cy - a[1] - dy * t);
                let v = &mut self.a[y * (self.w + 1) + x];
                *v = v.max((r - d).clamp(0.0, 1.0));
            }
        }
    }
}

/// The map's colours: sea, land, towns' ground, rivers, borders, roads.
const SCURI: [[u8; 3]; 6] = [
    [14, 17, 22],
    [32, 33, 36],
    [45, 45, 49],
    [30, 44, 58],
    [104, 98, 92],
    [66, 64, 62],
];
const CHIARI: [[u8; 3]; 6] = [
    [198, 212, 220],
    [245, 243, 238],
    [228, 223, 214],
    [170, 192, 206],
    [158, 148, 138],
    [212, 202, 186],
];

/// Draws the part `v` of the world on `w × h` pixels, `densita` of them for a point of the
/// screen. Quick (some milliseconds), still a worker's job.
#[must_use]
pub fn disegna(v: &Vista, w: usize, h: usize, densita: f64, chiaro: bool) -> Rgba8 {
    let colori = if chiaro { CHIARI } else { SCURI };
    let mare = colori[0];
    let mut data = vec![[mare[0], mare[1], mare[2], 255]; w * h];
    let Some(m) = mondo() else {
        return Rgba8 {
            width: w,
            height: h,
            data,
        };
    };
    // How near it is: doubles count one, the whole world on 256 points is 0.
    let zoom = (v.lato / densita / 256.0).log2();
    let d = densita as f32;
    // Which layers, what they are drawn with, how wide, and which of their shapes.
    let strati: [(usize, usize, Option<f32>, f64); 6] = [
        (0, 1, None, 99.0),
        (2, 2, None, if zoom > 4.0 { 99.0 } else { -1.0 }),
        (3, 3, Some(1.1 * d), zoom.mul_add(1.4, 0.0)),
        (1, 0, None, zoom.mul_add(1.6, 0.5)),
        (
            5,
            5,
            Some(if zoom > 8.0 { 2.2 } else { 1.2 } * d),
            if zoom > 6.6 {
                9.0
            } else if zoom > 4.6 {
                0.5
            } else {
                -1.0
            },
        ),
        (4, 4, Some(1.0 * d), 99.0),
    ];
    let limiti = {
        let (a, b) = (
            v.sotto(-4.0, -4.0, w as f64, h as f64),
            v.sotto(w as f64 + 4.0, h as f64 + 4.0, w as f64, h as f64),
        );
        [a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32]
    };
    let posto = |p: &[f32; 2]| {
        let (x, y) = v.posto((f64::from(p[0]), f64::from(p[1])), w as f64, h as f64);
        [x as f32, y as f32]
    };
    // Points nearer than this change nothing.
    let fine = (0.6 / v.lato) as f32;
    for (strato, colore, spesso, fino_a) in strati {
        let mut t = Tela::nuova(w, h);
        let mut qualcosa = false;
        for f in &m.strati[strato] {
            let q = f.limiti;
            if f64::from(f.rango) > fino_a
                || q[0] > limiti[2]
                || q[2] < limiti[0]
                || q[1] > limiti[3]
                || q[3] < limiti[1]
                || (q[2] - q[0]).max(q[3] - q[1]) < fine
            {
                continue;
            }
            qualcosa = true;
            let mut prima = f.punti[0];
            let mut p0 = posto(&prima);
            let primo = p0;
            let ultimo = f.punti.len() - 1;
            for (i, p) in f.punti.iter().enumerate().skip(1) {
                if i != ultimo && (p[0] - prima[0]).abs().max((p[1] - prima[1]).abs()) < fine {
                    continue;
                }
                let p1 = posto(p);
                match spesso {
                    None => t.lato(p0, p1),
                    Some(s) => t.linea(p0, p1, s),
                }
                (prima, p0) = (*p, p1);
            }
            if spesso.is_none() {
                t.lato(p0, primo);
            }
        }
        if !qualcosa {
            continue;
        }
        if spesso.is_none() {
            t.chiudi();
        }
        let c = colori[colore].map(f32::from);
        for (y, r) in data.chunks_mut(w).enumerate() {
            for (p, a) in r.iter_mut().zip(&t.a[y * (w + 1)..]) {
                if *a > 0.003 {
                    for k in 0..3 {
                        let v = f32::from(p[k]);
                        p[k] = (c[k] - v).mul_add(*a, v).round() as u8;
                    }
                }
            }
        }
    }
    Rgba8 {
        width: w,
        height: h,
        data,
    }
}

/// A point of a GPS track: seconds ([`crate::orologio::secondi`], universal time), latitude,
/// longitude.
pub type Passo = (i64, f64, f64);

/// The points of a GPX file that say when they were passed, in order of time.
#[must_use]
pub fn gpx(testo: &str) -> Vec<Passo> {
    let mut v: Vec<Passo> = testo
        .split("<trkpt")
        .skip(1)
        .filter_map(|p| {
            let p = p.split("</trkpt").next()?;
            let numero = |nome: &str| -> Option<f64> {
                let r = p.split_once(nome)?.1.trim_start().strip_prefix('=')?;
                let r = r.trim_start();
                let q = r.chars().next().filter(|c| "\"'".contains(*c))?;
                r[1..].split(q).next()?.trim().parse().ok()
            };
            let t = p.split_once("<time>")?.1.split("</time>").next()?;
            let (lat, lon) = (numero("lat")?, numero("lon")?);
            let giusto = lat.abs() <= 90.0 && lon.abs() <= 180.0;
            giusto.then_some((istante(t.trim())?, lat, lon))
        })
        .collect();
    v.sort_by_key(|p| p.0);
    v
}

/// "2024-07-13T18:20:05Z", also with fractions and an offset, in the seconds of
/// [`crate::orologio::secondi`], universal time.
fn istante(t: &str) -> Option<i64> {
    fn n<T: std::str::FromStr>(t: &str, a: usize, b: usize) -> Option<T> {
        t.get(a..b)?.parse().ok()
    }
    let d = lightcraft_meta::DateTime {
        year: n(t, 0, 4)?,
        month: n(t, 5, 7)?,
        day: n(t, 8, 10)?,
        hour: n(t, 11, 13)?,
        minute: n(t, 14, 16)?,
        second: n(t, 17, 19)?,
        ..Default::default()
    };
    if !(1..=12).contains(&d.month) || !(1..=31).contains(&d.day) {
        return None;
    }
    let mut s = crate::orologio::secondi(&d);
    let resto = t
        .get(19..)?
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(segno) = resto.chars().next().filter(|c| "+-".contains(*c)) {
        let ore: i64 = n(resto, 1, 3)?;
        let minuti: i64 = n(resto, 4, 6).unwrap_or(0);
        let d = ore * 3600 + minuti * 60;
        s += if segno == '+' { -d } else { d };
    }
    Some(s)
}

/// The camera's distance from universal time, in minutes, under which most photos fall on the
/// track; among equals the one nearest to the hour of the place. `foto` are capture times.
#[must_use]
pub fn fuso(t: &[Passo], foto: &[i64]) -> i32 {
    let Some(meta) = t.get(t.len() / 2) else {
        return 0;
    };
    let del_posto = (meta.2 / 15.0 * 60.0).round() as i32;
    (-24..=28)
        .map(|mezze| mezze * 30)
        .max_by_key(|m| {
            let su = foto
                .iter()
                .filter(|f| sulla_traccia(t, *f - i64::from(*m) * 60).is_some())
                .count();
            // Whole hours are far more common than halves.
            (su, -(m - del_posto).abs() - 90 * i32::from(m % 60 != 0))
        })
        .unwrap_or(0)
}

/// Where the track was at `quando`. `None` before it began, after it ended, and where it says
/// nothing for more than a quarter of an hour while moving.
#[must_use]
pub fn sulla_traccia(t: &[Passo], quando: i64) -> Option<(f64, f64)> {
    const AGIO: i64 = 120;
    const VUOTO: i64 = 900;
    let i = t.partition_point(|p| p.0 < quando);
    let (a, b) = match (i.checked_sub(1).map(|i| t[i]), t.get(i).copied()) {
        (Some(a), Some(b)) => (a, b),
        (None, Some(p)) | (Some(p), None) if (p.0 - quando).abs() <= AGIO => {
            return Some((p.1, p.2));
        }
        _ => return None,
    };
    if b.0 - a.0 > VUOTO && km((a.1, a.2), (b.1, b.2)) > 0.2 {
        return None;
    }
    let k = (quando - a.0) as f64 / ((b.0 - a.0) as f64).max(1.0);
    Some((a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towns_are_where_they_are() {
        let r = vicino(41.9, 12.5).unwrap();
        assert_eq!((r.nome.as_str(), r.stato.as_str()), ("Rome", "Italy"));
        assert_eq!((r.nome_in("it"), r.stato_in("it")), ("Roma", "Italia"));
        assert_eq!((r.nome_in("en"), r.stato_in("zh_CN")), ("Rome", "意大利"));
        assert!(r.cercabile().contains("Roma") && r.cercabile().contains("Italie"));
        assert!(vicino(0.0, -150.0).is_none());
        let (x, y) = a_mondo(41.9, 12.5);
        let (la, lo) = da_mondo(x, y);
        assert!((la - 41.9).abs() < 1e-9 && (lo - 12.5).abs() < 1e-9);
    }

    #[test]
    fn land_is_land_and_sea_is_sea() {
        let (w, h) = (900, 700);
        let v = Vista::di_tutti(&[a_mondo(47.0, 7.0), a_mondo(37.0, 18.0)], 900.0, 700.0);
        let img = disegna(&v, w, h, 1.0, false);
        if let Ok(d) = std::env::var("KROMA_VEDI") {
            for (nome, v, chiaro) in [
                ("italia", v, false),
                ("mondo", Vista::di_tutti(&[], 900.0, 700.0), true),
                (
                    "roma",
                    Vista::di_tutti(&[a_mondo(41.9, 12.5)], 900.0, 700.0),
                    true,
                ),
            ] {
                let t = std::time::Instant::now();
                let i = disegna(&v, w, h, 1.0, chiaro);
                eprintln!("{nome}: {:?}", t.elapsed());
                std::fs::write(
                    format!("{d}/mappa-{nome}.ppm"),
                    [
                        format!("P6 {w} {h} 255\n").into_bytes(),
                        i.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
                    ]
                    .concat(),
                )
                .unwrap();
            }
        }
        let c = |lat, lon| {
            let (x, y) = v.posto(a_mondo(lat, lon), w as f64, h as f64);
            let p = img.data[y as usize * w + x as usize];
            [p[0], p[1], p[2]]
        };
        assert_eq!(c(43.55, 12.62), SCURI[1], "Umbria");
        assert_eq!(c(40.0, 12.0), SCURI[0], "the Tyrrhenian");
        assert_eq!(c(38.5, 18.5), SCURI[0], "the Ionian");
        assert_eq!(c(37.6, 14.3), SCURI[1], "Sicily");
        // Towns have room for their names.
        let l = luoghi(&v, 900.0, 700.0, "it", |n| n.len() as f64 * 7.0);
        assert!(l.iter().any(|(l, ..)| l.nome == "Rome") && l.len() > 8);
    }

    #[test]
    fn photos_gather_and_part() {
        let p = [
            a_mondo(41.90, 12.49),
            a_mondo(41.91, 12.50),
            a_mondo(45.46, 9.19),
        ];
        let lontano = Vista::di_tutti(&p, 800.0, 600.0);
        let m = mucchi(&p, lontano.lato, 64.0);
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(mucchi(&p, VICINO, 64.0).len(), 3);
        // Nearer, with the same point under the pointer.
        let q = lontano.verso(3.0, 100.0, 200.0, 800.0, 600.0);
        let (a, b) = (
            lontano.sotto(100.0, 200.0, 800.0, 600.0),
            q.sotto(100.0, 200.0, 800.0, 600.0),
        );
        assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
        // The world never leaves the map.
        let v = Vista {
            x: -3.0,
            y: 9.0,
            lato: 1.0,
        }
        .dentro(800.0, 600.0);
        assert!((v.lato - 800.0).abs() < 1e-9 && (v.x - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_track_says_where_one_was() {
        let t = gpx(r#"<gpx><trk><trkseg>
            <trkpt lat="45.0" lon="9.0"><ele>1</ele><time>2024-07-13T10:00:00Z</time></trkpt>
            <trkpt lon='9.2' lat='45.1'><time>2024-07-13T12:10:00.500+02:00</time></trkpt>
            <trkpt lat="46.0" lon="10.0"><time>2024-07-13T15:00:00Z</time></trkpt>
            <trkpt lat="99" lon="9"><time>2024-07-13T15:00:00Z</time></trkpt>
            <trkpt lat="1" lon="9"></trkpt>
            </trkseg></trk></gpx>"#);
        assert_eq!(t.len(), 3);
        assert_eq!(t[1].0 - t[0].0, 600);
        let (la, lo) = sulla_traccia(&t, t[0].0 + 300).unwrap();
        assert!((la - 45.05).abs() < 1e-9 && (lo - 9.1).abs() < 1e-9);
        // Between two far points hours apart nobody knows; nor long before the start.
        assert!(sulla_traccia(&t, t[1].0 + 3600).is_none());
        assert!(sulla_traccia(&t, t[0].0 - 600).is_none());
        assert_eq!(sulla_traccia(&t, t[0].0 - 60), Some((45.0, 9.0)));
        // A camera on summer time in Italy, one on Rome's winter time, one on New York's.
        assert_eq!(
            fuso(&t, &[t[0].0 + 7200, t[0].0 + 7500, t[1].0 + 7200]),
            120
        );
        assert_eq!(fuso(&t, &[t[0].0 + 3600, t[1].0 + 3600]), 60);
        assert_eq!(fuso(&t, &[t[0].0 - 4 * 3600, t[1].0 - 4 * 3600]), -240);
    }
}
