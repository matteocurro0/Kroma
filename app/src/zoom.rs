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
pub fn carica_piena(app: &MainWindow) {
    let percorso = STATO.with_borrow_mut(|s| {
        if s.piena.is_some() || s.caricando_piena {
            return None;
        }
        s.caricando_piena = true;
        s.foto
            .as_ref()
            .map(|f| (f.percorso.clone(), s.impostazioni.clone()))
    });
    let Some((percorso, impostazioni)) = percorso else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let inizio = std::time::Instant::now();
        let esito = kroma_motore::carica_per(&percorso, usize::MAX, &impostazioni);
        match &esito {
            Ok(f) => avviso!(
                "kroma: full resolution {}x{} in {:.0} ms",
                f.sorgente.width,
                f.sorgente.height,
                inizio.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => avviso!("full resolution failed: {e}"),
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            STATO.with_borrow_mut(|s| {
                s.caricando_piena = false;
                // Still the same photo?
                if let (Ok(f), Some(aperta)) = (esito, s.foto.as_ref())
                    && aperta.percorso == f.percorso
                    && aperta.profilo == f.profilo
                {
                    s.piena = Some(Arc::new(f));
                }
            });
            app.window().request_redraw();
        });
    });
}

/// Where the pointer at (`x`, `y`), fractions of what is shown, is from the middle of the zone,
/// in output pixels.
fn dal_centro(app: &MainWindow, x: f32, y: f32) -> (f64, f64) {
    let scala = f64::from(app.window().scale_factor());
    (
        (f64::from(x) - 0.5) * f64::from(app.get_riquadro_w()) * scala,
        (f64::from(y) - 0.5) * f64::from(app.get_riquadro_h()) * scala,
    )
}

/// The whole picture's size at `scala`, in output pixels.
fn intero(scala: f64) -> (f64, f64) {
    STATO.with_borrow(|s| {
        s.foto.as_ref().map_or((1.0, 1.0), |f| {
            let (w, h) = kroma_motore::dimensioni_piene(f, &s.impostazioni);
            ((w * scala).max(1.0), (h * scala).max(1.0))
        })
    })
}

/// The view at `scala` with the photo's point `p` under the zone's point `d` from its middle; the
/// photo always fills the zone where it can.
fn vista(app: &MainWindow, scala: f64, p: (f64, f64), d: (f64, f64)) -> Vista {
    let k = f64::from(app.window().scale_factor());
    let (iw, ih) = intero(scala);
    let centro = |p: f64, d: f64, intero: f64, zona: f64| {
        let mezza = (zona / 2.0 / intero).min(0.5);
        (p - d / intero).clamp(mezza, 1.0 - mezza)
    };
    Vista {
        scala,
        cx: centro(p.0, d.0, iw, f64::from(app.get_zona_larghezza()) * k),
        cy: centro(p.1, d.1, ih, f64::from(app.get_zona_altezza()) * k),
    }
}

/// The scale now, and the photo's point under the zone's point `d` from its middle.
fn sotto(app: &MainWindow, d: (f64, f64)) -> (f64, (f64, f64)) {
    let attuale = STATO.with_borrow(|s| s.vista).unwrap_or(Vista {
        scala: adatta(app),
        cx: 0.5,
        cy: 0.5,
    });
    let (iw, ih) = intero(attuale.scala);
    (
        attuale.scala,
        (attuale.cx + d.0 / iw, attuale.cy + d.1 / ih),
    )
}

/// Double click at (`x`, `y`), fractions of the photo: whole photo ↔ 100 % there.
pub fn commuta(app: &MainWindow, x: f32, y: f32) {
    let nuova = match STATO.with_borrow(|s| s.vista) {
        Some(_) => None,
        None => Some(vista(
            app,
            1.0_f64.max(adatta(app)),
            (f64::from(x), f64::from(y)),
            (0.0, 0.0),
        )),
    };
    imposta(app, nuova);
}

/// Ctrl+wheel: `passi` up zooms in, down zooms out (back to the whole photo at its fit), around
/// what is under the pointer.
pub fn rotella(app: &MainWindow, passi: f32, x: f32, y: f32) {
    let minima = adatta(app);
    let d = dal_centro(app, x, y);
    let (scala, p) = sotto(app, d);
    let nuova = (scala * 1.25_f64.powf(f64::from(passi))).min(MASSIMA);
    if nuova <= minima * 1.01 {
        imposta(app, None);
    } else {
        imposta(app, Some(vista(app, nuova, p, d)));
    }
}

/// A drag while zoomed moved by (`dx`, `dy`) logical pixels.
pub fn trascina(app: &MainWindow, dx: f32, dy: f32) {
    let Some(v) = STATO.with_borrow(|s| s.vista) else {
        return;
    };
    let k = f64::from(app.window().scale_factor());
    let nuova = vista(
        app,
        v.scala,
        (v.cx, v.cy),
        (f64::from(dx) * k, f64::from(dy) * k),
    );
    STATO.with_borrow_mut(|s| s.vista = Some(nuova));
    app.window().request_redraw();
}

/// Back to the whole photo (a new photo, the library).
pub fn azzera(app: &MainWindow) {
    imposta(app, None);
}

thread_local! {
    /// The scale when a pinch began, and the photo's point between the fingers.
    static BASE: std::cell::Cell<(f64, (f64, f64))> = const { std::cell::Cell::new((0.0, (0.5, 0.5))) };
}

/// A pinch began around (`x`, `y`), fractions of what is shown: it scales from the present view.
pub fn pizzico_inizio(app: &MainWindow, x: f32, y: f32) {
    BASE.set(sotto(app, dal_centro(app, x, y)));
}

/// The pinch is at `fattore` times its start, its fingers now around (`x`, `y`): the photo follows
/// them, so two fingers also move it.
pub fn pizzico(app: &MainWindow, fattore: f32, x: f32, y: f32) {
    let minima = adatta(app);
    let (base, p) = BASE.get();
    let nuova = (base * f64::from(fattore)).min(MASSIMA);
    if nuova <= minima * 1.01 {
        if STATO.with_borrow(|s| s.vista.is_some()) {
            imposta(app, None);
        }
        return;
    }
    let d = dal_centro(app, x, y);
    imposta(app, Some(vista(app, nuova, p, d)));
}
