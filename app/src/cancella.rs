//! Erasing things, a part of the retouching tool: a touch takes the whole thing under it, a
//! stroke what it covers. What was behind is made up on a worker.

use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno, Puntatore, Tratto};
use crate::ui::{Macchie, MainWindow, TipoAptico};
use kroma_motore::Foto;
use kroma_motore::cancella::{self, Erase, EraseStroke, VERSIONI};
use kroma_motore::inquadratura::Inquadratura;
use kroma_motore::maschere::Point;
use kroma_motore::ricerca::{Ricerca, Trovato};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The outline of something erased, in pieces, and its middle.
type Bordo = (Vec<[Point; 2]>, Option<Point>);

/// A stroke being painted.
struct Presa {
    /// Where it went, on the shown photo.
    linea: Vec<(f64, f64)>,
    /// The brush's radius, in long edges.
    raggio: f64,
    inizio: Instant,
    /// What was chosen when it began: a stroke that touches it makes it bigger.
    prima: Option<usize>,
}

/// What a press turns out to be once it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesto {
    /// On something already erased, which is now chosen.
    Scelta,
    /// The whole thing under it is wanted.
    Tocco,
    /// What the brush covered, and nothing else.
    Pennello,
}

/// A press that lasts longer is the brush's.
const TOCCO: Duration = Duration::from_millis(350);

fn gesto(mosso: bool, su_una: bool, a_mano: bool, durata: Duration) -> Gesto {
    if mosso {
        Gesto::Pennello
    } else if su_una {
        Gesto::Scelta
    } else if a_mano || durata > TOCCO {
        Gesto::Pennello
    } else {
        Gesto::Tocco
    }
}

#[derive(Default)]
struct Lavoro {
    scelta: Option<usize>,
    presa: Option<Presa>,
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
    g.on_presa_cambiata(move || {
        if let Some(app) = weak.upgrade() {
            app.invoke_impostazioni_cambiate();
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
    // The computer has the whole photo, and sends what it put there.
    if let Some(Trovato::Toppe(v)) = crate::lontano::cerca(&foto.percorso, s, &Ricerca::Toppe)
        && v.len() == s.erase.len()
    {
        cancella::metti_toppe(&foto.percorso, s, &v);
        return Ok(());
    }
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
        let prima = l.scelta;
        l.scelta = if nascosti { None } else { sotto(l, &q, c) };
        l.presa = Some(Presa {
            linea: vec![(c.x, c.y)],
            raggio,
            inizio: Instant::now(),
            prima: l.scelta.or(prima),
        });
    });
    crate::aptica::vibra(TipoAptico::Tocco);
    aggiorna(app);
}

pub fn muovi(app: &MainWindow, c: &Colpo) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    LAVORO.with_borrow_mut(|l| {
        if let Some(Presa { linea: v, .. }) = &mut l.presa {
            let u = v[v.len() - 1];
            // A finger that trembles is still a touch.
            let soglia = if v.len() == 1 { c.presa * 0.25 } else { 0.0 };
            if (u.0 - c.x).hypot((u.1 - c.y) / q.aspetto()) > soglia {
                v.push((c.x, c.y));
            }
        }
    });
    tela::ridisegna(app);
}

pub fn rilascia(app: &MainWindow) {
    let presa = LAVORO.with_borrow_mut(|l| l.presa.take());
    let (Some(p), Some(q)) = (presa, tela::inquadratura()) else {
        tela::ridisegna(app);
        return;
    };
    let points: Vec<Point> = p.linea.iter().map(|&(x, y)| q.a_sorgente(x, y)).collect();
    let su_una = LAVORO.with_borrow(|l| l.scelta.is_some());
    let a_mano = app.global::<Macchie>().get_a_mano();
    let che = gesto(points.len() > 1, su_una, a_mano, p.inizio.elapsed());
    let tratto = EraseStroke {
        points,
        size: p.raggio,
    };
    match che {
        Gesto::Scelta => tela::ridisegna(app),
        Gesto::Tocco => cerca(app, da_tratto(tratto)),
        Gesto::Pennello => dipingi(app, tratto, p.prima),
    }
}

fn da_tratto(t: EraseStroke) -> Erase {
    Erase {
        strokes: vec![t],
        ..Erase::default()
    }
}

/// Erases what `t` covers: a part more of the thing `prima`, when it touches it.
fn dipingi(app: &MainWindow, t: EraseStroke, prima: Option<usize>) {
    let a = aspetto();
    let una = STATO.with_borrow(|s| {
        prima.filter(|i| {
            let e = s.impostazioni.erase.get(*i);
            e.is_some_and(|e| t.points.iter().any(|p| cancella::prende(e, *p, a)))
        })
    });
    let Some(i) = una else {
        return togli(app, da_tratto(t));
    };
    modifica(app, |v| v[i].strokes.push(t));
    LAVORO.with_borrow_mut(|l| l.scelta = Some(i));
    crate::aptica::vibra(TipoAptico::Scatto);
    aggiorna(app);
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
        let s = kroma_motore::DevelopSettings::default();
        let e = crate::ricerca::trova(&foto, &s, &Ricerca::Tocco(p, ombra))
            .and_then(|t| t.cancellate().pop())
            .unwrap_or(tocco);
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
        let trovati = crate::ricerca::trova(&foto, &s, &Ricerca::Passanti(ombra))
            .map_or_else(Vec::new, Trovato::cancellate);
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
        if let Some(p) = &l.presa
            && (p.linea.len() > 1 || l.scelta.is_none())
        {
            d.contorno(Tratto::Scelto, &p.linea, q.larghezza(p.raggio));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_never_takes_more_than_it_covers() {
        let (poco, tanto) = (Duration::from_millis(90), Duration::from_millis(900));
        for (su_una, a_mano, durata) in [
            (false, false, poco),
            (false, true, poco),
            (true, false, tanto),
            (true, true, poco),
        ] {
            assert_eq!(gesto(true, su_una, a_mano, durata), Gesto::Pennello);
        }
        // By hand not even a touch looks for the thing under it, nor does a long press.
        assert_eq!(gesto(false, false, true, poco), Gesto::Pennello);
        assert_eq!(gesto(false, false, false, tanto), Gesto::Pennello);
        assert_eq!(gesto(false, false, false, poco), Gesto::Tocco);
        assert_eq!(gesto(false, true, true, poco), Gesto::Scelta);
    }
}
