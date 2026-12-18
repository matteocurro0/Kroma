//! Zooming into the photo: double click (or double tap, or Z) switches between the whole photo
//! and 100 % where it was pressed; Ctrl+wheel zooms further, up to 800 %; dragging pans. The
//! full-resolution source is loaded the first time a photo is zoomed; until it arrives the
//! preview is scaled up.

use crate::sviluppo::{STATO, Vista};
use crate::ui::MainWindow;
use slint::ComponentHandle;
use std::sync::Arc;

const MASSIMA: f64 = 8.0;

/// The scale at which the whole photo fits the zone (output px per full-size px).
fn adatta(app: &MainWindow) -> f64 {
    let scala = f64::from(app.window().scale_factor());
    STATO.with_borrow(|s| {
        let Some(f) = s.foto.as_ref() else { return 1.0 };
        let (pw, ph) = kroma_motore::dimensioni_piene(f, &s.impostazioni);
        let (zw, zh) = (
            f64::from(app.get_zona_larghezza()) * scala,
            f64::from(app.get_zona_altezza()) * scala,
        );
        (zw / pw.max(1.0)).min(zh / ph.max(1.0))
    })
}

fn imposta(app: &MainWindow, vista: Option<Vista>) {
    STATO.with_borrow_mut(|s| s.vista = vista);
    app.set_zoom_attivo(vista.is_some());
    app.set_zoom_testo(vista.map_or_else(Default::default, |v| {
        format!("{:.0} %", v.scala * 100.0).into()
    }));
    if vista.is_some() {
        carica_piena(app);
    }
    app.window().request_redraw();
}

/// Loads the open photo at full resolution (once), for sharp zoomed views.
fn carica_piena(app: &MainWindow) {
    let percorso = STATO.with_borrow_mut(|s| {
        if s.piena.is_some() || s.caricando_piena {
            return None;
        }
        s.caricando_piena = true;
        s.foto.as_ref().map(|f| f.percorso.clone())
    });
    let Some(percorso) = percorso else { return };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let inizio = std::time::Instant::now();
        let esito = kroma_motore::carica(&percorso, usize::MAX);
        match &esito {
            Ok(f) => eprintln!(
                "kroma: full resolution {}x{} in {:.0} ms",
                f.sorgente.width,
                f.sorgente.height,
                inizio.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => eprintln!("kroma: full resolution failed: {e}"),
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            STATO.with_borrow_mut(|s| {
                s.caricando_piena = false;
                // Still the same photo?
                if let (Ok(f), Some(aperta)) = (esito, s.foto.as_ref())
                    && aperta.percorso == f.percorso
                {
                    s.piena = Some(Arc::new(f));
                }
            });
            app.window().request_redraw();
        });
    });
}

/// Double click at (`x`, `y`), fractions of the photo: whole photo ↔ 100 % there.
pub fn commuta(app: &MainWindow, x: f32, y: f32) {
    let attuale = STATO.with_borrow(|s| s.vista);
    let nuova = match attuale {
        Some(_) => None,
        None => Some(Vista {
            scala: 1.0_f64.max(adatta(app)),
            cx: f64::from(x),
            cy: f64::from(y),
        }),
    };
    imposta(app, nuova);
}

/// Ctrl+wheel: `passi` up zooms in, down zooms out (back to the whole photo at its fit).
pub fn rotella(app: &MainWindow, passi: f32, x: f32, y: f32) {
    let minima = adatta(app);
    let attuale = STATO.with_borrow(|s| s.vista);
    let (scala, cx, cy) = attuale.map_or((minima, f64::from(x), f64::from(y)), |v| {
        (v.scala, v.cx, v.cy)
    });
    let nuova = (scala * 1.25_f64.powf(f64::from(passi))).min(MASSIMA);
    if nuova <= minima * 1.01 {
        imposta(app, None);
    } else {
        imposta(
            app,
            Some(Vista {
                scala: nuova,
                cx,
                cy,
            }),
        );
    }
}

/// A drag while zoomed moved by (`dx`, `dy`) logical pixels.
pub fn trascina(app: &MainWindow, dx: f32, dy: f32) {
    let scala = f64::from(app.window().scale_factor());
    let nuova = STATO.with_borrow(|s| {
        let v = s.vista?;
        let (iw, ih) = (f64::from(s.intero.0.max(1)), f64::from(s.intero.1.max(1)));
        Some(Vista {
            cx: (v.cx - f64::from(dx) * scala / iw).clamp(0.0, 1.0),
            cy: (v.cy - f64::from(dy) * scala / ih).clamp(0.0, 1.0),
            ..v
        })
    });
    if nuova.is_some() {
        STATO.with_borrow_mut(|s| s.vista = nuova);
        app.window().request_redraw();
    }
}

/// Back to the whole photo (a new photo, the library).
pub fn azzera(app: &MainWindow) {
    imposta(app, None);
}

thread_local! {
    /// The scale when a pinch began.
    static BASE: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// A pinch began: it scales from the present view.
pub fn pizzico_inizio(app: &MainWindow) {
    let base = STATO
        .with_borrow(|s| s.vista.map(|v| v.scala))
        .unwrap_or_else(|| adatta(app));
    BASE.set(base);
}

/// The pinch is at `fattore` times its start, centred at (`x`, `y`), fractions of the photo.
pub fn pizzico(app: &MainWindow, fattore: f32, x: f32, y: f32) {
    let minima = adatta(app);
    let base = if BASE.get() > 0.0 { BASE.get() } else { minima };
    let nuova = (base * f64::from(fattore)).min(MASSIMA);
    let attuale = STATO.with_borrow(|s| s.vista);
    if nuova <= minima * 1.01 {
        if attuale.is_some() {
            imposta(app, None);
        }
        return;
    }
    let (cx, cy) = attuale.map_or((f64::from(x), f64::from(y)), |v| (v.cx, v.cy));
    imposta(
        app,
        Some(Vista {
            scala: nuova,
            cx,
            cy,
        }),
    );
}
