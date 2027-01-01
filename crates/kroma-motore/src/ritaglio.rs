//! Crop and straighten: the crop rectangle (fractions of the straightened frame), its locked
//! aspect, the straighten angle, quarter turns and flips, as LightCraft keeps them, with its
//! rule that a crop always stays inside the rotated photo.

use crate::develop::FocusShape;
use crate::intelligenti::{Cosa, Vista, trova};
use crate::maschere::MaskShape;
use crate::{DevelopSettings, Foto};
use lightcraft_geom::{CropGeometry, MIN_CROP_FRACTION, Rect};

/// Which part of the crop box a drag holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maniglia {
    /// The inside: moves the box.
    Dentro,
    /// A corner or an edge: `dx`, `dy` are −1 (left/top), 0 or +1 (right/bottom).
    Bordo {
        /// −1 the left edge, +1 the right one, 0 neither.
        dx: i8,
        /// −1 the top edge, +1 the bottom one, 0 neither.
        dy: i8,
    },
}

/// Width and height of the photo's frame after quarter turns, before the crop.
#[must_use]
pub fn cornice(foto: &Foto, s: &DevelopSettings) -> (f64, f64) {
    let mut t = s.clone();
    t.crop.geometry = CropGeometry::default();
    let src = &foto.sorgente;
    lightcraft_pipeline::native_output_size(src.width, src.height, &t)
}

/// The settings shown while the crop tool is open: the whole straightened frame, so the box
/// can be drawn over it.
#[must_use]
pub fn per_strumento(s: &DevelopSettings) -> DevelopSettings {
    let mut t = s.clone();
    t.crop.geometry.rect = Rect::UNIT;
    t
}

/// The crop box as fractions of the frame: (x, y, w, h).
#[must_use]
pub fn rettangolo(s: &DevelopSettings) -> (f64, f64, f64, f64) {
    let r = s.crop.geometry.rect;
    (r.x0, r.y0, r.width(), r.height())
}

/// Keeps the box inside the rotated photo (shrinking it about its centre if needed).
fn vincola(s: &mut DevelopSettings, w: f64, h: f64) {
    let g = s.crop.geometry;
    s.crop.geometry = g.with_angle(g.angle, w, h);
}

/// The locked aspect as width / height in frame fractions, if any.
fn aspetto_frazioni(s: &DevelopSettings, w: f64, h: f64) -> Option<f64> {
    s.crop
        .aspect
        .map(|(aw, ah)| (f64::from(aw) / f64::from(ah.max(1))) * h / w)
}

/// Locks the crop to `aspetto` (width, height), or frees it (`None`); the box becomes the
/// largest of that aspect inside the present one, then fits the rotated photo.
pub fn proporzione(s: &mut DevelopSettings, foto: &Foto, aspetto: Option<(u32, u32)>) {
    let (w, h) = cornice(foto, s);
    s.crop.aspect = aspetto;
    if let Some(a) = aspetto_frazioni(s, w, h) {
        // From the whole frame, so a new ratio is not squeezed into an earlier, smaller box.
        let g = CropGeometry {
            rect: Rect::UNIT,
            angle: s.crop.geometry.angle,
        };
        s.crop.geometry = CropGeometry {
            rect: g.rect.fit_aspect(a),
            angle: g.angle,
        };
    }
    vincola(s, w, h);
}

/// The largest box there is with the shape and the angle the crop has.
pub fn intero(s: &mut DevelopSettings, foto: &Foto) {
    s.crop.geometry.rect = Rect::UNIT;
    proporzione(s, foto, s.crop.aspect);
}

/// Swaps a locked aspect between landscape and portrait.
pub fn scambia(s: &mut DevelopSettings, foto: &Foto) {
    if let Some((a, b)) = s.crop.aspect {
        proporzione(s, foto, Some((b, a)));
    }
}

/// Sets the straighten angle (degrees, clockwise, −45…45), keeping the box inside the photo.
pub fn raddrizza(s: &mut DevelopSettings, foto: &Foto, angolo: f64) {
    let (w, h) = cornice(foto, s);
    s.crop.geometry = s.crop.geometry.with_angle(angolo.clamp(-45.0, 45.0), w, h);
}

/// Levels the horizon (or the verticals) from the photo's lines; the angle found, if any.
pub fn raddrizza_auto(s: &mut DevelopSettings, foto: &Foto) -> Option<f64> {
    let livello = lightcraft_pipeline::upright::level_degrees(&foto.sorgente, &foto.info, s)?;
    let angolo = (livello.clamp(-45.0, 45.0) * 100.0).round() / 100.0;
    raddrizza(s, foto, angolo);
    Some(angolo)
}

/// A quarter turn clockwise (`oraria`) or counter-clockwise: the crop starts over, and what was
/// put on the photo turns with it.
pub fn ruota(s: &mut DevelopSettings, foto: &Foto, oraria: bool) {
    use lightcraft_pipeline::{frame_for, mask_space};
    let prima = frame_for(&foto.sorgente, &foto.info, s, false);
    s.orientation = s.orientation.rotated(oraria);
    s.crop.geometry = CropGeometry::default();
    s.crop.aspect = s.crop.aspect.map(|(a, b)| (b, a));
    let dopo = frame_for(&foto.sorgente, &foto.info, s, false);
    let giro = lightcraft_geom::Orientation::Normal.rotated(oraria);
    for m in &mut s.masks {
        mask_space::attach(m, &prima);
        mask_space::turn(m, giro);
    }
    for t in &mut s.spots {
        mask_space::turn_spot(t, giro, &prima, &dopo);
    }
    for o in &mut s.red_eye {
        mask_space::turn_red_eye(o, giro, &prima, &dopo);
    }
    let gira = |x: &mut f64, y: &mut f64| (*x, *y) = giro.map(*x, *y, 1.0, 1.0);
    gira(&mut s.atmosphere.sun_x, &mut s.atmosphere.sun_y);
    for l in &mut s.layers {
        gira(&mut l.x, &mut l.y);
        l.angle = (l.angle + if oraria { 270.0 } else { 90.0 }).rem_euclid(360.0) - 180.0;
    }
    let b = &mut s.lens_blur;
    if let Some(a) = &mut b.area {
        mask_space::turn_focus_area(a, giro, &prima, &dopo);
    } else {
        b.shape = match b.shape {
            FocusShape::Wide => FocusShape::Tall,
            FocusShape::Tall => FocusShape::Wide,
            f => f,
        };
    }
    if let Some(d) = &mut b.depth {
        mask_space::turn_grid(d, giro);
    }
}

/// Mirrors the photo left to right.
pub fn rifletti(s: &mut DevelopSettings) {
    s.crop.flip_h = !s.crop.flip_h;
}

/// Where something is, as fractions of the frame `(x0, y0, x1, y1)`, and whether it is a face.
pub type Area = ((f64, f64, f64, f64), bool);

/// Where the photo's subject is: the face when there is one, else the subject. Slow: call it on a worker.
#[must_use]
pub fn soggetto(v: &Vista) -> Option<Area> {
    let area = |c| {
        let MaskShape::Prompt { seg, detail, .. } = trova(v, c)? else {
            return None;
        };
        // The closer looks know the edges better: all the faces, or the one subject.
        let griglie = match &seg {
            Some(g) if detail.len() != 1 => std::slice::from_ref(g),
            _ => &detail[..],
        };
        let mut r: Option<(f64, f64, f64, f64)> = None;
        for g in griglie {
            let (Some(b), Some(l)) = (g.bounds(), g.logits()) else {
                continue;
            };
            let n = g.side as usize;
            for (i, _) in l.iter().enumerate().filter(|(_, v)| **v > 0.0) {
                let su = |k: usize, da: f64, a: f64| da + (a - da) * k as f64 / n as f64;
                let (x, y) = (i % n, i / n);
                let q = (
                    su(x, b[0], b[2]),
                    su(y, b[1], b[3]),
                    su(x + 1, b[0], b[2]),
                    su(y + 1, b[1], b[3]),
                );
                r = Some(r.map_or(q, |r| {
                    (r.0.min(q.0), r.1.min(q.1), r.2.max(q.2), r.3.max(q.3))
                }));
            }
        }
        r
    };
    area(Cosa::Viso)
        .map(|a| (a, true))
        .or_else(|| area(Cosa::Soggetto).map(|a| (a, false)))
}

/// Crops worth trying around what [`soggetto`] found, each `(x, y, w, h)` in fractions of the
/// frame, in the aspect locked or the photo's own: on a third, in the middle, and closer.
#[must_use]
pub fn proposte(
    s: &DevelopSettings,
    foto: &Foto,
    ((x0, y0, x1, y1), viso): ((f64, f64, f64, f64), bool),
) -> Vec<(f64, f64, f64, f64)> {
    // Hair is above a face.
    let y0 = if viso {
        (y0 - (y1 - y0) * 0.45).max(0.0)
    } else {
        y0
    };
    let (w, h) = cornice(foto, s);
    let a = aspetto_frazioni(s, w, h).unwrap_or(1.0);
    // The largest box of that aspect.
    let (mw, mh) = if a > 1.0 { (1.0, 1.0 / a) } else { (a, 1.0) };
    let (cx, cy) = (f64::midpoint(x0, x1), f64::midpoint(y0, y1));
    let (sw, sh) = (x1 - x0, y1 - y0);
    // How large the subject is to be in the box: a face is not cut close.
    let (vicino, medio) = if viso { (0.55, 0.32) } else { (0.8, 0.55) };
    let mut v: Vec<(f64, f64, f64, f64)> = Vec::new();
    let terzo = 1.0 / 3.0;
    // The third nearest to where the subject is now comes first.
    let lato = if cx < 0.5 { terzo } else { 1.0 - terzo };
    let alto = if viso { 0.42 } else { 0.5 };
    let sopra = if viso || cy < 0.5 { terzo } else { 1.0 - terzo };
    for (px, py, quanto) in [
        (lato, sopra, medio),
        (0.5, alto, medio),
        (1.0 - lato, sopra, medio),
        (0.5, alto, vicino),
    ] {
        let grande = (sw / mw).max(sh / mh);
        // A subject that is large already still gets a crop that moves it.
        let k = (grande / quanto).clamp(0.3, (grande / 0.92).clamp(0.8, 1.0));
        let (bw, bh) = (mw * k, mh * k);
        let x = (cx - bw * px).clamp(0.0, 1.0 - bw);
        let y = (cy - bh * py).clamp(0.0, 1.0 - bh);
        // Whole subjects only, unless the aspect cannot hold them.
        let dentro = x <= x0 + 0.01 && x + bw >= x1 - 0.01 && y <= y0 + 0.01 && y + bh >= y1 - 0.01;
        let troppo = sw > mw || sh > mh;
        let nuova = v.iter().all(|o| {
            (o.0 - x).abs() + (o.1 - y).abs() + (o.2 - bw).abs() + (o.3 - bh).abs() > 0.06
        });
        if (dentro || troppo) && nuova && k < 0.97 {
            v.push((x, y, bw, bh));
        }
    }
    v
}

/// Puts the box at `r` (see [`proposte`]), kept inside the straightened photo.
pub fn metti(s: &mut DevelopSettings, foto: &Foto, r: (f64, f64, f64, f64)) {
    let (w, h) = cornice(foto, s);
    s.crop.geometry.rect = Rect {
        x0: r.0,
        y0: r.1,
        x1: r.0 + r.2,
        y1: r.1 + r.3,
    };
    vincola(s, w, h);
}

/// No crop, no angle, no turn.
pub fn azzera(s: &mut DevelopSettings) {
    s.crop.geometry = CropGeometry::default();
    s.crop.aspect = None;
}

/// A drag of `maniglia` from box `inizio` by (`dx`, `dy`) frame fractions: moves or resizes
/// the box (keeping a locked aspect), then keeps it inside the photo and above the smallest
/// crop.
pub fn trascina(
    s: &mut DevelopSettings,
    foto: &Foto,
    inizio: (f64, f64, f64, f64),
    maniglia: Maniglia,
    dx: f64,
    dy: f64,
) {
    let (w, h) = cornice(foto, s);
    let (x, y, rw, rh) = inizio;
    let min_w = MIN_CROP_FRACTION * w.min(h) / w;
    let min_h = MIN_CROP_FRACTION * w.min(h) / h;
    let rect = match maniglia {
        Maniglia::Dentro => {
            let nx = (x + dx).clamp(0.0, 1.0 - rw);
            let ny = (y + dy).clamp(0.0, 1.0 - rh);
            Rect {
                x0: nx,
                y0: ny,
                x1: nx + rw,
                y1: ny + rh,
            }
        }
        Maniglia::Bordo { dx: sx, dy: sy } => {
            let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + rw, y + rh);
            match sx {
                -1 => x0 = (x0 + dx).clamp(0.0, x1 - min_w),
                1 => x1 = (x1 + dx).clamp(x0 + min_w, 1.0),
                _ => {}
            }
            match sy {
                -1 => y0 = (y0 + dy).clamp(0.0, y1 - min_h),
                1 => y1 = (y1 + dy).clamp(y0 + min_h, 1.0),
                _ => {}
            }
            let mut r = Rect { x0, y0, x1, y1 };
            if let Some(a) = aspetto_frazioni(s, w, h) {
                // Keep the aspect, anchored at the corner or edge opposite the one held.
                let (cw, ch) = (r.width(), r.height());
                let (nw, nh) = if sy == 0 || (sx != 0 && cw / ch > a) {
                    (cw, cw / a)
                } else {
                    (ch * a, ch)
                };
                let (nw, nh) = (nw.min(1.0), nh.min(1.0));
                let ax = if sx == -1 {
                    x + rw
                } else if sx == 1 {
                    x
                } else {
                    x + rw / 2.0
                };
                let ay = if sy == -1 {
                    y + rh
                } else if sy == 1 {
                    y
                } else {
                    y + rh / 2.0
                };
                let nx0 = match sx {
                    -1 => ax - nw,
                    1 => ax,
                    _ => ax - nw / 2.0,
                };
                let ny0 = match sy {
                    -1 => ay - nh,
                    1 => ay,
                    _ => ay - nh / 2.0,
                };
                let nx0 = nx0.clamp(0.0, 1.0 - nw);
                let ny0 = ny0.clamp(0.0, 1.0 - nh);
                r = Rect {
                    x0: nx0,
                    y0: ny0,
                    x1: nx0 + nw,
                    y1: ny0 + nh,
                };
            }
            r
        }
    };
    s.crop.geometry.rect = rect;
    vincola(s, w, h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightcraft_geom::Point;
    use std::sync::Arc;

    /// What was put on the photo stays where it was on it, a quarter turn at a time.
    #[test]
    fn a_turned_photo_keeps_what_was_put_on_it() {
        use crate::develop::SegMask;
        let mut f = foto(120, 80);
        let data = (0..120 * 80)
            .map(|i| {
                if (i % 120 / 5 + i / 120 / 5) % 2 == 0 {
                    [0.4, 0.3, 0.2]
                } else {
                    [0.05; 3]
                }
            })
            .collect();
        f.sorgente = Arc::new(lightcraft_raster::Rgb32f {
            width: 120,
            height: 80,
            data,
        });
        let mut s = DevelopSettings::default();
        let n = 32;
        let l: Vec<f32> = (0..n * n)
            .map(|i| (i % n) as f32 / 31.0 * 30.0 - 15.0)
            .collect();
        crate::maschere::aggiungi(
            &mut s,
            MaskShape::Radial {
                center: Point::new(0.2, 0.3),
                rx: 0.1,
                ry: 0.2,
                angle: 20.0,
                feather: 50.0,
                invert: false,
            },
        );
        s.masks[0].adjust.exposure = 2.0;
        s.lens_blur.enabled = true;
        s.lens_blur.amount = 80.0;
        s.lens_blur.focal_distance = 100.0;
        s.lens_blur.depth = Some(SegMask::from_logits(n, &l));
        let prova = |s: &DevelopSettings| {
            let prima = crate::sulla_cpu(&f, s, &crate::RenderRequest::fit(120, 120));
            let mut g = s.clone();
            ruota(&mut g, &f, true);
            let dopo = crate::sulla_cpu(&f, &g, &crate::RenderRequest::fit(120, 120));
            assert_eq!((dopo.width, dopo.height), (80, 120));
            let (mut peggio, mut somma) = (0, 0);
            for y in 0..80 {
                for x in 0..120 {
                    let (a, b) = (prima.data[y * 120 + x], dopo.data[x * 80 + 79 - y]);
                    let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
                    peggio = peggio.max(d);
                    somma += usize::from(d);
                }
            }
            let mut q = g;
            for _ in 0..3 {
                ruota(&mut q, &f, true);
            }
            assert_eq!(q.orientation, s.orientation);
            (peggio, somma / (120 * 80))
        };
        assert!(prova(&s).0 < 8, "{:?}", prova(&s));
        s.lens_blur.depth = None;
        s.lens_blur.shape = FocusShape::Wide;
        // (that blur works on squares laid from a corner: near edges it is not quite the same)
        assert!(prova(&s).1 < 4, "{:?}", prova(&s));
    }

    fn foto(w: usize, h: usize) -> Foto {
        Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(lightcraft_raster::Rgb32f {
                width: w,
                height: h,
                data: vec![[0.2; 3]; w * h],
            }),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn aspect_locks_and_drags_keep_it() {
        let f = foto(300, 200);
        let mut s = DevelopSettings::default();
        proporzione(&mut s, &f, Some((1, 1)));
        let (x, y, w, h) = rettangolo(&s);
        // A square on a 3:2 frame: full height, 2/3 of the width, centred.
        assert!(
            (h - 1.0).abs() < 1e-9
                && (w - 2.0 / 3.0).abs() < 1e-9
                && (x - 1.0 / 6.0).abs() < 1e-9
                && y.abs() < 1e-9
        );
        // Dragging the bottom-right corner in keeps it square (in pixels).
        trascina(
            &mut s,
            &f,
            (x, y, w, h),
            Maniglia::Bordo { dx: 1, dy: 1 },
            -0.2,
            -0.1,
        );
        let (_, _, w2, h2) = rettangolo(&s);
        assert!((w2 * 300.0 - h2 * 200.0).abs() < 1e-6, "{w2} {h2}");
        assert!(w2 < w);
    }

    #[test]
    fn moving_stays_inside_and_turning_shrinks_to_fit() {
        let f = foto(300, 200);
        let mut s = DevelopSettings::default();
        trascina(
            &mut s,
            &f,
            (0.0, 0.0, 1.0, 1.0),
            Maniglia::Bordo { dx: 1, dy: 0 },
            -0.5,
            0.0,
        );
        let r = rettangolo(&s);
        trascina(&mut s, &f, r, Maniglia::Dentro, 0.9, 0.0);
        let (x, _, w, _) = rettangolo(&s);
        assert!((x + w - 1.0).abs() < 1e-9, "moved past the edge: {x} {w}");
        let mut t = DevelopSettings::default();
        raddrizza(&mut t, &f, 10.0);
        let (_, _, w, h) = rettangolo(&t);
        assert!(w < 1.0 && h < 1.0 && (t.crop.geometry.angle - 10.0).abs() < 1e-9);
        ruota(&mut t, &f, true);
        assert_eq!(cornice(&f, &t), (200.0, 300.0));
        assert!(t.crop.geometry.is_identity());
    }

    #[test]
    fn crops_are_proposed_around_the_subject() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto");
        for (nome, volto) in [("astronauta.jpg", true), ("razzo.jpg", false)] {
            let f = crate::carica(&p.join(nome), 1200).expect("photo");
            for aspetto in [None, Some((4, 5))] {
                let mut s = DevelopSettings::default();
                s.crop.aspect = aspetto;
                let v = crate::intelligenti::vista(&f, &s);
                let (area, viso) = soggetto(&v).expect("a subject");
                assert_eq!(viso, volto, "{nome}");
                let tutte = proposte(&s, &f, (area, viso));
                eprintln!("{nome}: {area:.2?} -> {tutte:.2?}");
                assert!(tutte.len() >= 2, "{nome}");
                for r in tutte {
                    metti(&mut s, &f, r);
                    let q = rettangolo(&s);
                    assert!((q.0 - r.0).abs() < 0.01 && (q.2 - r.2).abs() < 0.01);
                    let (w, h) = cornice(&f, &s);
                    let a = aspetto.map_or(w / h, |(a, b)| f64::from(a) / f64::from(b));
                    assert!((q.2 * w / (q.3 * h) - a).abs() < 0.02, "the aspect stays");
                }
            }
        }
    }
}
