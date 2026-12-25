//! The point curve editor: a press on the curve picks the nearest point or adds one, a drag
//! moves it between its neighbours, a double press removes it (an end goes back to its corner). Rust keeps the points and gives
//! the panel the curve's pieces to draw, and the photo's luminance as an image.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Pannello, PuntoCurva, TrattoCurva};
use kroma_motore::curva::{self, Canale};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::Cell;

/// Side of the luminance image in pixels.
const LATO: usize = 256;
/// How close (0..1 units) a press must be to grab a point.
const PRESA: f64 = 0.06;

thread_local! {
    static CANALE: Cell<Canale> = const { Cell::new(0) };
    static SCELTO: Cell<Option<usize>> = const { Cell::new(None) };
}

fn vicino(punti: &[(f64, f64)], x: f64, y: f64) -> Option<usize> {
    punti
        .iter()
        .enumerate()
        .map(|(i, &(px, py))| (i, (px - x).hypot(py - y)))
        .filter(|&(_, d)| d < PRESA)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Applies `f` to the points of the shown curve, then redraws and re-develops.
fn modifica(app: &MainWindow, f: impl FnOnce(&mut Vec<(f64, f64)>)) {
    let canale = CANALE.get();
    STATO.with_borrow_mut(|st| {
        if st.foto.is_none() {
            return;
        }
        let mut p = curva::punti(&st.impostazioni, canale);
        f(&mut p);
        curva::imposta_punti(&mut st.impostazioni, canale, &p);
    });
    crate::modifiche::segna();
    crate::modifiche::aggiorna_pulsanti(app);
    disegna(app);
    crate::pannello::aggiorna(app);
    app.window().request_redraw();
}

/// A press at (x, y), both 0..1 with y up.
pub fn premuta(app: &MainWindow, x: f32, y: f32) {
    let (x, y) = (f64::from(x).clamp(0.0, 1.0), f64::from(y).clamp(0.0, 1.0));
    modifica(app, |p| {
        if let Some(i) = vicino(p, x, y) {
            SCELTO.set(Some(i));
            return;
        }
        // A new point where the press is, between its neighbours.
        let i = p.iter().position(|&(px, _)| px > x).unwrap_or(p.len());
        p.insert(i, (x, y));
        SCELTO.set(Some(i));
    });
}

/// The finger or mouse moved while pressed.
pub fn mossa(app: &MainWindow, x: f32, y: f32) {
    let Some(i) = SCELTO.get() else { return };
    let (x, y) = (f64::from(x), f64::from(y).clamp(0.0, 1.0));
    modifica(app, |p| {
        if i >= p.len() {
            return;
        }
        let min = if i == 0 { 0.0 } else { p[i - 1].0 + 0.01 };
        let max = if i + 1 == p.len() {
            1.0
        } else {
            p[i + 1].0 - 0.01
        };
        p[i] = (x.clamp(min, max.max(min)), y);
    });
}

/// The press ended.
pub fn rilasciata(app: &MainWindow) {
    SCELTO.set(None);
    disegna(app);
}

/// A double press removes the point under it; the two ends go back to their corners.
pub fn doppio(app: &MainWindow, x: f32, y: f32) {
    let (x, y) = (f64::from(x), f64::from(y));
    modifica(app, |p| match vicino(p, x, y) {
        Some(0) => p[0] = (0.0, 0.0),
        Some(i) if i + 1 == p.len() => p[i] = (1.0, 1.0),
        Some(i) => {
            p.remove(i);
        }
        None => {}
    });
    SCELTO.set(None);
}

/// Shows channel `c` and makes it straight again.
pub fn azzera(app: &MainWindow, c: i32) {
    canale(app, c);
    modifica(app, |p| *p = vec![(0.0, 0.0), (1.0, 1.0)]);
}

/// Shows another channel's curve (0 RGB, 1 red, 2 green, 3 blue).
pub fn canale(app: &MainWindow, c: i32) {
    CANALE.set(usize::try_from(c).unwrap_or(0).min(3));
    SCELTO.set(None);
    app.global::<Pannello>()
        .set_curva_canale(CANALE.get() as i32);
    disegna(app);
}

/// The curve as cubic pieces between its points (flat before the first and after the last).
fn tratti(punti: &[(f64, f64)]) -> Vec<TrattoCurva> {
    let mut x: Vec<f64> = punti.iter().map(|p| p.0).collect();
    x.insert(0, 0.0);
    x.push(1.0);
    x.windows(2)
        .filter(|w| w[1] - w[0] > 1e-6)
        .map(|w| {
            // The pieces are cubics: their slopes at the ends say everything else.
            let h = (w[1] - w[0]) * 1e-4;
            let f = |x| curva::valuta(punti, x);
            TrattoCurva {
                x0: w[0] as f32,
                y0: f(w[0]) as f32,
                x1: w[1] as f32,
                y1: f(w[1]) as f32,
                m0: ((f(w[0] + h) - f(w[0])) / h) as f32,
                m1: ((f(w[1]) - f(w[1] - h)) / h) as f32,
            }
        })
        .collect()
}

/// Redraws the editor for the open photo's settings.
pub fn disegna(app: &MainWindow) {
    let punti = STATO.with_borrow(|st| curva::punti(&st.impostazioni, CANALE.get()));
    let scelto = SCELTO.get();
    let g = app.global::<Pannello>();
    g.set_curva_tratti(ModelRc::new(VecModel::from(tratti(&punti))));
    g.set_curva_punti(ModelRc::new(VecModel::from(
        punti
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| PuntoCurva {
                x: x as f32,
                y: y as f32,
                scelto: scelto == Some(i),
            })
            .collect::<Vec<_>>(),
    )));
}

/// Draws the photo's luminance behind the curve.
pub fn istogramma(app: &MainWindow, luma: &[u32]) {
    let interni = luma.get(1..luma.len().saturating_sub(1)).unwrap_or(&[]);
    let alto = interni.iter().copied().max().unwrap_or(1).max(1) as f32;
    let mut px = vec![0u8; LATO * LATO * 4];
    for x in 0..LATO {
        let v = luma.get(x * luma.len() / LATO).copied().unwrap_or(0) as f32 / alto;
        let h = v.sqrt().min(1.0) * (LATO as f32 - 1.0);
        for sotto in 0..h.ceil() as usize {
            let a = (h - sotto as f32).min(1.0) * 70.0;
            px[((LATO - 1 - sotto) * LATO + x) * 4..][..4].fill(a as u8);
        }
    }
    let lato = LATO as u32;
    app.global::<Pannello>()
        .set_curva_isto(slint::Image::from_rgba8_premultiplied(
            slint::SharedPixelBuffer::clone_from_slice(&px, lato, lato),
        ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_join_and_follow_the_curve() {
        let punti = [(0.1, 0.0), (0.4, 0.55), (1.0, 0.9)];
        let t = tratti(&punti);
        assert_eq!(t.len(), 3);
        for w in t.windows(2) {
            assert_eq!((w[0].x1, w[0].y1), (w[1].x0, w[1].y0));
        }
        // The middle of a piece, as the drawn cubic has it.
        for p in &t {
            let d = p.x1 - p.x0;
            let meta = (p.y0 + p.y1) / 2.0 + (p.m0 - p.m1) * d / 8.0;
            let vera = curva::valuta(&punti, f64::from(p.x0 + d / 2.0)) as f32;
            assert!((meta - vera).abs() < 2e-3, "{meta} {vera}");
        }
    }
}
