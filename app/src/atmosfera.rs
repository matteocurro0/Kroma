//! The air of the photo: where its sun is. The rest is controls like the others.

use crate::sviluppo::STATO;
use crate::ui::{Atmosfera, MainWindow};
use kroma_motore::atmosfera;
use kroma_motore::ricerca::{Ricerca, Trovato};
use slint::ComponentHandle;

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Atmosfera>();
    let weak = app.as_weak();
    g.on_sposta(move |x, y| {
        let Some(app) = weak.upgrade() else { return };
        STATO.with_borrow_mut(|st| {
            if let Some(foto) = st.foto.clone() {
                atmosfera::qui(&mut st.impostazioni, &foto, f64::from(x), f64::from(y));
                // Where it is shows only with some light.
                let a = &mut st.impostazioni.atmosphere;
                if a.rays <= 0.0 && a.golden <= 0.0 {
                    a.rays = 40.0;
                }
            }
        });
        crate::pannello::cambiate(&app);
    });
    let weak = app.as_weak();
    g.on_cerca_sole(move |ancora| {
        if let Some(app) = weak.upgrade() {
            cerca(&app, ancora);
        }
    });
}

/// Looks for where the light comes from, unless the sun has a place already (`ancora`: anyway).
fn cerca(app: &MainWindow, ancora: bool) {
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    if !ancora && !atmosfera::sole_fermo(&s) {
        return;
    }
    let weak = app.as_weak();
    crate::lavoro::rete("sun", move || {
        let Some(Trovato::Punto(Some(dove))) = crate::ricerca::trova(&foto, &s, &Ricerca::Sole)
        else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |app| {
            let messo = STATO.with_borrow_mut(|st| {
                let sua = st
                    .foto
                    .as_ref()
                    .is_some_and(|f| f.percorso == foto.percorso)
                    && st.impostazioni.orientation == s.orientation;
                // Moved by hand in the meantime: it stays there.
                let a = &mut st.impostazioni.atmosphere;
                let fermo = (a.sun_x, a.sun_y) == (s.atmosphere.sun_x, s.atmosphere.sun_y);
                if sua && fermo {
                    (a.sun_x, a.sun_y) = dove;
                }
                sua && fermo
            });
            if messo {
                crate::pannello::cambiate(&app);
            }
        });
    });
}

/// Shows the sun where the open photo has it.
pub fn aggiorna(app: &MainWindow) {
    let dove = STATO.with_borrow(|s| s.foto.as_ref().map(|f| atmosfera::dove(&s.impostazioni, f)));
    if let Some((x, y)) = dove {
        let g = app.global::<Atmosfera>();
        g.set_sole_x(x as f32);
        g.set_sole_y(y as f32);
    }
}
