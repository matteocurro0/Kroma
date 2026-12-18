//! The point tone curves (master, red, green, blue): their points as the editor shows them,
//! and the same monotone spline the pipeline applies.

use crate::DevelopSettings;
use lightcraft_color::spline::MonotoneCurve;
use lightcraft_geom::Point;

/// Which curve: 0 master (RGB), 1 red, 2 green, 3 blue.
pub type Canale = usize;

fn curva(s: &DevelopSettings, canale: Canale) -> &Vec<Point> {
    match canale {
        1 => &s.curve.red,
        2 => &s.curve.green,
        3 => &s.curve.blue,
        _ => &s.curve.master,
    }
}

fn curva_mut(s: &mut DevelopSettings, canale: Canale) -> &mut Vec<Point> {
    match canale {
        1 => &mut s.curve.red,
        2 => &mut s.curve.green,
        3 => &mut s.curve.blue,
        _ => &mut s.curve.master,
    }
}

/// The points of a curve, sorted by x, in 0..1; the identity has its two end points.
#[must_use]
pub fn punti(s: &DevelopSettings, canale: Canale) -> Vec<(f64, f64)> {
    let p = curva(s, canale);
    if p.len() < 2 {
        return vec![(0.0, 0.0), (1.0, 1.0)];
    }
    let mut v: Vec<(f64, f64)> = p.iter().map(|p| (p.x, p.y)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// Stores `punti` (clamped to 0..1, sorted). Only the bare diagonal (its two end points) is
/// stored as no curve: points just added on the diagonal stay, so the editor can move them.
pub fn imposta_punti(s: &mut DevelopSettings, canale: Canale, punti: &[(f64, f64)]) {
    let mut v: Vec<(f64, f64)> = punti
        .iter()
        .map(|&(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let identita = v.len() == 2 && v.iter().all(|(x, y)| (x - y).abs() < 1e-6);
    *curva_mut(s, canale) = if identita {
        Vec::new()
    } else {
        v.into_iter().map(|(x, y)| Point { x, y }).collect()
    };
}

/// Whether any point curve differs from the identity.
#[must_use]
pub fn modificata(s: &DevelopSettings, canale: Canale) -> bool {
    !lightcraft_develop::ToneCurve::point_curve_is_identity(curva(s, canale))
}

/// The curve through `punti` at `x` (both 0..1).
#[must_use]
pub fn valuta(punti: &[(f64, f64)], x: f64) -> f64 {
    MonotoneCurve::new(punti).eval(x).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_round_trips_as_empty_and_points_stay_sorted() {
        let mut s = DevelopSettings::default();
        assert_eq!(punti(&s, 0), vec![(0.0, 0.0), (1.0, 1.0)]);
        imposta_punti(&mut s, 0, &[(0.0, 0.0), (1.0, 1.0)]);
        assert!(s.curve.master.is_empty());
        // A point added on the diagonal is kept (the editor is about to move it).
        imposta_punti(&mut s, 0, &[(0.0, 0.0), (0.25, 0.25), (1.0, 1.0)]);
        assert_eq!(punti(&s, 0).len(), 3);
        imposta_punti(&mut s, 2, &[(1.0, 1.0), (0.5, 0.6), (0.0, 0.0)]);
        assert_eq!(punti(&s, 2), vec![(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]);
        assert!(modificata(&s, 2) && !modificata(&s, 1));
        let v = valuta(&punti(&s, 2), 0.5);
        assert!((v - 0.6).abs() < 1e-9, "{v}");
    }
}
