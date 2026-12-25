//! Crop and straighten: the crop rectangle (fractions of the straightened frame), its locked
//! aspect, the straighten angle, quarter turns and flips, as LightCraft keeps them, with its
//! rule that a crop always stays inside the rotated photo.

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

/// A quarter turn clockwise (`oraria`) or counter-clockwise: the crop starts over.
pub fn ruota(s: &mut DevelopSettings, oraria: bool) {
    s.orientation = s.orientation.rotated(oraria);
    s.crop.geometry = CropGeometry::default();
    s.crop.aspect = s.crop.aspect.map(|(a, b)| (b, a));
}

/// Mirrors the photo left to right.
pub fn rifletti(s: &mut DevelopSettings) {
    s.crop.flip_h = !s.crop.flip_h;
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
    use std::sync::Arc;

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
        ruota(&mut t, true);
        assert_eq!(cornice(&f, &t), (200.0, 300.0));
        assert!(t.crop.geometry.is_identity());
    }
}
