//! Erasing things, a part of the retouching tool: a touch takes the whole thing under it, a
//! stroke what it covers. What was behind is made up on a worker.

use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno, Puntatore, Tratto};
use crate::ui::{Macchie, MainWindow, TipoAptico};
use kroma_motore::Foto;
use kroma_motore::cancella::{self, Erase, EraseStroke, VERSIONI};
use kroma_motore::inquadratura::Inquadratura;
use kroma_motore::intelligenti;
use kroma_motore::maschere::Point;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::Arc;

/// The outline of something erased, in pieces, and its middle.
type Bordo = (Vec<[Point; 2]>, Option<Point>);

#[derive(Default)]
struct Lavoro {
    scelta: Option<usize>,
    /// The stroke being painted, on the shown photo, and its radius in long edges.
    presa: Option<(Vec<(f64, f64)>, f64)>,
    /// A thing is being looked for under a touch.
    cerca: bool,
    /// Fillings are being made.
    riempie: bool,
    /// What could not be filled: it is not tried again by itself.
    guasta: Option<Vec<Erase>>,
    /// The outlines drawn last.
    bordi: Vec<(Erase, Arc<Bordo>)>,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

/// Whether the retouching tool erases now.
pub fn attiva(app: &MainWindow) -> bool {
    app.global::<Macchie>().get_cancella()
}

pub fn avvia(app: &MainWindow, config: Option<&std::path::Path>) {
    if let Some(c) = config {
        cancella::cartella(c.join("cancellati"));
    }
    let g = app.global::<Macchie>();
    let weak = app.as_weak();
    g.on_altra_versione(move || {
        if let Some(app) = weak.upgrade() {
            let scelta = LAVORO.with_borrow(|l| l.scelta);
            modifica(&app, |v| {
                if let Some(e) = scelta.and_then(|i| v.get_mut(i)) {
                    e.variant = (e.variant + 1) % VERSIONI;
                }
            });
        }
    });
    let weak = app.as_weak();
    g.on_cerca_passanti(move || {
        if let Some(app) = weak.upgrade() {
            passanti(&app);
        }
    });
    let weak = app.as_weak();
    g.on_rimetti_tutto(move || {
        if let Some(app) = weak.upgrade() {
            elimina(&app, true);
        }
    });
}

/// Changes what is erased.
fn modifica(app: &MainWindow, f: impl FnOnce(&mut Vec<Erase>)) {
    let cambiato = STATO.with_borrow_mut(|s| {
        let prima = s.impostazioni.erase.clone();
        f(&mut s.impostazioni.erase);
        s.impostazioni.erase != prima
    });
    if cambiato {
        crate::modifiche::segna();
        crate::modifiche::aggiorna_pulsanti(app);
        lavora(app);
        app.window().request_redraw();
    }
    aggiorna(app);
}

/// Nothing held or chosen.
pub fn inizia() {
    LAVORO.with_borrow_mut(|l| {
        l.scelta = None;
        l.presa = None;
    });
}

/// Another photo is open.
pub fn nuova_foto(app: &MainWindow) {
    app.global::<Macchie>().set_passanti(-1);
}

/// Shows what can be done.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Macchie>();
    let quante = STATO.with_borrow(|s| s.impostazioni.erase.len());
    LAVORO.with_borrow_mut(|l| {
        l.scelta = l.scelta.filter(|i| *i < quante);
        g.set_cancellate(quante as i32);
        g.set_cancellata(l.scelta.map_or(-1, |i| i as i32));
        g.set_riempie(l.cerca || l.riempie);
    });
    tela::ridisegna(app);
}

/// Makes the fillings the open photo misses.
pub fn lavora(app: &MainWindow) {
    let dati = STATO.with_borrow(|s| {
        let f = s.foto.clone()?;
        (!s.impostazioni.erase.is_empty()).then(|| (f, s.impostazioni.clone()))
    });
    let Some((foto, s)) = dati else { return };
    let ferma =
        LAVORO.with_borrow(|l| l.riempie || l.guasta.as_ref().is_some_and(|g| *g == s.erase));
    if ferma || cancella::pronta(&foto.percorso, &s) {
        return;
    }
    LAVORO.with_borrow_mut(|l| l.riempie = true);
    let weak = app.as_weak();
    crate::lavoro::rete("erase", move || {
        let esito = riempi(&foto, &s);
        let _ = weak.upgrade_in_event_loop(move |app| {
            LAVORO.with_borrow_mut(|l| {
                l.riempie = false;
                if let Err(e) = &esito {
                    avviso!("cannot erase in {}: {e}", foto.percorso.display());
                    l.guasta = Some(s.erase);
                }
            });
            if esito.is_ok() {
                crate::aptica::vibra(TipoAptico::Conferma);
            }
            // The settings are the same, the photo under them is not.
            crate::sviluppo::rifai();
            crate::registro::annota("erase: on the photo");
            app.window().request_redraw();
            aggiorna(&app);
            // Something more was asked for meanwhile.
            lavora(&app);
        });
    });
}

fn riempi(foto: &Arc<Foto>, s: &kroma_motore::DevelopSettings) -> Result<(), String> {
    if foto.info.native_size.is_none() && foto.info.native_long.is_none() {
        return cancella::assicura(foto, s);
    }
    // The one open is a smaller copy: the fillings are for the whole one.
    let intera =
        kroma_motore::carica_per(&foto.percorso, usize::MAX, s).map_err(|e| e.to_string())?;
    cancella::assicura(&intera, s)
}

/// Width over height of the photo as the camera turned it.
fn aspetto() -> f64 {
    STATO.with_borrow(|s| {
        s.foto.as_ref().map_or(1.0, |f| {
            f.sorgente.width as f64 / f.sorgente.height.max(1) as f64
        })
    })
}

/// What was erased under the pointer; a handle counts as much as a finger is wide.
fn sotto(l: &mut Lavoro, q: &Inquadratura, c: &Colpo) -> Option<usize> {
    let v = STATO.with_borrow(|s| s.impostazioni.erase.clone());
    let a = aspetto();
    let p = q.a_sorgente(c.x, c.y);
    if let Some(i) = l.scelta.filter(|i| *i < v.len())
        && cancella::prende(&v[i], p, a)
    {
        return Some(i);
    }
    (0..v.len()).rev().find(|i| {
        bordo(l, &v[*i], a).1.is_some_and(|m| {
            let (x, y) = q.da_sorgente(m);
            (x - c.x).hypot((y - c.y) / q.aspetto()) < c.presa
        })
    })
}

fn bordo(l: &mut Lavoro, e: &Erase, aspetto: f64) -> Arc<Bordo> {
    if let Some((_, b)) = l.bordi.iter().find(|(x, _)| x == e) {
        return b.clone();
    }
    let b = Arc::new(cancella::bordo(e, aspetto));
    if l.bordi.len() > 40 {
        l.bordi.clear();
    }
    l.bordi.push((e.clone(), b.clone()));
    b
}

/// The pointer went down, holding a brush of radius `raggio`.
pub fn premi(app: &MainWindow, c: &Colpo, raggio: f64) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let nascosti = app.global::<crate::ui::Tela>().get_nascosti();
    LAVORO.with_borrow_mut(|l| {
        l.scelta = if nascosti { None } else { sotto(l, &q, c) };
        l.presa = l.scelta.is_none().then(|| (vec![(c.x, c.y)], raggio));
    });
    crate::aptica::vibra(TipoAptico::Tocco);
    aggiorna(app);
}

pub fn muovi(app: &MainWindow, c: &Colpo) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    LAVORO.with_borrow_mut(|l| {
        if let Some((v, _)) = &mut l.presa {
            let u = v[v.len() - 1];
            // A finger that trembles is still a touch.
            let soglia = if v.len() == 1 { c.presa * 0.5 } else { 0.0 };
            if (u.0 - c.x).hypot((u.1 - c.y) / q.aspetto()) > soglia {
                v.push((c.x, c.y));
            }
        }
    });
    tela::ridisegna(app);
}

pub fn rilascia(app: &MainWindow) {
    let presa = LAVORO.with_borrow_mut(|l| l.presa.take());
    let (Some((v, raggio)), Some(q)) = (presa, tela::inquadratura()) else {
        tela::ridisegna(app);
        return;
    };
    let points: Vec<Point> = v.iter().map(|&(x, y)| q.a_sorgente(x, y)).collect();
    let tocco = points.len() == 1;
    let dipinta = Erase {
        strokes: vec![EraseStroke {
            points,
            size: raggio,
        }],
        ..Erase::default()
    };
    if tocco {
        cerca(app, dipinta);
    } else {
        togli(app, dipinta);
    }
}

fn togli(app: &MainWindow, e: Erase) {
    modifica(app, |v| v.push(e));
    LAVORO.with_borrow_mut(|l| {
        l.scelta = Some(STATO.with_borrow(|s| s.impostazioni.erase.len()) - 1);
    });
    crate::aptica::vibra(TipoAptico::Scatto);
    aggiorna(app);
}

/// Takes the thing under a touch, or the touch itself when nothing stands out there.
fn cerca(app: &MainWindow, tocco: Erase) {
    let Some(foto) = STATO.with_borrow(|s| s.foto.clone()) else {
        return;
    };
    if LAVORO.with_borrow_mut(|l| std::mem::replace(&mut l.cerca, true)) {
        return;
    }
    aggiorna(app);
    let weak = app.as_weak();
    let ombra = app.global::<Macchie>().get_ombre();
    crate::lavoro::rete("erase-touch", move || {
        let p = tocco.strokes[0].points[0];
        let e = cancella::al_tocco(&foto, p, ombra).unwrap_or(tocco);
        let _ = weak.upgrade_in_event_loop(move |app| {
            LAVORO.with_borrow_mut(|l| l.cerca = false);
            let ancora =
                STATO.with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == foto.percorso));
            if ancora {
                togli(&app, e);
            } else {
                aggiorna(&app);
            }
        });
    });
}

/// Erases who passes by, leaving who the photo is about. Each can come back by itself.
fn passanti(app: &MainWindow) {
    let Some(foto) = STATO.with_borrow(|s| s.foto.clone()) else {
        return;
    };
    if LAVORO.with_borrow_mut(|l| std::mem::replace(&mut l.cerca, true)) {
        return;
    }
    app.global::<Macchie>().set_passanti(-1);
    aggiorna(app);
    let weak = app.as_weak();
    let ombra = app.global::<Macchie>().get_ombre();
    crate::lavoro::rete("passers-by", move || {
        let s = kroma_motore::DevelopSettings::default();
        let v = intelligenti::vista(&foto, &s);
        let mut trovati = intelligenti::passanti(&v);
        if ombra {
            for e in &mut trovati {
                cancella::con_ombra(&v, e);
            }
        }
        let _ = weak.upgrade_in_event_loop(move |app| {
            LAVORO.with_borrow_mut(|l| l.cerca = false);
            let ancora =
                STATO.with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == foto.percorso));
            if ancora {
                let mut quanti = 0;
                let a = aspetto();
                modifica(&app, |v| {
                    for e in trovati {
                        // Those already erased are still in the photo as it was shot.
                        let mezzo = cancella::bordo(&e, a).1;
                        if mezzo.is_none_or(|m| !v.iter().any(|x| cancella::prende(x, m, a))) {
                            v.push(e);
                            quanti += 1;
                        }
                    }
                });
                app.global::<Macchie>().set_passanti(quanti);
            }
            aggiorna(&app);
        });
    });
}

/// The gesture became something else.
pub fn lascia(app: &MainWindow) {
    LAVORO.with_borrow_mut(|l| l.presa = None);
    tela::ridisegna(app);
}

/// Which pointer shows over the photo.
pub fn puntatore(c: &Colpo) -> Puntatore {
    let sopra =
        tela::inquadratura().is_some_and(|q| LAVORO.with_borrow_mut(|l| sotto(l, &q, c).is_some()));
    if sopra {
        Puntatore::Sposta
    } else {
        Puntatore::Punta
    }
}

/// The chosen thing comes back, or all of them.
pub fn elimina(app: &MainWindow, tutte: bool) {
    let scelta = LAVORO.with_borrow_mut(|l| l.scelta.take());
    modifica(app, |v| {
        if tutte {
            v.clear();
        } else if let Some(i) = scelta.filter(|i| *i < v.len()) {
            v.remove(i);
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// Nothing chosen any more; false when nothing was.
pub fn deseleziona(app: &MainWindow) -> bool {
    let c = LAVORO.with_borrow_mut(|l| l.scelta.take()).is_some();
    aggiorna(app);
    c
}

/// Draws a handle on each thing erased, and the outline of the chosen one.
pub fn disegna(d: &mut Disegno, q: &Inquadratura) {
    let v = STATO.with_borrow(|s| s.impostazioni.erase.clone());
    let a = aspetto();
    LAVORO.with_borrow_mut(|l| {
        for (i, e) in v.iter().enumerate() {
            let b = bordo(l, e, a);
            let sua = l.scelta == Some(i);
            if sua {
                for p in &b.0 {
                    d.linea(Tratto::Scelto, p.map(|p| q.da_sorgente(p)));
                }
            }
            if let Some(m) = b.1 {
                d.punto(q.da_sorgente(m), sua);
            }
        }
        if let Some((v, r)) = &l.presa {
            d.contorno(Tratto::Scelto, v, q.larghezza(*r));
        }
    });
}
