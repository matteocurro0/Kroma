//! The point curve editor: a press on the curve picks the nearest point or adds one, a drag
//! moves it between its neighbours, a double press removes it. Rust draws the editor (grid,
//! the photo's luminance histogram, the curve and its points) as an image.

use crate::sviluppo::STATO;
use crate::ui::MainWindow;
use kroma_motore::curva::{self, Canale};
use slint::ComponentHandle;
use std::cell::Cell;

/// Side of the editor image in pixels.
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

/// A double press removes the point under it (the two end points stay).
pub fn doppio(app: &MainWindow, x: f32, y: f32) {
    let (x, y) = (f64::from(x), f64::from(y));
    modifica(app, |p| {
        if let Some(i) = vicino(p, x, y)
            && i > 0
            && i + 1 < p.len()
        {
            p.remove(i);
        }
    });
    SCELTO.set(None);
}

/// Shows another channel's curve (0 RGB, 1 red, 2 green, 3 blue).
pub fn canale(app: &MainWindow, c: i32) {
    CANALE.set(usize::try_from(c).unwrap_or(0).min(3));
    SCELTO.set(None);
    app.set_canale_curva(CANALE.get() as i32);
    disegna(app);
}

/// Redraws the editor for the open photo's settings.
pub fn disegna(app: &MainWindow) {
    let canale = CANALE.get();
    let (punti, isto) =
        STATO.with_borrow(|st| (curva::punti(&st.impostazioni, canale), st.luma.clone()));
    let mut px = vec![0u8; LATO * LATO * 4];
    let mut metti = |x: usize, y: usize, c: [u8; 4]| {
        if x < LATO && y < LATO {
            let i = (y * LATO + x) * 4;
            // Over: alpha-blend onto what is there.
            let a = u32::from(c[3]);
            for k in 0..3 {
                px[i + k] = ((u32::from(c[k]) * a + u32::from(px[i + k]) * (255 - a)) / 255) as u8;
            }
            px[i + 3] = px[i + 3].max(c[3]);
        }
    };
    // The photo's luminance, faint.
    if let Some(l) = &isto {
        let alto = l
            .iter()
            .skip(1)
            .take(l.len().saturating_sub(2))
            .copied()
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        for x in 0..LATO {
            let v = l.get(x * l.len() / LATO).copied().unwrap_or(0) as f32 / alto;
            let h = (v.sqrt().min(1.0) * (LATO as f32 - 1.0)) as usize;
            for y in LATO - h..LATO {
                metti(x, y, [255, 255, 255, 28]);
            }
        }
    }
    // Quarter grid and the diagonal.
    for k in 1..4 {
        let g = k * LATO / 4;
        for t in 0..LATO {
            metti(g, t, [255, 255, 255, 30]);
            metti(t, g, [255, 255, 255, 30]);
        }
    }
    for t in 0..LATO {
        metti(t, LATO - 1 - t, [255, 255, 255, 40]);
    }
    // The curve, two pixels thick.
    let colore = match canale {
        1 => [240, 90, 80, 255],
        2 => [110, 210, 120, 255],
        3 => [100, 150, 255, 255],
        _ => [235, 233, 228, 255],
    };
    let a_pixel = |v: f64| ((1.0 - v) * (LATO as f64 - 1.0)).round() as i64;
    let mut prima = a_pixel(curva::valuta(&punti, 0.0));
    for x in 0..LATO {
        let y = a_pixel(curva::valuta(&punti, x as f64 / (LATO as f64 - 1.0)));
        let (a, b) = (prima.min(y), prima.max(y));
        for yy in a..=b {
            for dx in 0..2 {
                metti(x + dx, yy.clamp(0, LATO as i64 - 1) as usize, colore);
            }
        }
        prima = y;
    }
    // The points: rings, the one held filled in red.
    let scelto = SCELTO.get();
    for (i, &(x, y)) in punti.iter().enumerate() {
        let (cx, cy) = ((x * (LATO as f64 - 1.0)) as i64, a_pixel(y));
        for dy in -5..=5i64 {
            for dx in -5..=5i64 {
                let d = ((dx * dx + dy * dy) as f64).sqrt();
                let pieno = scelto == Some(i) && d <= 4.5;
                if (3.0..=4.8).contains(&d) || pieno {
                    let c = if scelto == Some(i) {
                        [229, 72, 59, 255]
                    } else {
                        colore
                    };
                    metti(
                        (cx + dx).clamp(0, LATO as i64 - 1) as usize,
                        (cy + dy).clamp(0, LATO as i64 - 1) as usize,
                        c,
                    );
                }
            }
        }
    }
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &px,
        LATO as u32,
        LATO as u32,
    );
    app.set_curva_immagine(slint::Image::from_rgba8(buf));
}
