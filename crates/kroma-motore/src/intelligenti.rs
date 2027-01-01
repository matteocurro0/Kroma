//! Masks that find what they cover: the subject, the sky, people and their parts, the object under
//! a touch. Small models run on the device (`modelli/`), and what they find is kept in the mask as
//! a grid, so developing and exporting never run them again. LightCraft lays the grid on the
//! photo, following its edges.

use crate::acceleratore::Rete;
use crate::develop::{Mask, MaskComponent, MaskShape, SegMask};
use crate::{DevelopSettings, Foto, RenderRequest, StageCache};
use lightcraft_geom::Point;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};
use tract_onnx::prelude::*;

mod passanti;
pub use passanti::passanti;

/// What can be found by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cosa {
    /// What the photo is about.
    Soggetto,
    /// All the rest.
    Sfondo,
    /// The sky.
    Cielo,
    /// Everyone in the photo.
    Persone,
    /// The skin of faces, without eyes and mouth.
    Viso,
    /// The other skin.
    Corpo,
    /// Hair.
    Capelli,
    /// Clothes.
    Vestiti,
    /// Eyes.
    Occhi,
    /// Lips.
    Labbra,
    /// What the lips leave open.
    Denti,
    /// Eyebrows.
    Sopracciglia,
    /// What is near, the more the nearer.
    Vicino,
    /// What is far, the more the farther.
    Lontano,
}

impl Cosa {
    /// In the order the interface shows them.
    pub const TUTTE: [Self; 14] = [
        Self::Soggetto,
        Self::Sfondo,
        Self::Cielo,
        Self::Persone,
        Self::Viso,
        Self::Corpo,
        Self::Capelli,
        Self::Vestiti,
        Self::Occhi,
        Self::Labbra,
        Self::Denti,
        Self::Sopracciglia,
        Self::Vicino,
        Self::Lontano,
    ];

    /// The name kept in the mask.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Soggetto => "subject",
            Self::Sfondo => "background",
            Self::Cielo => "sky",
            Self::Persone => "people",
            Self::Viso => "face skin",
            Self::Corpo => "body skin",
            Self::Capelli => "hair",
            Self::Vestiti => "clothes",
            Self::Occhi => "eyes",
            Self::Labbra => "lips",
            Self::Denti => "teeth",
            Self::Sopracciglia => "eyebrows",
            Self::Vicino => "near",
            Self::Lontano => "far",
        }
    }

    /// What `forma` was found as.
    #[must_use]
    pub fn di(forma: &MaskShape) -> Option<Self> {
        match forma {
            MaskShape::Prompt { text, .. } => Self::TUTTE.into_iter().find(|c| c.id() == text),
            _ => None,
        }
    }
}

/// `cosa` still to be found: what [`ritrova`] looks for on a photo.
#[must_use]
pub fn da_cercare(cosa: Cosa) -> MaskShape {
    MaskShape::Prompt {
        text: cosa.id().to_owned(),
        seg: None,
        detail: Vec::new(),
        edge: 0.0,
    }
}

/// Where the networks tell what they are doing: if one brings the app down, the last line of the
/// log names it.
static DIARIO: OnceLock<fn(&str)> = OnceLock::new();

/// Has the networks tell `f` what they do. Only the first call counts.
pub fn diario(f: fn(&str)) {
    let _ = DIARIO.set(f);
}

pub(crate) fn annota(cosa: &str) {
    if let Some(f) = DIARIO.get() {
        f(cosa);
    }
}

/// A network of `modelli/`, for pictures of one size.
pub(crate) struct Modello {
    nome: &'static str,
    dati: &'static [u8],
    forma: [usize; 4],
    rete: Arc<Rete>,
    /// How it runs without ONNX Runtime.
    tract: OnceLock<Option<Arc<TypedRunnableModel>>>,
}

macro_rules! modelli {
    ($($nome:ident, $file:literal, $forma:expr;)*) => {$(
        pub(crate) fn $nome() -> &'static Modello {
            static M: OnceLock<Modello> = OnceLock::new();
            M.get_or_init(|| {
                Modello::nuovo(
                    $file,
                    include_bytes!(concat!("../modelli/", $file, ".onnx")),
                    $forma,
                )
            })
        }
    )*
        /// All of them, to try them.
        #[cfg(test)]
        pub(crate) fn tutte() -> Vec<&'static Modello> {
            vec![$($nome()),*]
        }
    };
}
modelli! {
    rete_soggetto, "soggetto", [1, 3, 320, 320];
    rete_tocco, "tocco", [1, 512, 512, 4];
    rete_persone, "persone", [1, 256, 256, 3];
    rete_volto, "volto", [1, 256, 256, 3];
    rete_profondita, "profondita", [1, 3, 518, 518];
    rete_cancella, "cancella", [1, 4, 512, 512];
    rete_oggetti, "oggetti", [1, 3, 416, 416];
}

impl Modello {
    fn nuovo(nome: &'static str, dati: &'static [u8], forma: [usize; 4]) -> Self {
        Self {
            nome,
            dati,
            forma,
            rete: Arc::new(Rete::nuova(nome, forma.to_vec(), move || dati.into())),
            tract: OnceLock::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn nome(&self) -> &'static str {
        self.nome
    }

    #[cfg(test)]
    pub(crate) fn forma(&self) -> &[usize] {
        &self.forma
    }

    #[cfg(test)]
    pub(crate) fn rete(&self) -> &Arc<Rete> {
        &self.rete
    }

    /// What the network answers to `dati`: from the fastest there is that can be trusted.
    pub(crate) fn esegui(&self, dati: &[f32]) -> Option<Vec<Vec<f32>>> {
        annota(&format!("network {}: runs", self.nome));
        let o = self.rete.esegui(dati, &|d| {
            self.rete
                .sul_processore(d)
                .or_else(|| self.con_tract(d))
                .ok_or_else(|| "it does not run".to_owned())
        });
        annota(&match &o {
            Ok(_) => format!("network {}: done", self.nome),
            Err(e) => format!("network {}: {e}", self.nome),
        });
        o.ok()
    }

    pub(crate) fn con_tract(&self, dati: &[f32]) -> Option<Vec<Vec<f32>>> {
        let m = self
            .tract
            .get_or_init(|| {
                annota(&format!("network {}: preparing", self.nome));
                tract_onnx::onnx()
                    .model_for_read(&mut &self.dati[..])
                    .and_then(|m| m.with_input_fact(0, f32::fact(self.forma).into()))
                    .and_then(|m| m.into_optimized())
                    .and_then(|m| m.into_runnable())
                    .inspect_err(|e| annota(&format!("network {}: {e}", self.nome)))
                    .ok()
            })
            .as_ref()?;
        let t = Tensor::from_shape(&self.forma, dati).ok()?;
        let out = m.run(tvec!(t.into())).ok()?;
        out.iter()
            .map(|t| {
                Some(
                    t.to_plain_array_view::<f32>()
                        .ok()?
                        .iter()
                        .copied()
                        .collect(),
                )
            })
            .collect()
    }
}

/// A part of the photo, normalized: x0, y0, x1, y1.
type Zona = [f64; 4];
const TUTTA: Zona = [0.0, 0.0, 1.0, 1.0];

/// Past this a grid is wholly in or wholly out.
const SICURO: f32 = 15.0;

/// The photo as the models see it: whole, upright, as shot.
pub struct Vista {
    w: usize,
    h: usize,
    /// sRGB, 0…1.
    dati: Vec<[f32; 3]>,
}

/// The long side the models look at: enough for a second, closer look at a part.
const LATO: usize = 1600;

/// What [`vista`] depends on, to know whether one made before still holds: how the photo is
/// turned, and what is erased from it.
#[must_use]
pub fn segno(foto: &Foto, s: &DevelopSettings) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (s.orientation as u8).hash(&mut h);
    if !s.erase.is_empty() {
        crate::cancella::pronta(&foto.percorso, s).hash(&mut h);
        serde_json::to_string(&s.erase)
            .unwrap_or_default()
            .hash(&mut h);
    }
    h.finish()
}

/// Prepares `foto`, turned as `s` turns it and without what was erased, for [`trova`] and
/// [`tocca`]. The adjustments do not count: what is found does not depend on them.
#[must_use]
pub fn vista(foto: &Foto, s: &DevelopSettings) -> Vista {
    let mut n = foto.impostazioni_iniziali();
    let d = DevelopSettings::default();
    n.orientation = s.orientation;
    n.crop = d.crop;
    n.optics = d.optics;
    n.geometry = d.geometry;
    let img = lightcraft_pipeline::render_cached(
        &crate::cancella::senza(&foto.percorso, foto.sorgente.clone(), &s.erase),
        &foto.info,
        &n,
        &RenderRequest::fit(LATO, LATO),
        &StageCache::default(),
    )
    .image;
    Vista::nuova(img.width, img.height, &img.data)
}

impl Vista {
    /// From sRGB pixels. A dark photo is brightened: the models learnt on well exposed ones.
    fn nuova(w: usize, h: usize, px: &[[u8; 4]]) -> Self {
        let mut dati: Vec<[f32; 3]> = px
            .iter()
            .map(|p| [p[0], p[1], p[2]].map(|v| f32::from(v) / 255.0))
            .collect();
        let mut luce: Vec<f32> = dati
            .iter()
            .step_by(37)
            .map(|p| p[0].max(p[1]).max(p[2]))
            .collect();
        if !luce.is_empty() {
            let i = luce.len() * 95 / 100;
            let chiaro = *luce.select_nth_unstable_by(i, f32::total_cmp).1;
            let k = (0.8 / chiaro.max(0.05)).clamp(1.0, 4.0);
            if k > 1.05 {
                for p in &mut dati {
                    *p = p.map(|v| (v * k).min(1.0));
                }
            }
        }
        Self { w, h, dati }
    }

    /// Its sides, in pixels.
    pub(crate) fn lati(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// The whole photo on `n × n`.
    pub(crate) fn piccola(&self, n: usize) -> Vec<[f32; 3]> {
        self.ritaglia(TUTTA, n, n)
    }

    /// `z` stretched to `lw × lh`, averaged when it shrinks.
    pub(crate) fn ritaglia(&self, z: Zona, lw: usize, lh: usize) -> Vec<[f32; 3]> {
        let (x0, y0) = (z[0] * self.w as f64, z[1] * self.h as f64);
        let (kx, ky) = (
            (z[2] - z[0]) * self.w as f64 / lw as f64,
            (z[3] - z[1]) * self.h as f64 / lh as f64,
        );
        let (nx, ny) = ((kx.ceil() as usize).max(1), (ky.ceil() as usize).max(1));
        let punto = |x: f64, y: f64| -> [f32; 3] {
            let (x, y) = (
                (x - 0.5).clamp(0.0, (self.w - 1) as f64),
                (y - 0.5).clamp(0.0, (self.h - 1) as f64),
            );
            let (a, b) = (x as usize, y as usize);
            let (c, d) = ((a + 1).min(self.w - 1), (b + 1).min(self.h - 1));
            let (u, v) = ((x - a as f64) as f32, (y - b as f64) as f32);
            let p = |x: usize, y: usize| self.dati[y * self.w + x];
            std::array::from_fn(|k| {
                let sopra = p(a, b)[k] * (1.0 - u) + p(c, b)[k] * u;
                let sotto = p(a, d)[k] * (1.0 - u) + p(c, d)[k] * u;
                sopra * (1.0 - v) + sotto * v
            })
        };
        let mut out = Vec::with_capacity(lw * lh);
        let n = (nx * ny) as f32;
        for y in 0..lh {
            for x in 0..lw {
                let mut s = [0f32; 3];
                for j in 0..ny {
                    for i in 0..nx {
                        let p = punto(
                            x0 + (x as f64 + (i as f64 + 0.5) / nx as f64) * kx,
                            y0 + (y as f64 + (j as f64 + 0.5) / ny as f64) * ky,
                        );
                        for k in 0..3 {
                            s[k] += p[k];
                        }
                    }
                }
                out.push(s.map(|v| v / n));
            }
        }
        out
    }
}

/// A square grid of logits over a part of the photo.
struct Griglia {
    lato: usize,
    zona: Zona,
    l: Vec<f32>,
}

impl Griglia {
    /// How much of its part it takes.
    fn quota(&self) -> f64 {
        self.l.iter().filter(|v| **v > 0.0).count() as f64 / self.l.len().max(1) as f64
    }

    /// Where what it takes is, on the photo; `None` when it takes nothing.
    fn dove(&self) -> Option<Zona> {
        let n = self.lato;
        // A row or a column counts with a few cells in it, not with a stray one.
        let minimo = (n / 80).max(1);
        let riga = |y: usize| (0..n).filter(|x| self.l[y * n + x] > 0.0).count() >= minimo;
        let colonna = |x: usize| (0..n).filter(|y| self.l[y * n + x] > 0.0).count() >= minimo;
        let (x0, x1) = (
            (0..n).find(|x| colonna(*x))?,
            (0..n).rfind(|x| colonna(*x))?,
        );
        let (y0, y1) = ((0..n).find(|y| riga(*y))?, (0..n).rfind(|y| riga(*y))?);
        let (w, h) = (self.zona[2] - self.zona[0], self.zona[3] - self.zona[1]);
        let k = n as f64;
        Some([
            self.zona[0] + w * x0 as f64 / k,
            self.zona[1] + h * y0 as f64 / k,
            self.zona[0] + w * (x1 + 1) as f64 / k,
            self.zona[1] + h * (y1 + 1) as f64 / k,
        ])
    }

    /// The same on a grid `k` times finer.
    fn fitta(&self, k: usize) -> Self {
        let (n, m) = (self.lato, self.lato * k);
        let l = (0..m * m)
            .map(|i| {
                campiona(
                    &self.l,
                    n,
                    n,
                    (i % m) as f64 / k as f64,
                    (i / m) as f64 / k as f64,
                    k,
                )
            })
            .collect();
        Self {
            lato: m,
            zona: self.zona,
            l,
        }
    }

    fn capovolta(mut self) -> Self {
        self.l.iter_mut().for_each(|v| *v = -*v);
        self
    }

    fn maschera(&self) -> SegMask {
        if self.zona == TUTTA {
            SegMask::from_logits(self.lato, &self.l)
        } else {
            SegMask::from_logits_in(self.lato, &self.l, self.zona)
        }
    }
}

/// The value of a `w × h` grid at the middle of a cell `k` times smaller whose corner is at
/// (`x`, `y`).
fn campiona(l: &[f32], w: usize, h: usize, x: f64, y: f64, k: usize) -> f32 {
    let mezzo = 0.5 / k as f64 - 0.5;
    let x = (x + mezzo).clamp(0.0, (w - 1) as f64);
    let y = (y + mezzo).clamp(0.0, (h - 1) as f64);
    let (a, b) = (x as usize, y as usize);
    let (c, d) = ((a + 1).min(w - 1), (b + 1).min(h - 1));
    let (u, t) = ((x - a as f64) as f32, (y - b as f64) as f32);
    (l[b * w + a] * (1.0 - u) + l[b * w + c] * u) * (1.0 - t)
        + (l[d * w + a] * (1.0 - u) + l[d * w + c] * u) * t
}

fn allarga(z: Zona, k: f64) -> Zona {
    let (dx, dy) = ((z[2] - z[0]) * k, (z[3] - z[1]) * k);
    [
        (z[0] - dx).max(0.0),
        (z[1] - dy).max(0.0),
        (z[2] + dx).min(1.0),
        (z[3] + dy).min(1.0),
    ]
}

fn area(z: Zona) -> f64 {
    (z[2] - z[0]) * (z[3] - z[1])
}

/// Below this much of the photo, nothing was found.
const POCO: f64 = 0.0004;

/// Looks at the whole photo, then closer at where something was found.
fn due_sguardi(guarda: impl Fn(Zona) -> Option<Griglia>) -> Option<(Griglia, Option<Griglia>)> {
    let g = guarda(TUTTA)?;
    let z = allarga(g.dove()?, 0.12);
    let vicino = (area(z) < 0.72).then(|| guarda(z)).flatten();
    // The closer look must agree that there is something.
    let vicino = vicino.filter(|v| v.quota() > 0.05);
    let quanto = vicino
        .as_ref()
        .map_or_else(|| g.quota(), |v| v.quota() * area(v.zona));
    (quanto > POCO).then_some((g, vicino))
}

fn logit(p: f32) -> f32 {
    let p = p.clamp(1e-6, 1.0 - 1e-6);
    (p / (1.0 - p)).ln().clamp(-SICURO, SICURO)
}

fn soggetto(v: &Vista, z: Zona) -> Option<Griglia> {
    const N: usize = 320;
    let img = v.ritaglia(z, N, N);
    let massimo = img.iter().flatten().fold(1e-3f32, |a, b| a.max(*b));
    let (media, scarto) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
    let mut dati = Vec::with_capacity(3 * N * N);
    for k in 0..3 {
        dati.extend(img.iter().map(|p| (p[k] / massimo - media[k]) / scarto[k]));
    }
    let out = rete_soggetto().esegui(&dati)?;
    let p = out.first()?;
    // As its authors do: what it is surest of counts as sure. Not when it is sure of nothing.
    let (a, b) = p
        .iter()
        .fold((1f32, 0f32), |(a, b), v| (a.min(*v), b.max(*v)));
    if b < 0.35 {
        return None;
    }
    Some(Griglia {
        lato: N,
        zona: z,
        l: p.iter().map(|v| logit((v - a) / (b - a))).collect(),
    })
}

/// The object under `punti`, as the model sees it.
fn oggetto(v: &Vista, z: Zona, punti: &[Point]) -> Option<Griglia> {
    const N: usize = 512;
    let mut dati: Vec<f32> = v
        .ritaglia(z, N, N)
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 0.0])
        .collect();
    let mut dentro = false;
    for p in punti {
        let x = (p.x - z[0]) / (z[2] - z[0]) * N as f64;
        let y = (p.y - z[1]) / (z[3] - z[1]) * N as f64;
        if !(0.0..N as f64).contains(&x) || !(0.0..N as f64).contains(&y) {
            continue;
        }
        dentro = true;
        for j in (y as usize).saturating_sub(6)..=(y as usize + 6).min(N - 1) {
            for i in (x as usize).saturating_sub(6)..=(x as usize + 6).min(N - 1) {
                if (i as f64 + 0.5 - x).hypot(j as f64 + 0.5 - y) < 6.0 {
                    dati[(j * N + i) * 4 + 3] = 1.0;
                }
            }
        }
    }
    if !dentro {
        return None;
    }
    let out = rete_tocco().esegui(&dati)?;
    Some(Griglia {
        lato: N,
        zona: z,
        l: out.first()?.iter().map(|p| logit(*p)).collect(),
    })
}

/// The points of a line drawn around something, as an object's touches: this many are the line,
/// and the ones after it are touches. Nobody touches an object that many times.
pub const CONTORNO: usize = 40;

/// The touches of an object: the line around it, if it was drawn, and the single touches.
#[must_use]
pub fn dividi(hint: &[Point]) -> (&[Point], &[Point]) {
    if hint.len() >= CONTORNO {
        hint.split_at(CONTORNO)
    } else {
        (&[], hint)
    }
}

/// A line drawn by hand as [`CONTORNO`] points at the same distance, closed. `None` when it goes
/// around nothing.
#[must_use]
pub fn contorno(linea: &[Point]) -> Option<Vec<Point>> {
    let n = linea.len();
    let passo = |i: usize| {
        let (a, b) = (linea[i], linea[(i + 1) % n]);
        (b.x - a.x).hypot(b.y - a.y)
    };
    let lungo: f64 = (0..n).map(passo).sum();
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (linea[i], linea[(i + 1) % n]);
            a.x.mul_add(b.y, -(b.x * a.y)) / 2.0
        })
        .sum();
    if n < 3 || area.abs() < 4e-5 {
        return None;
    }
    let mut v = Vec::with_capacity(CONTORNO);
    let (mut i, mut fatto) = (0, 0.0);
    for k in 0..CONTORNO {
        let meta = lungo * k as f64 / CONTORNO as f64;
        while i + 1 < n && fatto + passo(i) < meta {
            fatto += passo(i);
            i += 1;
        }
        let (a, b) = (linea[i], linea[(i + 1) % n]);
        let t = ((meta - fatto) / passo(i).max(1e-9)).clamp(0.0, 1.0);
        v.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
    }
    Some(v)
}

/// How far `p` is inside a closed line, on a photo `asp` wide for 1 high; negative outside.
fn nella_linea(linea: &[Point], p: Point, asp: f64) -> f64 {
    let mut pari = false;
    let mut vicino = f64::MAX;
    for (i, a) in linea.iter().enumerate() {
        let b = linea[(i + 1) % linea.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            pari = !pari;
        }
        let (ax, ay, bx, by) = (a.x * asp, a.y, b.x * asp, b.y);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((p.x * asp - ax) * dx + (p.y - ay) * dy) / dx.mul_add(dx, dy * dy).max(1e-12))
            .clamp(0.0, 1.0);
        vicino = vicino.min((p.x * asp - ax - dx * t).hypot(p.y - ay - dy * t));
    }
    if pari { vicino } else { -vicino }
}

/// What to touch for the model to find what a line goes around: the points deepest inside it.
fn cuore(linea: &[Point], asp: f64) -> Vec<Point> {
    let limiti = linea.iter().fold([1f64, 1.0, 0.0, 0.0], |z, p| {
        [z[0].min(p.x), z[1].min(p.y), z[2].max(p.x), z[3].max(p.y)]
    });
    let mut v: Vec<(f64, Point)> = (0..169)
        .map(|i| {
            let k = |n: usize| (n as f64 + 0.5) / 13.0;
            let p = Point::new(
                limiti[0] + (limiti[2] - limiti[0]) * k(i % 13),
                limiti[1] + (limiti[3] - limiti[1]) * k(i / 13),
            );
            (nella_linea(linea, p, asp), p)
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fondo = v[0].0;
    v.retain(|(d, _)| *d > fondo * 0.6);
    v.into_iter().map(|(_, p)| p).collect()
}

/// The object under the touches `si`, without what is under `no`; if they begin with a line drawn
/// around it ([`contorno`]), what is inside. `None` when nothing stands out.
#[must_use]
pub fn tocca(v: &Vista, si: &[Point], no: &[Point]) -> Option<MaskShape> {
    let (linea, tocchi) = dividi(si);
    let asp = v.w as f64 / v.h.max(1) as f64;
    let mut punti = tocchi.to_vec();
    if !linea.is_empty() {
        punti.extend(cuore(linea, asp));
    }
    let guarda = |z: Zona| {
        let mut g = oggetto(v, z, &punti)?;
        if !linea.is_empty() {
            chiudi(&mut g, linea, tocchi, asp);
        }
        if let Some(via) = (!no.is_empty()).then(|| oggetto(v, z, no)).flatten() {
            for (a, b) in g.l.iter_mut().zip(&via.l) {
                *a = a.min(-b);
            }
        }
        Some(g)
    };
    let (g, vicino) = due_sguardi(guarda)?;
    Some(MaskShape::Object {
        hint: si.to_vec(),
        exclude: no.to_vec(),
        seg: Some(g.maschera()),
        detail: vicino.iter().map(Griglia::maschera).collect(),
        edge: 0.0,
    })
}

/// Keeps in `g` only what the line goes around. When the model sees next to nothing in there, or
/// everything (a patch of wall, a shadow), what is inside the line is taken as it was drawn.
fn chiudi(g: &mut Griglia, linea: &[Point], tocchi: &[Point], asp: f64) {
    // How loosely a hand goes around something, in heights of the photo.
    const AGIO: f64 = 0.006;
    let n = g.lato;
    let (w, h) = (g.zona[2] - g.zona[0], g.zona[3] - g.zona[1]);
    let campo: Vec<f64> = (0..n * n)
        .map(|i| {
            let p = Point::new(
                g.zona[0] + w * ((i % n) as f64 + 0.5) / n as f64,
                g.zona[1] + h * ((i / n) as f64 + 0.5) / n as f64,
            );
            nella_linea(linea, p, asp)
        })
        .collect();
    let (mut tutti, mut presi) = (0usize, 0usize);
    for (d, l) in campo.iter().zip(&g.l) {
        if *d > 0.0 {
            tutti += 1;
            presi += usize::from(*l > 0.0);
        }
    }
    let a_mano = tutti > 0 && (presi as f64) < tutti as f64 * 0.12;
    // Something touched outside the line is wanted too.
    let fuori = tocchi.iter().any(|p| nella_linea(linea, *p, asp) < 0.0);
    for (l, d) in g.l.iter_mut().zip(&campo) {
        let bordo = (((d + AGIO) / AGIO * 6.0) as f32).clamp(-SICURO, SICURO);
        if a_mano {
            *l = l.max(((d / AGIO * 6.0) as f32).clamp(-SICURO, SICURO));
        } else if !fuori {
            *l = l.min(bordo);
        }
    }
}

/// The classes of the people model.
const FONDO: usize = 0;
const CAPELLI: usize = 1;
const CORPO: usize = 2;
const VISO: usize = 3;
const VESTITI: usize = 4;

/// The people model's answer, class by class.
struct Gente {
    zona: Zona,
    l: Vec<f32>,
}

impl Gente {
    const N: usize = 256;

    fn guarda(v: &Vista, z: Zona) -> Option<Self> {
        let n = Self::N;
        let dati: Vec<f32> = v.ritaglia(z, n, n).into_iter().flatten().collect();
        let mut out = rete_persone().esegui(&dati)?;
        Some(Self {
            zona: z,
            l: out.swap_remove(0),
        })
    }

    /// How surely each cell is one of `classi`.
    fn di(&self, classi: &[usize]) -> Griglia {
        let l = self
            .l
            .as_chunks::<6>()
            .0
            .iter()
            .map(|c| {
                let somma = |si: bool| -> f32 {
                    (0..6)
                        .filter(|k| classi.contains(k) == si)
                        .map(|k| c[k].exp())
                        .sum::<f32>()
                        .max(1e-9)
                };
                // The answers are close together: sharpened to the range a grid uses.
                (1.6 * (somma(true) / somma(false)).ln()).clamp(-SICURO, SICURO)
            })
            .collect();
        Griglia {
            lato: Self::N,
            zona: self.zona,
            l,
        }
    }

    fn persone(&self) -> Griglia {
        self.di(&[1, 2, 3, 4, 5])
    }
}

/// The faces, as squares around the patches of face skin, largest first.
fn volti(v: &Vista, g: &Griglia) -> Vec<Zona> {
    let n = g.lato;
    let mut visto = vec![false; n * n];
    let mut trovati = Vec::new();
    for i in 0..n * n {
        if visto[i] || g.l[i] <= 0.0 {
            continue;
        }
        let (mut coda, mut k) = (vec![i], 0);
        visto[i] = true;
        let (mut x0, mut y0, mut x1, mut y1) = (n, n, 0, 0);
        while let Some(&j) = coda.get(k) {
            k += 1;
            let (x, y) = (j % n, j / n);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for (a, b) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if a < n && b < n && !visto[b * n + a] && g.l[b * n + a] > 0.0 {
                    visto[b * n + a] = true;
                    coda.push(b * n + a);
                }
            }
        }
        if coda.len() >= 30 {
            trovati.push((coda.len(), [x0, y0, x1 + 1, y1 + 1]));
        }
    }
    trovati.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let (w, h) = (g.zona[2] - g.zona[0], g.zona[3] - g.zona[1]);
    trovati
        .into_iter()
        .take(crate::develop::segmask::MAX_DETAIL)
        .map(|(_, r)| {
            let r = r.map(|v| v as f64 / n as f64);
            let (x0, x1) = (g.zona[0] + w * r[0], g.zona[0] + w * r[2]);
            let (y0, y1) = (g.zona[1] + h * r[1], g.zona[1] + h * r[3]);
            // A square in pixels, with room around the face.
            let lato = ((x1 - x0) * v.w as f64).max((y1 - y0) * v.h as f64) * 0.8;
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (dx, dy) = (lato / v.w as f64, lato / v.h as f64);
            [cx - dx, cy - dy, cx + dx, cy + dy]
        })
        .collect()
}

/// The outlines of a face, as places in the model's points.
const OCCHI: [&[usize]; 2] = [
    &[
        33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
    ],
    &[
        263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
    ],
];
const LABBRA: &[usize] = &[
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
const BOCCA: &[usize] = &[
    78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
];
const SOPRACCIGLIA: [&[usize]; 2] = [
    &[70, 63, 105, 66, 107, 55, 65, 52, 53, 46],
    &[300, 293, 334, 296, 336, 285, 295, 282, 283, 276],
];

/// A face's points on the photo, when `z` holds one.
fn punti_volto(v: &Vista, z: Zona) -> Option<Vec<(f64, f64)>> {
    const N: usize = 256;
    let dati: Vec<f32> = v.ritaglia(z, N, N).into_iter().flatten().collect();
    let out = rete_volto().esegui(&dati)?;
    // The second answer is how likely a face is there.
    if *out.get(1)?.first()? < 0.5 {
        return None;
    }
    let (w, h) = (z[2] - z[0], z[3] - z[1]);
    Some(
        out[0]
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| {
                (
                    z[0] + w * f64::from(p[0]) / N as f64,
                    z[1] + h * f64::from(p[1]) / N as f64,
                )
            })
            .collect(),
    )
}

/// The faces' eyes: how open the least open pair is, its height over its width. `None` when no face
/// is large enough to tell. A pair counts by its more open eye: a wink, or a face half turned, is
/// not two eyes shut.
pub(crate) fn occhi_aperti(img: &crate::Rgba8) -> Option<f64> {
    let v = Vista::nuova(img.width, img.height, &img.data);
    let tutto = Gente::guarda(&v, TUTTA)?;
    let z = allarga(tutto.persone().dove()?, 0.1);
    let vicino = if area(z) < 0.8 {
        Gente::guarda(&v, z)?
    } else {
        tutto
    };
    volti(&v, &vicino.di(&[VISO]))
        .into_iter()
        // A face of a few pixels says nothing of its eyes.
        .filter(|f| (f[2] - f[0]) * v.w as f64 > 90.0)
        .filter_map(|f| punti_volto(&v, f))
        .map(|p| {
            let d = |a: usize, b: usize| {
                ((p[a].0 - p[b].0) * v.w as f64).hypot((p[a].1 - p[b].1) * v.h as f64)
            };
            let occhio = |su: [usize; 2], giu: [usize; 2], lati: [usize; 2]| {
                (d(su[0], giu[0]) + d(su[1], giu[1])) / (2.0 * d(lati[0], lati[1])).max(1e-6)
            };
            occhio([160, 158], [144, 153], [33, 133]).max(occhio(
                [385, 387],
                [380, 373],
                [362, 263],
            ))
        })
        .min_by(f64::total_cmp)
}

/// How far (`x`, `y`) is inside a closed outline (below zero: outside).
fn dentro(giro: &[(f64, f64)], x: f64, y: f64) -> f64 {
    let (mut d, mut c) = (f64::MAX, false);
    for (i, a) in giro.iter().enumerate() {
        let b = giro[(i + 1) % giro.len()];
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let t =
            (((x - a.0) * ex + (y - a.1) * ey) / (ex * ex + ey * ey).max(1e-12)).clamp(0.0, 1.0);
        d = d.min((x - a.0 - ex * t).hypot(y - a.1 - ey * t));
        if (a.1 > y) != (b.1 > y) && x < ex * (y - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
    }
    if c { d } else { -d }
}

/// The outlines `giri` of a face, without `buchi`, on a grid that covers them.
fn contorni(v: &Vista, punti: &[(f64, f64)], giri: &[&[usize]], buchi: &[&[usize]]) -> Griglia {
    const N: usize = 192;
    let (w, h) = (v.w as f64, v.h as f64);
    let forma = |g: &[usize]| -> Vec<(f64, f64)> {
        g.iter()
            .map(|i| (punti[*i].0 * w, punti[*i].1 * h))
            .collect()
    };
    let giri: Vec<_> = giri.iter().map(|g| forma(g)).collect();
    let buchi: Vec<_> = buchi.iter().map(|g| forma(g)).collect();
    let mut z = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in giri.iter().flatten() {
        z = [z[0].min(*x), z[1].min(*y), z[2].max(*x), z[3].max(*y)];
    }
    let bordo = 0.25 * (z[2] - z[0]).max(z[3] - z[1]).max(4.0);
    let z = [
        ((z[0] - bordo) / w).max(0.0),
        ((z[1] - bordo) / h).max(0.0),
        ((z[2] + bordo) / w).min(1.0),
        ((z[3] + bordo) / h).min(1.0),
    ];
    // The edge is as soft as a hundredth of the outline.
    let morbido = (bordo / 25.0).max(0.3);
    let l = (0..N * N)
        .map(|i| {
            let x = (z[0] + (z[2] - z[0]) * ((i % N) as f64 + 0.5) / N as f64) * w;
            let y = (z[1] + (z[3] - z[1]) * ((i / N) as f64 + 0.5) / N as f64) * h;
            let su = giri
                .iter()
                .map(|g| dentro(g, x, y))
                .fold(f64::MIN, f64::max);
            let giu = buchi
                .iter()
                .map(|g| -dentro(g, x, y))
                .fold(f64::MAX, f64::min);
            ((su.min(giu) / morbido) as f32).clamp(-SICURO, SICURO)
        })
        .collect();
    Griglia {
        lato: N,
        zona: z,
        l,
    }
}

/// Where people, or a part of them, are: on the whole photo and closer. A part of a face has no
/// whole-photo grid: the engine makes the edges follow the photo's light as far as the widest
/// grid is uncertain, and the white of an eye is as light as the skin.
fn persone(v: &Vista, cosa: Cosa) -> Option<(Option<Griglia>, Vec<Griglia>)> {
    let tutto = Gente::guarda(v, TUTTA)?;
    let sagoma = tutto.persone();
    let z = allarga(sagoma.dove()?, 0.1);
    let vicino = if area(z) < 0.8 {
        Gente::guarda(v, z)?
    } else {
        Gente {
            zona: TUTTA,
            l: tutto.l.clone(),
        }
    };
    // Someone is there only if the model is sure somewhere.
    let gente = vicino.persone();
    let conta = |k: f32| gente.l.iter().filter(|l| **l > k).count() as f64;
    if gente.quota() * area(z) < 0.002 || conta(4.0) < 0.5 * conta(0.0) {
        return None;
    }
    let classi: &[usize] = match cosa {
        Cosa::Persone => &[1, 2, 3, 4, 5],
        Cosa::Viso => &[VISO],
        Cosa::Corpo => &[CORPO],
        Cosa::Capelli => &[CAPELLI],
        Cosa::Vestiti => &[VESTITI],
        _ => &[],
    };
    debug_assert!(!classi.contains(&FONDO));
    if !classi.is_empty() {
        let (g, mut d) = (tutto.di(classi), vicino.di(classi));
        if d.quota() * area(d.zona) < POCO {
            return None;
        }
        if cosa == Cosa::Viso {
            // Eyes, eyebrows and mouth are not skin: cut out on a grid fine enough for them.
            d = d.fitta(3);
            for f in volti(v, &d) {
                let Some(p) = punti_volto(v, f) else { continue };
                let via = |g: &[usize]| -> Vec<(f64, f64)> {
                    g.iter()
                        .map(|i| (p[*i].0 * v.w as f64, p[*i].1 * v.h as f64))
                        .collect()
                };
                let giri = [
                    via(OCCHI[0]),
                    via(OCCHI[1]),
                    via(LABBRA),
                    via(SOPRACCIGLIA[0]),
                    via(SOPRACCIGLIA[1]),
                ];
                let n = d.lato;
                let cella = (d.zona[2] - d.zona[0]) * v.w as f64 / n as f64;
                for (i, l) in d.l.iter_mut().enumerate() {
                    let x = d.zona[0] + (d.zona[2] - d.zona[0]) * ((i % n) as f64 + 0.5) / n as f64;
                    let y = d.zona[1] + (d.zona[3] - d.zona[1]) * ((i / n) as f64 + 0.5) / n as f64;
                    if x < f[0] || x > f[2] || y < f[1] || y > f[3] {
                        continue;
                    }
                    for g in &giri {
                        let k = -dentro(g, x * v.w as f64, y * v.h as f64) / cella * 4.0;
                        *l = l.min((k as f32).clamp(-SICURO, SICURO));
                    }
                }
            }
            return Some((None, vec![d]));
        }
        return Some((Some(g), vec![d]));
    }
    // The small parts of a face, from its points.
    let parti: Vec<_> = volti(v, &vicino.di(&[VISO]))
        .into_iter()
        .filter_map(|z| punti_volto(v, z))
        .filter_map(|p| {
            Some(match cosa {
                Cosa::Occhi => contorni(v, &p, &OCCHI, &[]),
                Cosa::Labbra => contorni(v, &p, &[LABBRA], &[BOCCA]),
                Cosa::Sopracciglia => contorni(v, &p, &SOPRACCIGLIA, &[]),
                _ => {
                    // A shut mouth shows no teeth.
                    let (su, giu) = (p[13], p[14]);
                    let (a, b) = (p[78], p[308]);
                    let alta = (giu.1 - su.1) * v.h as f64;
                    let larga = ((b.0 - a.0) * v.w as f64).hypot((b.1 - a.1) * v.h as f64);
                    if alta < 0.06 * larga {
                        return None;
                    }
                    contorni(v, &p, &[BOCCA], &[])
                }
            })
        })
        .collect();
    if parti.is_empty() {
        return None;
    }
    Some((None, parti))
}

/// Cells of the depth network's answer, on a side.
const LATO_PROFONDITA: usize = 518;

/// How near everything is, as the model says it: the larger the nearer, on no scale.
fn distanze(v: &Vista) -> Option<Vec<f32>> {
    const N: usize = LATO_PROFONDITA;
    let img = v.ritaglia(TUTTA, N, N);
    let mut dati = Vec::with_capacity(3 * N * N);
    for k in 0..3 {
        dati.extend(img.iter().map(|p| p[k]));
    }
    let d = rete_profondita().esegui(&dati)?.swap_remove(0);
    (d.len() == N * N && d.iter().all(|x| x.is_finite())).then_some(d)
}

/// How near everything is, 0 the farthest … 1 the nearest, spread so that near and far each have
/// their share of the photo.
fn vicinanza(v: &Vista) -> Option<(usize, Vec<f32>)> {
    const N: usize = LATO_PROFONDITA;
    let d = distanze(v)?;
    let mut ordine: Vec<usize> = (0..d.len()).collect();
    ordine.sort_unstable_by(|a, b| d[*a].total_cmp(&d[*b]));
    let ultimo = (d.len() - 1) as f32;
    let (a, b) = (d[ordine[d.len() / 50]], d[ordine[d.len() * 49 / 50]]);
    if b - a < 1e-3 {
        return None;
    }
    let mut t = vec![0f32; d.len()];
    for (r, i) in ordine.iter().enumerate() {
        t[*i] = 0.65 * ((d[*i] - a) / (b - a)).clamp(0.0, 1.0) + 0.35 * r as f32 / ultimo;
    }
    Some((N, t))
}

/// The map a blur by depth follows ([`crate::develop::LensBlur::depth`]): nearness as a lens sees
/// it, the inverse of distance. `None` when everything is as far.
#[must_use]
pub fn profondita(v: &Vista) -> Option<SegMask> {
    const N: usize = LATO_PROFONDITA;
    let d = distanze(v)?;
    let mut ordine = d.clone();
    ordine.sort_unstable_by(f32::total_cmp);
    let (a, b) = (ordine[d.len() / 200], ordine[d.len() * 199 / 200]);
    if b - a < 1e-3 {
        return None;
    }
    let t: Vec<f32> = d
        .iter()
        .map(|d| (((d - a) / (b - a)).clamp(0.0, 1.0) * 2.0 - 1.0) * crate::develop::LensBlur::NEAR)
        .collect();
    Some(SegMask::from_logits(N, &t))
}

/// A mask that grows with how near (`vicino`) or far things are.
fn per_profondita(v: &Vista, vicino: bool) -> Option<Griglia> {
    let (lato, t) = vicinanza(v)?;
    Some(Griglia {
        lato,
        zona: TUTTA,
        l: t.iter()
            .map(|t| {
                let p = if vicino { *t } else { 1.0 - t };
                let p = ((p - 0.12) / 0.76).clamp(0.0, 1.0);
                logit(p * p * (3.0 - 2.0 * p))
            })
            .collect(),
    })
}

/// Finds `cosa` in the photo. `None` when it is not there.
#[must_use]
pub fn trova(v: &Vista, cosa: Cosa) -> Option<MaskShape> {
    let (g, vicini) = match cosa {
        Cosa::Soggetto | Cosa::Sfondo => {
            let (g, d) = due_sguardi(|z| soggetto(v, z))?;
            if cosa == Cosa::Sfondo {
                (
                    Some(g.capovolta()),
                    d.into_iter().map(Griglia::capovolta).collect(),
                )
            } else {
                (Some(g), d.into_iter().collect())
            }
        }
        Cosa::Cielo => (Some(cielo(v)?), Vec::new()),
        Cosa::Vicino => (Some(per_profondita(v, true)?), Vec::new()),
        Cosa::Lontano => (Some(per_profondita(v, false)?), Vec::new()),
        _ => persone(v, cosa)?,
    };
    Some(MaskShape::Prompt {
        text: cosa.id().to_owned(),
        seg: g.as_ref().map(Griglia::maschera),
        detail: vicini.iter().map(Griglia::maschera).collect(),
        edge: 0.0,
    })
}

/// Whether something in `s` that is not in `prima` was found on a photo (a mask, the depth a blur
/// follows): on another photo it has to be found again.
#[must_use]
pub fn da_ritrovare(s: &DevelopSettings, prima: &DevelopSettings) -> bool {
    let gia = &prima.masks;
    mappa_altrui(s, prima)
        || s.masks
            .iter()
            .flat_map(|m| &m.components)
            .any(|c| trovata(&c.shape) && !nota(c, gia))
}

/// Whether the blur of `s` follows the depth of a photo that is not the one `prima` was made on.
fn mappa_altrui(s: &DevelopSettings, prima: &DevelopSettings) -> bool {
    s.lens_blur.depth.is_some() && s.lens_blur.depth != prima.lens_blur.depth
}

fn trovata(f: &MaskShape) -> bool {
    matches!(f, MaskShape::Object { .. } | MaskShape::DepthRange { .. }) || Cosa::di(f).is_some()
}

fn nota(c: &MaskComponent, gia: &[Mask]) -> bool {
    gia.iter()
        .flat_map(|m| &m.components)
        .any(|g| g.shape == c.shape)
}

/// Finds again, on `foto`, what the masks of `s` that are not in `prima` were found as: a copied
/// mask follows the new photo. A part that is not there takes nothing. A copied blur follows the
/// new photo's depth, with its subject in focus.
pub fn ritrova(foto: &Foto, s: &mut DevelopSettings, prima: &DevelopSettings) {
    let gia = &prima.masks;
    let mut occhio: Option<Vista> = None;
    if mappa_altrui(s, prima) {
        let v = occhio.insert(vista(foto, s));
        crate::sfocatura::per_profondita(s, v, profondita(v));
    }
    let mut masks = std::mem::take(&mut s.masks);
    for c in masks.iter_mut().flat_map(|m| &mut m.components) {
        if !trovata(&c.shape) || nota(c, gia) {
            continue;
        }
        let v = occhio.get_or_insert_with(|| vista(foto, s));
        if let MaskShape::DepthRange { depth, .. } = &mut c.shape {
            *depth = profondita(v);
            continue;
        }
        let cosa = Cosa::di(&c.shape);
        let nuova = match (&c.shape, cosa) {
            (MaskShape::Object { hint, exclude, .. }, _) => tocca(v, hint, exclude),
            (_, Some(cosa)) => trova(v, cosa),
            _ => None,
        };
        if let MaskShape::Prompt { seg, detail, .. } | MaskShape::Object { seg, detail, .. } =
            &mut c.shape
        {
            (*seg, *detail) = match nuova {
                Some(
                    MaskShape::Prompt { seg, detail, .. } | MaskShape::Object { seg, detail, .. },
                ) => (seg, detail),
                // An empty grid: nothing to take, and no guess in its place.
                _ => (Some(SegMask::from_logits(8, &[-SICURO; 64])), Vec::new()),
            };
        }
    }
    s.masks = masks;
}

fn sfoca(a: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let passata = |a: &[f32], w: usize, h: usize, lungo: bool| -> Vec<f32> {
        let mut out = vec![0f32; a.len()];
        let (n, m) = if lungo { (w, h) } else { (h, w) };
        let at = |i: usize, j: usize| if lungo { j * w + i } else { i * w + j };
        for j in 0..m {
            let mut s = a[at(0, j)] * (r as f32 + 1.0);
            for i in 0..r {
                s += a[at(i.min(n - 1), j)];
            }
            for i in 0..n {
                s += a[at((i + r).min(n - 1), j)];
                if i > 0 {
                    s -= a[at((i - 1).saturating_sub(r), j)];
                } else {
                    s -= a[at(0, j)];
                }
                out[at(i, j)] = s / (2 * r + 1) as f32;
            }
        }
        out
    };
    passata(&passata(a, w, h, true), w, h, false)
}

/// Solves a small symmetric system, in place.
fn risolvi<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> [f64; N] {
    for i in 0..N {
        a[i][i] += 1e-9;
        for j in i + 1..N {
            let k = a[j][i] / a[i][i];
            for c in i..N {
                a[j][c] -= k * a[i][c];
            }
            b[j] -= k * b[i];
        }
    }
    for i in (0..N).rev() {
        for c in i + 1..N {
            b[i] -= a[i][c] * b[c];
        }
        b[i] /= a[i][i];
    }
    b
}

/// The sky: what grows from the top of the photo over smooth ground up to a clear edge, then all
/// that has its colours, also between branches.
fn cielo(v: &Vista) -> Option<Griglia> {
    const N: usize = 320;
    let k = N as f64 / v.w.max(v.h) as f64;
    let (w, h) = (
        ((v.w as f64 * k).round() as usize).max(16),
        ((v.h as f64 * k).round() as usize).max(16),
    );
    let lab: Vec<[f32; 3]> = v
        .ritaglia(TUTTA, w, h)
        .into_iter()
        .map(|p| {
            let l = p.map(lightcraft_color::transfer::srgb_to_linear);
            let c = [
                0.6274 * l[0] + 0.3293 * l[1] + 0.0433 * l[2],
                0.0691 * l[0] + 0.9195 * l[1] + 0.0114 * l[2],
                0.0164 * l[0] + 0.0880 * l[1] + 0.8956 * l[2],
            ];
            lightcraft_color::perceptual::oklab_from_2020(c)
        })
        .collect();
    let piani: [Vec<f32>; 3] =
        std::array::from_fn(|c| sfoca(&lab.iter().map(|p| p[c]).collect::<Vec<_>>(), w, h, 1));
    // How much the photo changes around each point; colour counts double.
    let mut salto = vec![0f32; w * h];
    for (piano, peso) in piani.iter().zip([1.0, 2.0, 2.0]) {
        for y in 0..h {
            for x in 0..w {
                let p = |x: usize, y: usize| piano[y * w + x];
                let dx = p((x + 1).min(w - 1), y) - p(x.saturating_sub(1), y);
                let dy = p(x, (y + 1).min(h - 1)) - p(x, y.saturating_sub(1));
                salto[y * w + x] += peso * dx.hypot(dy);
            }
        }
    }
    let soglia = chiaro_in_alto(&piani[0][..w * (h / 12).max(2)]);
    let mut meglio: Option<(f64, Vec<bool>, f32)> = None;
    for i in 0..10 {
        let t = 0.012f32 * 5f32.powf(i as f32 / 9.0);
        let buono = |j: usize| salto[j] < t && piani[0][j] > soglia;
        let mut preso = vec![false; w * h];
        let mut coda: Vec<usize> = (0..w * (h / 40).max(1)).filter(|j| buono(*j)).collect();
        coda.iter().for_each(|j| preso[*j] = true);
        let mut n = 0;
        while let Some(&j) = coda.get(n) {
            n += 1;
            let (x, y) = (j % w, j / w);
            let vicini = [
                (x > 0).then(|| j - 1),
                (x + 1 < w).then(|| j + 1),
                (y > 0).then(|| j - w),
                (y + 1 < h).then(|| j + w),
            ];
            for q in vicini.into_iter().flatten() {
                if !preso[q] && buono(q) {
                    preso[q] = true;
                    coda.push(q);
                }
            }
        }
        let quota = n as f64 / (w * h) as f64;
        if quota < 0.01 {
            continue;
        }
        // How clear the edge is, against what was let through.
        let pieno: Vec<f32> = preso.iter().map(|p| f32::from(u8::from(*p))).collect();
        let vicino = sfoca(&pieno, w, h, 3);
        let mut orlo: Vec<f32> = (0..w * h)
            .filter(|j| !preso[*j] && vicino[*j] > 0.01)
            .map(|j| salto[j])
            .collect();
        if orlo.len() < 5 {
            continue;
        }
        let m = orlo.len() / 2;
        let netto = *orlo.select_nth_unstable_by(m, f32::total_cmp).1 / (t + 0.01);
        let alto = coda
            .iter()
            .map(|j| 1.0 - (j / w) as f64 / h as f64)
            .sum::<f64>()
            / n as f64;
        let voto = f64::from(netto.min(4.0)) * quota.sqrt() * alto;
        if meglio.as_ref().is_none_or(|(v, ..)| voto > *v) {
            meglio = Some((voto, preso, netto));
        }
    }
    let (_, preso, netto) = meglio?;
    // A photo with no sky has no such edge.
    if netto < 1.3 {
        return None;
    }
    // Its colours: a surface that bends with the height and the side, and how far they stray.
    let base = |j: usize| -> [f64; 5] {
        let (x, y) = ((j % w) as f64 / w as f64, (j / w) as f64 / h as f64);
        [1.0, y, x, y * y, x * x]
    };
    let mut usati: Vec<usize> = (0..w * h).filter(|j| preso[*j]).collect();
    let mut lontano = vec![0f64; w * h];
    for _ in 0..3 {
        let mut a = [[0f64; 5]; 5];
        let mut b = [[0f64; 5]; 3];
        for &j in &usati {
            let f = base(j);
            for r in 0..5 {
                for c in 0..5 {
                    a[r][c] += f[r] * f[c];
                }
                for (b, l) in b.iter_mut().zip(lab[j]) {
                    b[r] += f[r] * f64::from(l);
                }
            }
        }
        let n = usati.len().max(1) as f64;
        let co = b.map(|b| risolvi(a.map(|r| r.map(|v| v / n)), b.map(|v| v / n)));
        let resto = |j: usize| -> [f64; 3] {
            let f = base(j);
            std::array::from_fn(|c| {
                f64::from(lab[j][c]) - (0..5).map(|i| co[c][i] * f[i]).sum::<f64>()
            })
        };
        let mut cov = [[0f64; 3]; 3];
        for &j in &usati {
            let r = resto(j);
            for i in 0..3 {
                for c in 0..3 {
                    cov[i][c] += r[i] * r[c] / n;
                }
            }
        }
        cov[0][0] += 1.5e-4;
        cov[1][1] += 2e-5;
        cov[2][2] += 2e-5;
        for (j, l) in lontano.iter_mut().enumerate() {
            let r = resto(j);
            let q = risolvi(cov, r);
            *l = (0..3).map(|i| r[i] * q[i]).sum();
        }
        let nuovi: Vec<usize> = (0..w * h)
            .filter(|j| preso[*j] && lontano[*j] < 12.0)
            .collect();
        if nuovi.len() < 50 {
            break;
        }
        usati = nuovi;
    }
    // It ends where the found part ends, and what is far from it is something else of its colour.
    let mut righe: Vec<usize> = (0..w * h).filter(|j| preso[*j]).map(|j| j / w).collect();
    let i = righe.len() * 97 / 100;
    let fondo = *righe.select_nth_unstable(i).1 as f64;
    let pieno: Vec<f32> = preso.iter().map(|p| f32::from(u8::from(*p))).collect();
    let intorno = sfoca(&pieno, w, h, N / 14);
    let l: Vec<f32> = (0..w * h)
        .map(|j| {
            let mut l = (16.0 - lontano[j]) / 3.0;
            if preso[j] {
                l = l.max(2.5);
            } else if intorno[j] < 0.02 {
                l -= 12.0;
            }
            let sotto = ((j / w) as f64 - fondo) / (0.06 * h as f64);
            l -= sotto.clamp(0.0, 1.0) * 12.0;
            (l as f32).clamp(-SICURO, SICURO)
        })
        .collect();
    // On a square grid, as the masks keep it.
    let quadrata = (0..N * N)
        .map(|i| {
            let x = ((i % N) as f64 + 0.5) / N as f64 * w as f64 - 0.5;
            let y = ((i / N) as f64 + 0.5) / N as f64 * h as f64 - 0.5;
            campiona(&l, w, h, x, y, 1)
        })
        .collect();
    Some(Griglia {
        lato: N,
        zona: TUTTA,
        l: quadrata,
    })
}

/// Where light and dark part in the top of the photo, when they are far apart: the sky is the
/// light, behind trees and roofs. Below any brightness when they are not.
fn chiaro_in_alto(fascia: &[f32]) -> f32 {
    let mut f = fascia.to_vec();
    f.sort_unstable_by(f32::total_cmp);
    let n = f.len();
    let tutto: f64 = f.iter().map(|v| f64::from(*v)).sum();
    let (mut s, mut meglio) = (0.0, (0.0, -1f32));
    for (i, v) in f.iter().enumerate().take(n.saturating_sub(1)) {
        s += f64::from(*v);
        let k = (i + 1) as f64;
        let (a, b) = (s / k, (tutto - s) / (n as f64 - k));
        let voto = k * (n as f64 - k) * (b - a) * (b - a);
        if voto > meglio.0 {
            let lontani = b - a > 0.18 && (n as f64 - k) / n as f64 > 0.04;
            meglio = (
                voto,
                if lontani {
                    ((a + b) / 2.0) as f32
                } else {
                    -1.0
                },
            );
        }
    }
    meglio.1
}
