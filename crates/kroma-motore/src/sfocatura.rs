//! The blur that follows depth, as a lens makes it: what is in focus is at a distance, and the
//! farther a thing is from there the more it melts. `lightcraft_pipeline::bokeh` renders it from
//! the map [`intelligenti::profondita`] makes once.

use crate::develop::{FocusShape, LensBlur, MaskShape, SegMask};
use crate::inquadratura::Inquadratura;
use crate::intelligenti::{self, Cosa, Vista};
use crate::{DevelopSettings, Foto, Rgba8};
use lightcraft_geom::Point;

/// A map, ready to be read.
struct Mappa {
    lato: usize,
    v: Vec<f32>,
}

impl Mappa {
    fn di(d: &SegMask) -> Option<Self> {
        Some(Self {
            lato: d.side as usize,
            v: d.logits()?,
        })
    }

    /// How near what is at `p` is, 0…100.
    fn qui(&self, p: Point) -> f64 {
        let su = |v: f64| ((v.clamp(0.0, 1.0) * self.lato as f64) as usize).min(self.lato - 1);
        f64::from(self.v[su(p.y) * self.lato + su(p.x)] / LensBlur::NEAR * 50.0 + 50.0)
            .clamp(0.0, 100.0)
    }
}

/// Where a face is, as fractions of the photo: x0, y0, x1, y1.
pub type Volto = (f64, f64, f64, f64);

/// Makes the blur of `s` follow `mappa`, with the photo's subject in focus: a face, if it has one. Without a map (the
/// photo is as flat as a wall) the subject is cut out instead, when there is one. Slow: call it
/// on a worker.
pub fn per_profondita(s: &mut DevelopSettings, v: &Vista, mappa: Option<SegMask>) {
    let volto = mappa
        .as_ref()
        .and_then(|_| crate::ritaglio::soggetto(v))
        .and_then(|(r, volto)| volto.then_some(r));
    let soggetto = volto
        .is_none()
        .then(|| intelligenti::trova(v, Cosa::Soggetto))
        .flatten();
    metti(s, mappa, soggetto, volto);
}

/// [`per_profondita`], with the subject already looked for.
pub fn metti(
    s: &mut DevelopSettings,
    mappa: Option<SegMask>,
    soggetto: Option<MaskShape>,
    volto: Option<Volto>,
) {
    let Some(d) = mappa else {
        s.lens_blur.depth = None;
        if let Some(f) = soggetto {
            crate::automatico::fuoco_su(s, f);
        }
        return;
    };
    crate::automatico::lascia(s);
    let (fuoco, intorno) = sul_soggetto(&d, soggetto.as_ref(), volto);
    let b = &mut s.lens_blur;
    b.shape = FocusShape::Auto;
    b.area = None;
    (b.focal_distance, b.focal_range) = (fuoco, intorno);
    b.depth = Some(d);
}

/// The distance and the range that keep the subject sharp: what most of it is at, and as much
/// around as it is deep. Without one, what is in the middle of the photo.
fn sul_soggetto(d: &SegMask, soggetto: Option<&MaskShape>, volto: Option<Volto>) -> (f64, f64) {
    const N: usize = 96;
    let Some(m) = Mappa::di(d) else {
        return (50.0, 10.0);
    };
    let dentro = match soggetto {
        Some(MaskShape::Prompt { seg: Some(g), .. }) => Mappa::di(g),
        _ => None,
    };
    let punti = (0..N * N).map(|i| {
        Point::new(
            ((i % N) as f64 + 0.5) / N as f64,
            ((i / N) as f64 + 0.5) / N as f64,
        )
    });
    let mut v: Vec<f64> = punti
        .clone()
        .filter(|p| match (volto, &dentro) {
            (Some((x0, y0, x1, y1)), _) => {
                let (u, v) = ((p.x - x0) / (x1 - x0) - 0.5, (p.y - y0) / (y1 - y0) - 0.5);
                u.hypot(v) < 0.45
            }
            (_, Some(g)) => g.qui(*p) > 60.0,
            _ => false,
        })
        .map(|p| m.qui(p))
        .collect();
    if v.len() < 6 {
        v = punti
            .filter(|p| (p.x - 0.5).hypot(p.y - 0.5) < 0.12)
            .map(|p| m.qui(p))
            .collect();
    }
    v.sort_unstable_by(f64::total_cmp);
    let a = |k: f64| v[((v.len() - 1) as f64 * k) as usize];
    let (da, fino) = (a(0.15), a(0.9));
    (
        ((da + fino) / 2.0).round(),
        (fino - da).clamp(6.0, 40.0).round(),
    )
}

/// Puts in focus what is at (`x`, `y`) of the shown picture; `false` when `s` has no map.
pub fn a_fuoco(s: &mut DevelopSettings, foto: &Foto, x: f64, y: f64) -> bool {
    let Some(m) = s.lens_blur.depth.as_ref().and_then(Mappa::di) else {
        return false;
    };
    let p = Inquadratura::nuova(foto, s).a_maschere(x, y);
    s.lens_blur.focal_distance = m.qui(p).round();
    true
}

/// How near what is at (`x`, `y`) of the shown picture is, 0…1, by the map `d`.
#[must_use]
pub fn vicinanza_qui(s: &DevelopSettings, d: &SegMask, foto: &Foto, x: f64, y: f64) -> Option<f64> {
    let p = Inquadratura::nuova(foto, s).a_maschere(x, y);
    Some(Mappa::di(d)?.qui(p) / 100.0)
}

/// How much of the photo is at each of `n` distances, from the farthest: 1 the most there is.
#[must_use]
pub fn distanze(d: Option<&SegMask>, n: usize) -> Vec<f32> {
    let Some(m) = d.and_then(Mappa::di) else {
        return Vec::new();
    };
    let mut c = vec![0f32; n];
    for v in m.v.iter().step_by(7) {
        let k = (v / LensBlur::NEAR * 0.5 + 0.5).clamp(0.0, 1.0) * n as f32;
        c[(k as usize).min(n - 1)] += 1.0;
    }
    // (a sky would flatten all the rest: its root leaves something to see)
    let c: Vec<f32> = c.iter().map(|v| v.sqrt()).collect();
    let cima = c.iter().copied().fold(1.0, f32::max);
    c.iter().map(|v| v / cima).collect()
}

/// The map as the shown picture has it, `w × h`: the nearer the lighter, what is in focus in red.
#[must_use]
pub fn veduta(s: &DevelopSettings, foto: &Foto, w: usize, h: usize) -> Option<Rgba8> {
    let m = Mappa::di(s.lens_blur.depth.as_ref()?)?;
    let q = Inquadratura::nuova(foto, s);
    let (fuoco, meta) = (
        s.lens_blur.focal_distance,
        (s.lens_blur.focal_range / 2.0).max(1.5),
    );
    let data = (0..w * h)
        .map(|i| {
            let p = q.a_maschere(
                ((i % w) as f64 + 0.5) / w as f64,
                ((i / w) as f64 + 0.5) / h as f64,
            );
            let v = m.qui(p);
            let g = 24.0 + v * 2.1;
            // (fades over a little distance, as sharpness does)
            let k = (1.0 - ((v - fuoco).abs() - meta) / 4.0).clamp(0.0, 1.0) * 0.75;
            let misto = |c: f64| (g * (1.0 - k) + c * k).clamp(0.0, 255.0) as u8;
            [misto(232.0), misto(50.0 + 0.4 * v), misto(40.0), 255]
        })
        .collect();
    Some(Rgba8 {
        width: w,
        height: h,
        data,
    })
}

#[cfg(test)]
mod prove {
    use super::*;

    fn rampa() -> SegMask {
        let n = 64;
        let l: Vec<f32> = (0..n * n)
            .map(|i| ((i % n) as f32 / (n - 1) as f32 * 2.0 - 1.0) * LensBlur::NEAR)
            .collect();
        SegMask::from_logits(n, &l)
    }

    /// The subject decides the distance, and how deep it is the range.
    #[test]
    fn the_subject_is_kept_sharp() {
        let n = 32;
        let l: Vec<f32> = (0..n * n)
            .map(|i| {
                if (20..26).contains(&(i % n)) {
                    15.0
                } else {
                    -15.0
                }
            })
            .collect();
        let soggetto = MaskShape::Prompt {
            text: Cosa::Soggetto.id().to_owned(),
            seg: Some(SegMask::from_logits(n, &l)),
            detail: Vec::new(),
            edge: 0.0,
        };
        let mut s = DevelopSettings::default();
        metti(&mut s, Some(rampa()), Some(soggetto.clone()), None);
        assert!((68.0..78.0).contains(&s.lens_blur.focal_distance), "{s:?}");
        assert!((8.0..20.0).contains(&s.lens_blur.focal_range));
        assert_eq!(crate::automatico::fuoco(&s), 0);
        // A face comes before it.
        let volto = Some((0.1, 0.3, 0.3, 0.6));
        metti(&mut s, Some(rampa()), Some(soggetto.clone()), volto);
        assert!((16.0..24.0).contains(&s.lens_blur.focal_distance));
        // No subject: the middle. No map: the subject cut out.
        metti(&mut s, Some(rampa()), None, None);
        assert!((s.lens_blur.focal_distance - 50.0).abs() < 4.0);
        metti(&mut s, None, Some(soggetto), None);
        assert_eq!(
            (crate::automatico::fuoco(&s), s.lens_blur.depth.is_none()),
            (1, true)
        );
    }

    /// `KROMA_VEDI=folder KROMA_FOTO=a.jpg:b.raw`: real photos, before, their depth, blurred.
    #[test]
    fn real_photos_to_look_at() {
        let (Some(d), Some(f)) = (
            std::env::var_os("KROMA_VEDI"),
            std::env::var_os("KROMA_FOTO"),
        ) else {
            return;
        };
        for p in std::env::split_paths(&f) {
            let foto = crate::carica(&p, 1600).expect("opens");
            let mut s = foto.impostazioni_iniziali();
            let v = intelligenti::vista(&foto, &s);
            let req = crate::RenderRequest::fit(1200, 1200);
            let t = std::time::Instant::now();
            per_profondita(&mut s, &v, intelligenti::profondita(&v));
            let (a, b) = (s.lens_blur.focal_distance, s.lens_blur.focal_range);
            eprintln!("MIS {}: focus {a} ± {b}, {:.0?}", p.display(), t.elapsed());
            let nome = p
                .file_stem()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            let tieni = |n: &str, i: &Rgba8| {
                let f = std::path::Path::new(&d).join(format!("{nome}-{n}.ppm"));
                let mut o = format!("P6 {} {} 255\n", i.width, i.height).into_bytes();
                o.extend(i.data.iter().flat_map(|p| [p[0], p[1], p[2]]));
                std::fs::write(f, o).expect("writes");
            };
            let prima = crate::sulla_cpu(&foto, &s, &req);
            tieni("prima", &prima);
            tieni(
                "mappa",
                &veduta(&s, &foto, prima.width, prima.height).expect("a map"),
            );
            s.lens_blur.enabled = true;
            s.lens_blur.amount = 60.0;
            s.lens_blur.boost = 40.0;
            tieni("dopo", &crate::sulla_cpu(&foto, &s, &req));
        }
    }
}
