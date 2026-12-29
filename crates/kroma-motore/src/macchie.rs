//! Retouching: spots healed or cloned from another part of the photo, and the search for sensor
//! dust. LightCraft renders them; positions are fractions of the photo before the crop.

use crate::inquadratura::Inquadratura;
use crate::{DevelopSettings, Foto};
pub use lightcraft_develop::{Spot, SpotMode};
pub use lightcraft_geom::Orientation;
use lightcraft_geom::{Point, Rect};

/// Smallest and largest radius, in long edges.
pub const MISURA: (f64, f64) = (0.001, 0.25);

/// Most spots the automatic search adds at once.
const POLVERE_MAX: usize = 60;

/// How a new spot is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Punta {
    /// Radius in long edges.
    pub misura: f64,
    /// Softness of the edge, 0…100.
    pub sfumatura: f64,
    /// 0…100.
    pub opacita: f64,
    /// Copies the source as it is; else keeps the spot's own tone and colour.
    pub clona: bool,
}

/// The mode of a spot that clones, or heals.
#[must_use]
pub fn modo(clona: bool) -> SpotMode {
    if clona {
        SpotMode::Clone
    } else {
        SpotMode::Heal
    }
}

/// A painted path without the points that add nothing: one every quarter of the radius.
fn sfoltisci(punti: &[Point], misura: f64, lati: (f64, f64)) -> Vec<Point> {
    let dist = |a: Point, b: Point| ((b.x - a.x) * lati.0).hypot((b.y - a.y) * lati.1);
    let mut v: Vec<Point> = Vec::new();
    for &p in punti {
        if v.last().is_none_or(|&u| dist(u, p) >= misura / 4.0) {
            v.push(p);
        }
    }
    // The stroke ends where the finger did.
    if let (Some(&fine), Some(&u)) = (punti.last(), v.last())
        && v.len() > 1
        && dist(u, fine) > 0.0
    {
        v.push(fine);
    }
    v
}

/// Adds a spot over `punti` (one, or a painted path) and chooses its source. Its place in the
/// list, or `None` without points.
pub fn aggiungi(
    s: &mut DevelopSettings,
    foto: &Foto,
    punti: &[Point],
    punta: Punta,
) -> Option<usize> {
    let misura = punta.misura.clamp(MISURA.0, MISURA.1);
    let lati = Inquadratura::nuova(foto, s).lati();
    let mut nuova = Spot {
        mode: modo(punta.clona),
        points: sfoltisci(punti, misura, lati),
        size: misura,
        feather: punta.sfumatura.clamp(0.0, 100.0),
        opacity: punta.opacita.clamp(0.0, 100.0),
        source_offset: None,
    };
    nuova.points.first()?;
    nuova.source_offset = sorgente(s, foto, &nuova, None);
    s.spots.push(nuova);
    Some(s.spots.len() - 1)
}

/// The best source for `spot`, at least a radius away from the offset `lontano`.
#[must_use]
pub fn sorgente(
    s: &DevelopSettings,
    foto: &Foto,
    spot: &Spot,
    lontano: Option<Point>,
) -> Option<Point> {
    lightcraft_pipeline::spots::pick_source(&foto.sorgente, &foto.info, s, spot, lontano)
}

/// Whether the photo around a speck is as even as a sky: on grass, snow or water a dark dot is
/// part of the subject. `x`, `y` and `raggio` as the search gives them.
fn su_liscio(img: &crate::Rgba8, x: f64, y: f64, raggio: f64) -> bool {
    let (w, h) = (img.width as f64, img.height as f64);
    let (cx, cy) = (x * w, y * h);
    let r = (raggio * w.max(h)).max(1.0);
    // A plane fitted to a ring around it (a sky fades), and how far the ring's pixels are from it.
    let (dentro, fuori) = (1.6 * r + 2.0, 4.0 * r + 8.0);
    let mut v = Vec::new();
    for j in (cy - fuori).max(0.0) as usize..=((cy + fuori) as usize).min(img.height - 1) {
        for i in (cx - fuori).max(0.0) as usize..=((cx + fuori) as usize).min(img.width - 1) {
            let (a, b) = (i as f64 + 0.5 - cx, j as f64 + 0.5 - cy);
            if (dentro..fuori).contains(&a.hypot(b)) {
                let p = img.data[j * img.width + i];
                let l =
                    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]);
                v.push((a, b, l));
            }
        }
    }
    let n = v.len() as f64;
    if n < 24.0 {
        return false;
    }
    let media = |f: &dyn Fn(&(f64, f64, f64)) -> f64| v.iter().map(f).sum::<f64>() / n;
    let (ma, mb, ml) = (media(&|p| p.0), media(&|p| p.1), media(&|p| p.2));
    let c = |f: &dyn Fn(f64, f64, f64) -> f64| media(&|p| f(p.0 - ma, p.1 - mb, p.2 - ml));
    let (aa, bb, ab) = (
        c(&|a, _, _| a * a),
        c(&|_, b, _| b * b),
        c(&|a, b, _| a * b),
    );
    let (al, bl) = (c(&|a, _, l| a * l), c(&|_, b, l| b * l));
    let det = (aa * bb - ab * ab).max(1e-9);
    let (ka, kb) = ((al * bb - bl * ab) / det, (bl * aa - al * ab) / det);
    let resto = c(&|a, b, l| (l - ka * a - kb * b).powi(2)).sqrt();
    resto < 4.0
}

/// Finds sensor dust (small soft dark spots on even areas) and heals it, leaving alone what is
/// already retouched. How many spots were added. Slow: call it off the UI thread.
pub fn trova_polvere(s: &mut DevelopSettings, foto: &Foto, sensibilita: f64) -> usize {
    let mut neutre = foto.impostazioni_iniziali();
    neutre.orientation = s.orientation;
    neutre.geometry = s.geometry.clone();
    neutre.optics = s.optics;
    // The whole photo: a place in it is the spot's own coordinates.
    let mut req = crate::RenderRequest::fit(2000, 2000);
    req.apply_crop = false;
    let img = lightcraft_pipeline::render(&foto.sorgente, &foto.info, &neutre, &req).image;
    let trovate = lightcraft_pipeline::dust::detect(&img, sensibilita as f32);
    let lati = Inquadratura::nuova(foto, s).lati();
    let mut aggiunte = 0;
    for d in trovate.iter().take(POLVERE_MAX) {
        let p = Point::new(d.x, d.y);
        let coperta = s.spots.iter().any(|t| {
            t.points
                .iter()
                .any(|q| ((q.x - p.x) * lati.0).hypot((q.y - p.y) * lati.1) < t.size)
        });
        let punta = Punta {
            misura: d.radius,
            sfumatura: 50.0,
            opacita: 100.0,
            clona: false,
        };
        if !coperta
            && su_liscio(&img, d.x, d.y, d.radius)
            && aggiungi(s, foto, &[p], punta).is_some()
        {
            aggiunte += 1;
        }
    }
    aggiunte
}

/// How a photo stands on the sensor: as the camera turned it, then as the user did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Verso {
    /// From the file.
    pub macchina: Orientation,
    /// From the develop settings.
    pub utente: Orientation,
}

impl Verso {
    /// Of an open photo developed with `s`.
    #[must_use]
    pub fn di(foto: &Foto, s: &DevelopSettings) -> Self {
        Self {
            macchina: foto.meta.orientation.unwrap_or_default(),
            utente: s.orientation,
        }
    }

    /// Of the file at `percorso`, developed with `s`. Reads the file.
    pub fn di_file(percorso: &std::path::Path, s: &DevelopSettings) -> std::io::Result<Self> {
        let byte = crate::copie::byte(percorso)?;
        Ok(Self {
            macchina: lightcraft_meta::exif_orientation(&byte).unwrap_or_default(),
            utente: s.orientation,
        })
    }
}

/// Adds `nuove` to `spots`, but for those whose place is already retouched. How many went in.
pub fn unisci(spots: &mut Vec<Spot>, nuove: Vec<Spot>) -> usize {
    let prima = spots.len();
    for t in nuove {
        let presente = spots.iter().any(|v| {
            v.points
                .first()
                .zip(t.points.first())
                .is_some_and(|(a, b)| (a.x - b.x).hypot(a.y - b.y) < 0.5 * v.size.min(t.size))
        });
        if !presente {
            spots.push(t);
        }
    }
    spots.len() - prima
}

fn gira(o: Orientation, p: Point) -> Point {
    let r = o.map_norm_rect(Rect {
        x0: p.x,
        y0: p.y,
        x1: p.x,
        y1: p.y,
    });
    Point::new(r.x0, r.y0)
}

/// `spots` of a photo standing `da`, for one standing `a`: the same places on the sensor, where
/// dust stays. Healed spots choose their source again, in the new photo.
#[must_use]
pub fn per_altra(spots: &[Spot], da: Verso, a: Verso) -> Vec<Spot> {
    let porta = |p: Point| {
        let sensore = gira(da.macchina.inverse(), gira(da.utente.inverse(), p));
        gira(a.utente, gira(a.macchina, sensore))
    };
    spots
        .iter()
        .map(|t| {
            let source_offset = match (t.mode, t.source_offset, t.points.first()) {
                (SpotMode::Clone, Some(o), Some(&p)) => {
                    let (q, r) = (porta(p), porta(Point::new(p.x + o.x, p.y + o.y)));
                    Some(Point::new(r.x - q.x, r.y - q.y))
                }
                _ => None,
            };
            Spot {
                points: t.points.iter().map(|&p| porta(p)).collect(),
                source_offset,
                ..t.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A smooth sky with two specks of dust.
    fn cielo(w: usize, h: usize, polvere: &[(f64, f64)]) -> Foto {
        let mut data = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut v = 0.35 + 0.15 * (y as f32 / h as f32);
                for (px, py) in polvere {
                    let d = (x as f64 - px * w as f64).hypot(y as f64 - py * h as f64);
                    v *= 1.0 - 0.35 * (-(d / 7.0).powi(2)).exp() as f32;
                }
                data.push([v * 0.8, v * 0.95, v * 1.2]);
            }
        }
        Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(crate::Rgb32f {
                width: w,
                height: h,
                data,
            }),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn a_shown_point_goes_to_the_photo_and_back() {
        let f = cielo(300, 200, &[]);
        let mut s = DevelopSettings::default();
        s.crop.geometry.rect = Rect {
            x0: 0.2,
            y0: 0.1,
            x1: 0.8,
            y1: 0.7,
        };
        s.crop.geometry.angle = 6.0;
        s.crop.flip_h = true;
        s.optics.distortion = 20.0;
        let q = Inquadratura::nuova(&f, &s);
        for (x, y) in [(0.1, 0.2), (0.5, 0.5), (0.9, 0.7)] {
            let (a, b) = q.da_macchie(q.a_macchie(x, y));
            assert!((a - x).abs() < 1e-9 && (b - y).abs() < 1e-9);
            let (a, b) = q.da_maschere(q.a_maschere(x, y));
            assert!((a - x).abs() < 1e-3 && (b - y).abs() < 1e-3, "{a} {b}");
        }
        assert!(q.in_lunghi(q.larghezza(0.1)) - 0.1 < 1e-12);
    }

    #[test]
    fn dust_is_found_healed_and_not_found_again() {
        let f = cielo(900, 600, &[(0.3, 0.4), (0.7, 0.25)]);
        let mut s = DevelopSettings::default();
        assert_eq!(trova_polvere(&mut s, &f, 50.0), 2);
        assert!(s.spots.iter().all(|t| t.source_offset.is_some()));
        assert_eq!(trova_polvere(&mut s, &f, 50.0), 0, "already healed");
        let req = crate::RenderRequest::fit(900, 600);
        let img = |s: &DevelopSettings| {
            lightcraft_pipeline::render(&f.sorgente, &f.info, s, &req)
                .image
                .data
        };
        let (prima, dopo) = (img(&DevelopSettings::default()), img(&s));
        let i = 240 * 900 + 270;
        let vicino = 240 * 900 + 330;
        let salto = |v: &[[u8; 4]]| i32::from(v[vicino][1]) - i32::from(v[i][1]);
        assert!(salto(&prima) > 15, "{}", salto(&prima));
        assert!(salto(&dopo).abs() <= 3, "{}", salto(&dopo));
    }

    #[test]
    fn dark_dots_on_a_rough_ground_are_not_dust() {
        let mut f = cielo(900, 600, &[(0.3, 0.4), (0.7, 0.7)]);
        // The lower half is gravel.
        let img = Arc::get_mut(&mut f.sorgente).expect("alone");
        let mut seme = 7u32;
        for p in &mut img.data[300 * 900..] {
            seme = seme.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let k = 0.75 + 0.5 * (seme >> 16) as f32 / 65536.0;
            *p = p.map(|v| v * k);
        }
        let mut s = DevelopSettings::default();
        assert_eq!(trova_polvere(&mut s, &f, 60.0), 1);
        assert!((s.spots[0].points[0].x - 0.3).abs() < 0.01);
    }

    #[test]
    fn dust_keeps_its_place_on_the_sensor() {
        let spot = Spot {
            mode: SpotMode::Heal,
            points: vec![Point::new(0.25, 0.1)],
            ..Spot::default()
        };
        let dritta = Verso::default();
        // Turned a quarter clockwise to be shown upright.
        let piedi = Verso {
            macchina: Orientation::from_exif(6),
            utente: Orientation::default(),
        };
        let p = per_altra(std::slice::from_ref(&spot), dritta, piedi)[0].points[0];
        assert!(
            (p.x - 0.9).abs() < 1e-9 && (p.y - 0.25).abs() < 1e-9,
            "{p:?}"
        );
        let q = per_altra(&per_altra(&[spot], dritta, piedi), piedi, dritta)[0].points[0];
        assert!((q.x - 0.25).abs() < 1e-9 && (q.y - 0.1).abs() < 1e-9);
    }
}
