//! Red eyes, a part of the retouching tool: a tap on an eye darkens its pupil and takes the red
//! away; an animal's keeps its catchlight.

use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno, Puntatore, Tratto};
use crate::ui::{Macchie, MainWindow, TipoAptico};
use kroma_motore::develop::RedEye;
use kroma_motore::inquadratura::Inquadratura;
use slint::ComponentHandle;
use std::cell::RefCell;

/// The radii an eye can have, in long edges.
const RAGGI: (f64, f64) = (0.003, 0.15);

#[derive(Clone, Copy, Debug)]
enum Presa {
    /// The eye, taken this far from its middle.
    Occhio(f64, f64),
    /// Its edge.
    Bordo,
}

#[derive(Default)]
struct Lavoro {
    scelto: Option<usize>,
    presa: Option<Presa>,
    /// The next eyes are an animal's.
    animale: bool,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

/// Whether the retouching tool is about eyes now.
pub fn attivi(app: &MainWindow) -> bool {
    app.global::<Macchie>().get_occhi()
}

/// Changes the photo's eyes.
fn modifica(app: &MainWindow, f: impl FnOnce(&mut Vec<RedEye>)) {
    let cambiato = STATO.with_borrow_mut(|s| {
        let prima = s.impostazioni.red_eye.clone();
        f(&mut s.impostazioni.red_eye);
        s.impostazioni.red_eye != prima
    });
    if cambiato {
        crate::modifiche::segna();
        crate::modifiche::aggiorna_pulsanti(app);
        app.window().request_redraw();
    }
    aggiorna(app);
}

/// Nothing held or chosen.
pub fn inizia() {
    LAVORO.with_borrow_mut(|l| {
        l.scelto = None;
        l.presa = None;
    });
}

/// Shows the chosen eye's values.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Macchie>();
    STATO.with_borrow(|s| {
        let v = &s.impostazioni.red_eye;
        LAVORO.with_borrow_mut(|l| {
            l.scelto = l.scelto.filter(|i| *i < v.len());
            let e = l.scelto.map(|i| v[i]);
            g.set_quanti_occhi(v.len() as i32);
            g.set_occhio(l.scelto.map_or(-1, |i| i as i32));
            g.set_animale(e.map_or(l.animale, |e| e.pet));
            if let Some(e) = e {
                g.set_pupilla(e.pupil_size as f32);
                g.set_scuro(e.darken as f32);
            }
        });
    });
    tela::ridisegna(app);
}

/// How far (`x`, `y`) is from the middle of the eye, over its radius there.
fn dentro(e: &RedEye, q: &Inquadratura, x: f64, y: f64) -> (f64, f64) {
    let (cx, cy) = q.da_macchie(e.center);
    let d = (x - cx).hypot((y - cy) / q.aspetto());
    (d, q.larghezza(e.rx.max(e.ry)))
}

fn sotto(
    v: &[RedEye],
    scelto: Option<usize>,
    q: &Inquadratura,
    c: &Colpo,
) -> Option<(usize, Presa)> {
    if let Some((i, e)) = scelto.and_then(|i| Some((i, v.get(i)?))) {
        let (d, r) = dentro(e, q, c.x, c.y);
        if r > 1.6 * c.presa && (d - r).abs() < 0.45 * c.presa {
            return Some((i, Presa::Bordo));
        }
    }
    v.iter().enumerate().rev().find_map(|(i, e)| {
        let (d, r) = dentro(e, q, c.x, c.y);
        let (cx, cy) = q.da_macchie(e.center);
        (d < r.max(c.presa)).then_some((i, Presa::Occhio(cx - c.x, cy - c.y)))
    })
}

/// The pointer went down: on an eye it takes it, elsewhere it makes one, `raggio` wide.
pub fn premi(app: &MainWindow, c: &Colpo, raggio: f64) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let trovato = LAVORO.with_borrow_mut(|l| {
        let t = STATO.with_borrow(|s| sotto(&s.impostazioni.red_eye, l.scelto, &q, c));
        l.scelto = t.map(|t| t.0);
        l.presa = t.map(|t| t.1);
        t.is_some()
    });
    if trovato {
        crate::aptica::vibra(TipoAptico::Tocco);
        aggiorna(app);
        return;
    }
    let animale = LAVORO.with_borrow(|l| l.animale);
    let r = raggio.clamp(RAGGI.0, RAGGI.1);
    let nuovo = RedEye {
        center: q.a_macchie(c.x, c.y),
        rx: r,
        ry: r,
        pet: animale,
        ..RedEye::default()
    };
    let mut i = 0;
    modifica(app, |v| {
        v.push(nuovo);
        i = v.len() - 1;
    });
    LAVORO.with_borrow_mut(|l| {
        l.scelto = Some(i);
        l.presa = Some(Presa::Occhio(0.0, 0.0));
    });
    crate::aptica::vibra(TipoAptico::Scatto);
    aggiorna(app);
}

/// The pointer moved while down.
pub fn muovi(app: &MainWindow, c: &Colpo) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let Some((i, presa)) = LAVORO.with_borrow(|l| l.scelto.zip(l.presa)) else {
        return;
    };
    modifica(app, |v| {
        let Some(e) = v.get_mut(i) else { return };
        match presa {
            Presa::Occhio(dx, dy) => {
                e.center = q.a_macchie((c.x + dx).clamp(0.0, 1.0), (c.y + dy).clamp(0.0, 1.0));
            }
            Presa::Bordo => {
                let r = q.in_lunghi(dentro(e, &q, c.x, c.y).0);
                let r = r.clamp(RAGGI.0, RAGGI.1);
                (e.rx, e.ry) = (r, r);
            }
        }
    });
}

/// The pointer went up, or the gesture became something else.
pub fn rilascia(app: &MainWindow) {
    LAVORO.with_borrow_mut(|l| l.presa = None);
    aggiorna(app);
}

/// Which pointer shows over the photo.
pub fn puntatore(c: &Colpo) -> Puntatore {
    let Some(q) = tela::inquadratura() else {
        return Puntatore::Punta;
    };
    let scelto = LAVORO.with_borrow(|l| l.scelto);
    match STATO.with_borrow(|s| sotto(&s.impostazioni.red_eye, scelto, &q, c)) {
        None => Puntatore::Punta,
        Some((_, Presa::Bordo)) => Puntatore::Misura,
        Some(_) => Puntatore::Sposta,
    }
}

/// The chosen eye goes away, or all of them.
pub fn elimina(app: &MainWindow, tutti: bool) {
    let scelto = LAVORO.with_borrow_mut(|l| l.scelto.take());
    modifica(app, |v| {
        if tutti {
            v.clear();
        } else if let Some(i) = scelto.filter(|i| *i < v.len()) {
            v.remove(i);
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// Nothing chosen any more; false when nothing was.
pub fn deseleziona(app: &MainWindow) -> bool {
    let c = LAVORO.with_borrow_mut(|l| l.scelto.take()).is_some();
    aggiorna(app);
    c
}

/// Changes the chosen eye: 0 the pupil's size, 1 how dark, 2 an animal's or not.
pub fn cambia(app: &MainWindow, che: i32, valore: f64) {
    let scelto = LAVORO.with_borrow_mut(|l| {
        if che == 2 {
            l.animale = valore > 0.5;
        }
        l.scelto
    });
    modifica(app, |v| {
        if let Some(e) = scelto.and_then(|i| v.get_mut(i)) {
            match che {
                0 => e.pupil_size = valore,
                1 => e.darken = valore,
                _ => e.pet = valore > 0.5,
            }
        }
    });
}

/// Draws the eyes.
pub fn disegna(d: &mut Disegno, q: &Inquadratura) {
    let scelto = LAVORO.with_borrow(|l| l.scelto);
    STATO.with_borrow(|s| {
        for (i, e) in s.impostazioni.red_eye.iter().enumerate() {
            let tratto = if scelto == Some(i) {
                Tratto::Scelto
            } else {
                Tratto::Altro
            };
            d.contorno(
                tratto,
                &[q.da_macchie(e.center)],
                q.larghezza(e.rx.max(e.ry)),
            );
        }
    });
}
