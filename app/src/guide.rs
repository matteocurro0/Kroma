//! Perspective by hand: up to four lines drawn along what should be upright or level, and the
//! photo turns until they are. The ends can be moved, a line taken away.

use crate::pannello::cambiate;
use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno, Puntatore, Tratto};
use crate::ui::{Gruppi, MainWindow, TipoAptico};
use kroma_motore::automatico;
use kroma_motore::inquadratura::Inquadratura;
use slint::ComponentHandle;
use std::cell::RefCell;

type Punto = (f64, f64);

/// The line being drawn, or whose end is being moved: the photo turns only once it is let go,
/// or the ground would move under the pointer.
#[derive(Clone, Copy, Debug)]
struct Presa {
    /// The line it was, when it is not new.
    quale: Option<usize>,
    /// The end that stays, and the one the pointer holds.
    ferma: Punto,
    mossa: Punto,
}

#[derive(Default)]
struct Lavoro {
    scelta: Option<usize>,
    presa: Option<Presa>,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

/// The lines as they are shown.
fn mostrate(q: &Inquadratura) -> Vec<[Punto; 2]> {
    STATO.with_borrow(|s| automatico::guide(&s.impostazioni, q))
}

fn distanza(a: Punto, b: Punto, aspetto: f64) -> f64 {
    (a.0 - b.0).hypot((a.1 - b.1) / aspetto)
}

/// How far `p` is from the line between `a` and `b`.
fn dalla_linea(p: Punto, [a, b]: [Punto; 2], aspetto: f64) -> f64 {
    let v = (b.0 - a.0, (b.1 - a.1) / aspetto);
    let w = (p.0 - a.0, (p.1 - a.1) / aspetto);
    let t = ((v.0 * w.0 + v.1 * w.1) / (v.0 * v.0 + v.1 * v.1).max(1e-12)).clamp(0.0, 1.0);
    (w.0 - t * v.0).hypot(w.1 - t * v.1)
}

/// The end of a line under the pointer: the line, and whether it is its second end.
fn capo(linee: &[[Punto; 2]], c: &Colpo, aspetto: f64) -> Option<(usize, bool)> {
    linee
        .iter()
        .enumerate()
        .flat_map(|(i, l)| [((i, false), l[0]), ((i, true), l[1])])
        .map(|(k, p)| (k, distanza(p, (c.x, c.y), aspetto)))
        .filter(|(_, d)| *d < c.presa)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// The line under the pointer.
fn linea(linee: &[[Punto; 2]], c: &Colpo, aspetto: f64) -> Option<usize> {
    linee
        .iter()
        .position(|l| dalla_linea((c.x, c.y), *l, aspetto) < 0.6 * c.presa)
}

/// The tool opened.
pub fn inizia(app: &MainWindow) {
    LAVORO.take();
    aggiorna(app);
}

/// Tells the panel how many lines there are, and draws them.
pub fn aggiorna(app: &MainWindow) {
    let n = STATO.with_borrow(|s| automatico::quante_guide(&s.impostazioni));
    let scelta = LAVORO.with_borrow_mut(|l| {
        l.scelta = l.scelta.filter(|i| *i < n);
        l.scelta
    });
    let g = app.global::<Gruppi>();
    g.set_guide(n as i32);
    g.set_guida_scelta(scelta.map_or(-1, |i| i as i32));
    tela::ridisegna(app);
}

/// The pointer went down.
pub fn premi(app: &MainWindow, c: &Colpo) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let linee = mostrate(&q);
    LAVORO.with_borrow_mut(|l| {
        l.presa = None;
        if let Some((i, secondo)) = capo(&linee, c, q.aspetto()) {
            l.scelta = Some(i);
            l.presa = Some(Presa {
                quale: Some(i),
                ferma: linee[i][usize::from(!secondo)],
                mossa: linee[i][usize::from(secondo)],
            });
        } else if let Some(i) = linea(&linee, c, q.aspetto()) {
            l.scelta = Some(i);
        } else {
            l.scelta = None;
            if linee.len() < automatico::GUIDE {
                l.presa = Some(Presa {
                    quale: None,
                    ferma: (c.x, c.y),
                    mossa: (c.x, c.y),
                });
            }
        }
    });
    crate::aptica::vibra(TipoAptico::Tocco);
    aggiorna(app);
}

/// The pointer moved while down.
pub fn muovi(app: &MainWindow, c: &Colpo) {
    LAVORO.with_borrow_mut(|l| {
        if let Some(p) = &mut l.presa {
            p.mossa = (c.x, c.y);
        }
    });
    tela::ridisegna(app);
}

/// The pointer went up: the photo turns.
pub fn rilascia(app: &MainWindow) {
    let presa = LAVORO.with_borrow_mut(|l| l.presa.take());
    if let (Some(p), Some(q)) = (presa, tela::inquadratura())
        // A tap is no line.
        && distanza(p.ferma, p.mossa, q.aspetto()) > 0.03
    {
        let i = STATO.with_borrow_mut(|s| {
            automatico::metti_guida(&mut s.impostazioni, &q, p.quale, p.ferma, p.mossa)
        });
        LAVORO.with_borrow_mut(|l| l.scelta = i);
        crate::aptica::vibra(TipoAptico::Scatto);
        cambiate(app);
    }
    aggiorna(app);
}

/// The gesture became something else: nothing is drawn.
pub fn lascia(app: &MainWindow) {
    LAVORO.with_borrow_mut(|l| l.presa = None);
    tela::ridisegna(app);
}

/// Takes the chosen line away, or the last one.
pub fn elimina(app: &MainWindow) {
    let scelta = LAVORO.with_borrow_mut(|l| l.scelta.take());
    STATO.with_borrow_mut(|s| automatico::togli_guida(&mut s.impostazioni, scelta));
    crate::aptica::vibra(TipoAptico::Conferma);
    cambiate(app);
    aggiorna(app);
}

/// Nothing chosen any more; false when nothing was.
pub fn deseleziona(app: &MainWindow) -> bool {
    let c = LAVORO.with_borrow_mut(|l| l.scelta.take()).is_some();
    aggiorna(app);
    c
}

/// Which pointer shows over the photo.
pub fn puntatore(c: &Colpo) -> Puntatore {
    let Some(q) = tela::inquadratura() else {
        return Puntatore::Niente;
    };
    let linee = mostrate(&q);
    if capo(&linee, c, q.aspetto()).is_some() || linea(&linee, c, q.aspetto()).is_some() {
        Puntatore::Sposta
    } else if linee.len() < automatico::GUIDE {
        Puntatore::Mira
    } else {
        Puntatore::Niente
    }
}

/// Draws the lines.
pub fn disegna(d: &mut Disegno, q: &Inquadratura) {
    LAVORO.with_borrow(|l| {
        for (i, linea) in mostrate(q).into_iter().enumerate() {
            if l.presa.is_some_and(|p| p.quale == Some(i)) {
                continue;
            }
            let scelta = l.scelta == Some(i);
            let tratto = if scelta {
                Tratto::Scelto
            } else {
                Tratto::Altro
            };
            d.linea(tratto, linea);
            for p in linea {
                d.punto(p, scelta);
            }
        }
        if let Some(p) = l.presa {
            d.linea(Tratto::Scelto, [p.ferma, p.mossa]);
            d.punto(p.ferma, true);
            d.punto(p.mossa, true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_end_is_taken_before_the_line() {
        let linee = [[(0.1, 0.1), (0.1, 0.9)], [(0.2, 0.1), (0.9, 0.1)]];
        let c = |x, y| Colpo {
            alt: false,
            x,
            y,
            presa: 0.03,
        };
        assert_eq!(capo(&linee, &c(0.11, 0.89), 1.5), Some((0, true)));
        assert_eq!(capo(&linee, &c(0.11, 0.5), 1.5), None);
        assert_eq!(linea(&linee, &c(0.11, 0.5), 1.5), Some(0));
        assert_eq!(linea(&linee, &c(0.5, 0.5), 1.5), None);
    }
}
