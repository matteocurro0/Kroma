//! The crop tool: while it is open the whole straightened frame is shown with the crop box
//! over it; handles resize, the inside moves, the panel sets the aspect and the angle.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Ritagli};
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::ritaglio::{self, Maniglia};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// Aspect choices, in the panel's order: original, free, then fixed ratios.
const ASPETTI: &[Option<(u32, u32)>] = &[
    None,
    None,
    Some((1, 1)),
    Some((4, 5)),
    Some((3, 2)),
    Some((16, 9)),
];

/// A drag in progress: the handle, where it started (fractions) and the box then.
type Presa = (Maniglia, f64, f64, (f64, f64, f64, f64));

thread_local! {
    static PRESA: Cell<Option<Presa>> = const { Cell::new(None) };
}

/// Where the subject of a photo is, as [`ritaglio::soggetto`] says.
type Soggetto = ((f64, f64, f64, f64), bool);

#[derive(Default)]
struct Proposte {
    /// The photo, how it was turned, and its subject once looked for.
    di: Option<(PathBuf, u8, Option<Soggetto>)>,
    /// The aspect they were made for, and which one is shown.
    aspetto: Option<(u32, u32)>,
    quale: usize,
}

thread_local! {
    static PROPOSTE: RefCell<Proposte> = RefCell::default();
}

/// Connects the crops proposed.
pub fn avvia(app: &MainWindow) {
    let weak = app.as_weak();
    app.global::<Ritagli>().on_proponi(move || {
        if let Some(app) = weak.upgrade() {
            proponi(&app);
        }
    });
}

/// Shows the next crop worth trying; the subject is looked for first, on a worker.
fn proponi(app: &MainWindow) {
    let g = app.global::<Ritagli>();
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    if g.get_al_lavoro() {
        return;
    }
    let giro = s.orientation as u8;
    let noto = PROPOSTE.with_borrow(|p| {
        p.di.as_ref()
            .filter(|(f, o, _)| *f == foto.percorso && *o == giro)
            .map(|(_, _, a)| *a)
    });
    let Some(area) = noto else {
        g.set_al_lavoro(true);
        let weak = app.as_weak();
        crate::lavoro::rete("crop", move || {
            let area = match crate::ricerca::trova(&foto, &s, &Ricerca::Inquadratura) {
                Some(Trovato::Area(a)) => a,
                _ => None,
            };
            let _ = weak.upgrade_in_event_loop(move |app| {
                PROPOSTE.set(Proposte {
                    di: Some((foto.percorso.clone(), giro, area)),
                    ..Proposte::default()
                });
                app.global::<Ritagli>().set_al_lavoro(false);
                let ancora = STATO
                    .with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == foto.percorso));
                if ancora && app.get_ritaglio_attivo() {
                    proponi(&app);
                }
            });
        });
        return;
    };
    let tutte = area.map_or_else(Vec::new, |a| ritaglio::proposte(&s, &foto, a));
    if tutte.is_empty() {
        g.set_quale(-1);
        return;
    }
    let i = PROPOSTE.with_borrow_mut(|p| {
        if p.aspetto != s.crop.aspect {
            p.aspetto = s.crop.aspect;
            p.quale = 0;
        }
        let i = p.quale % tutte.len();
        p.quale = i + 1;
        i
    });
    let r = tutte[i];
    modifica(app, |s, f| ritaglio::metti(s, f, r));
    g.set_quanti(tutte.len() as i32);
    g.set_quale(i as i32 + 1);
}

/// Shows the crop box and the angle from the settings.
pub fn aggiorna(app: &MainWindow) {
    let (r, angolo, aspetto) = STATO.with_borrow(|s| {
        (
            ritaglio::rettangolo(&s.impostazioni),
            s.impostazioni.crop.geometry.angle,
            s.impostazioni.crop.aspect,
        )
    });
    app.set_rx(r.0 as f32);
    app.set_ry(r.1 as f32);
    app.set_rw(r.2 as f32);
    app.set_rh(r.3 as f32);
    app.set_angolo_raddrizza(angolo as f32);
    let sep = crate::pannello::separatore_di(app);
    app.set_angolo_testo(
        format!("{angolo:.1}°")
            .replace('-', "\u{2212}")
            .replace('.', &sep)
            .into(),
    );
    // Which chip is lit: a fixed ratio either way round, else free (a ratio of the photo's own
    // shape counts as original).
    let scelto = match aspetto {
        None => 1,
        Some((a, b)) => ASPETTI
            .iter()
            .position(|x| x.is_some_and(|(x, y)| (x, y) == (a, b) || (y, x) == (a, b)))
            .unwrap_or(0),
    };
    app.set_aspetto_scelto(scelto as i32);
}

/// Applies `f` to the open photo's settings, then refreshes the box and the preview.
fn modifica(
    app: &MainWindow,
    f: impl FnOnce(&mut kroma_motore::DevelopSettings, &kroma_motore::Foto),
) {
    let cambiato = STATO.with_borrow_mut(|s| {
        let Some(foto) = s.foto.clone() else {
            return false;
        };
        let prima = s.impostazioni.clone();
        f(&mut s.impostazioni, &foto);
        s.impostazioni != prima
    });
    if cambiato {
        crate::modifiche::segna();
        crate::modifiche::aggiorna_pulsanti(app);
    }
    aggiorna(app);
    app.window().request_redraw();
}

/// Opens or closes the tool.
pub fn commuta(app: &MainWindow, aperto: bool) {
    if aperto {
        crate::tela::chiudi(app);
        crate::zoom::azzera(app);
    }
    app.set_ritaglio_attivo(aperto);
    app.global::<Ritagli>().set_quale(0);
    PROPOSTE.with_borrow_mut(|p| p.quale = 0);
    aggiorna(app);
    app.window().request_redraw();
}

/// A press on handle `tipo` (0 inside, 1–8 the corners and edges clockwise from top-left).
pub fn premi(app: &MainWindow, tipo: i32, x: f32, y: f32) {
    let maniglia = match tipo {
        1 => Maniglia::Bordo { dx: -1, dy: -1 },
        2 => Maniglia::Bordo { dx: 0, dy: -1 },
        3 => Maniglia::Bordo { dx: 1, dy: -1 },
        4 => Maniglia::Bordo { dx: 1, dy: 0 },
        5 => Maniglia::Bordo { dx: 1, dy: 1 },
        6 => Maniglia::Bordo { dx: 0, dy: 1 },
        7 => Maniglia::Bordo { dx: -1, dy: 1 },
        8 => Maniglia::Bordo { dx: -1, dy: 0 },
        _ => Maniglia::Dentro,
    };
    let r = STATO.with_borrow(|s| ritaglio::rettangolo(&s.impostazioni));
    PRESA.set(Some((maniglia, f64::from(x), f64::from(y), r)));
    let _ = app;
}

/// The drag moved to (`x`, `y`), fractions of the frame.
pub fn muovi(app: &MainWindow, x: f32, y: f32) {
    let Some((m, x0, y0, r)) = PRESA.get() else {
        return;
    };
    modifica(app, |s, f| {
        ritaglio::trascina(s, f, r, m, f64::from(x) - x0, f64::from(y) - y0)
    });
}

/// The drag ended.
pub fn rilascia() {
    PRESA.set(None);
}

/// The box is as large as it can be again, with the shape and the angle it has.
pub fn intera(app: &MainWindow) {
    PRESA.set(None);
    modifica(app, ritaglio::intero);
}

/// Aspect chip `i` (see [`ASPETTI`]; 0 is the photo's own shape).
pub fn aspetto(app: &MainWindow, i: i32) {
    let i = usize::try_from(i).unwrap_or(1);
    modifica(app, |s, f| {
        let a = if i == 0 {
            let (w, h) = ritaglio::cornice(f, s);
            Some(((w.round() as u32).max(1), (h.round() as u32).max(1)))
        } else {
            ASPETTI.get(i).copied().flatten()
        };
        // A fixed ratio follows the photo's orientation (3:2 on a portrait is 2:3).
        let (w, h) = ritaglio::cornice(f, s);
        let a = a.map(|(x, y)| {
            if (w < h) != (x < y) && i != 0 {
                (y, x)
            } else {
                (x, y)
            }
        });
        ritaglio::proporzione(s, f, a);
    });
}

pub fn scambia(app: &MainWindow) {
    modifica(app, ritaglio::scambia);
}

pub fn angolo(app: &MainWindow, a: f32) {
    modifica(app, |s, f| ritaglio::raddrizza(s, f, f64::from(a)));
}

pub fn auto(app: &MainWindow) {
    modifica(app, |s, f| {
        if ritaglio::raddrizza_auto(s, f).is_none() {
            avviso!("auto straighten found no horizon or vertical lines");
        }
    });
}

pub fn ruota(app: &MainWindow, oraria: bool) {
    modifica(app, |s, f| {
        ritaglio::ruota(s, f, oraria);
        // A locked aspect stays locked, turned with the photo.
        if s.crop.aspect.is_some() {
            ritaglio::proporzione(s, f, s.crop.aspect);
        }
    });
}

pub fn rifletti(app: &MainWindow) {
    modifica(app, |s, _| ritaglio::rifletti(s));
}

pub fn azzera(app: &MainWindow) {
    modifica(app, |s, _| ritaglio::azzera(s));
}
