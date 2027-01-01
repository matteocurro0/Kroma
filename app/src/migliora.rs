//! The improvements in the panel: one slider each, and the search for what it works on the first
//! time it is moved.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Migliora, Miglioria};
use kroma_motore::migliora;
use kroma_motore::ricerca::{Ricerca as Domanda, Trovato};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;

const QUANTI: usize = migliora::TUTTI.len();

/// A slider moved before its place was found.
#[derive(Clone, Copy, Default, PartialEq)]
enum Ricerca {
    #[default]
    Ferma,
    /// Under way, with the value to give when it ends.
    Cerca(f64),
    /// The photo has none.
    Niente,
}

#[derive(Default)]
struct Stato {
    foto: Option<PathBuf>,
    /// How the open photo is turned: what was not found one way up may be found another.
    giro: u8,
    ricerche: [Ricerca; QUANTI],
}

thread_local! {
    static LAVORO: RefCell<Stato> = RefCell::default();
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Migliora>();
    g.set_voci(ModelRc::new(VecModel::from(vec![
        Miglioria::default();
        QUANTI
    ])));
    let weak = app.as_weak();
    g.on_muovi(move |i, v| {
        if let (Some(app), Ok(i)) = (weak.upgrade(), usize::try_from(i)) {
            muovi(&app, i, f64::from(v));
        }
    });
    let weak = app.as_weak();
    g.on_lascia(move || {
        if let Some(app) = weak.upgrade() {
            lascia(&app);
        }
    });
}

/// Those back at zero leave nothing behind.
fn lascia(app: &MainWindow) {
    let tolte = STATO.with_borrow_mut(|s| {
        let prima = s.impostazioni.masks.len();
        migliora::togli(&mut s.impostazioni);
        s.impostazioni.masks.len() != prima
    });
    if tolte {
        crate::pannello::cambiate(app);
    }
}

fn muovi(app: &MainWindow, i: usize, v: f64) {
    if i >= QUANTI {
        return;
    }
    let messo = STATO.with_borrow_mut(|s| migliora::imposta(&mut s.impostazioni, i, v));
    if messo {
        crate::pannello::cambiate(app);
        return;
    }
    let gia = LAVORO.with_borrow_mut(|l| {
        let gia = matches!(l.ricerche[i], Ricerca::Cerca(_));
        l.ricerche[i] = Ricerca::Cerca(v);
        gia
    });
    aggiorna(app);
    if gia {
        return;
    }
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let weak = app.as_weak();
    crate::lavoro::rete("enhance", move || {
        let forma =
            crate::ricerca::trova(&foto, &s, &Domanda::Migliora(i)).and_then(Trovato::forma);
        let _ = weak.upgrade_in_event_loop(move |app| {
            // Another photo is open by now, or this one was turned.
            let ancora = STATO.with_borrow(|st| {
                st.foto
                    .as_ref()
                    .is_some_and(|f| f.percorso == foto.percorso)
                    && st.impostazioni.orientation == s.orientation
            });
            if !ancora {
                return;
            }
            let voluto = LAVORO.with_borrow_mut(|l| {
                let v = match l.ricerche[i] {
                    Ricerca::Cerca(v) => v,
                    _ => 0.0,
                };
                l.ricerche[i] = if forma.is_some() {
                    Ricerca::Ferma
                } else {
                    Ricerca::Niente
                };
                v
            });
            match forma {
                Some(f) if voluto > 0.0 => {
                    STATO.with_borrow_mut(|st| {
                        migliora::metti(&mut st.impostazioni, i, f);
                        migliora::imposta(&mut st.impostazioni, i, voluto);
                    });
                    crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
                    crate::pannello::cambiate(&app);
                    crate::registro::annota("enhance: on the photo");
                }
                _ => aggiorna(&app),
            }
        });
    });
}

/// Shows the improvements as the open photo has them.
pub fn aggiorna(app: &MainWindow) {
    let voci = app.global::<Migliora>().get_voci();
    let nuove = STATO.with_borrow(|s| {
        LAVORO.with_borrow_mut(|l| {
            let foto = s.foto.as_ref().map(|f| f.percorso.clone());
            let giro = s.impostazioni.orientation as u8;
            if l.foto != foto || l.giro != giro {
                *l = Stato {
                    foto,
                    giro,
                    ..Stato::default()
                };
            }
            std::array::from_fn::<Miglioria, QUANTI, _>(|i| Miglioria {
                valore: match l.ricerche[i] {
                    Ricerca::Cerca(v) => v as f32,
                    _ => migliora::valore(&s.impostazioni, i) as f32,
                },
                cerca: matches!(l.ricerche[i], Ricerca::Cerca(_)),
                niente: l.ricerche[i] == Ricerca::Niente && !migliora::trovato(&s.impostazioni, i),
            })
        })
    });
    for (i, v) in nuove.into_iter().enumerate() {
        if voci.row_data(i).as_ref() != Some(&v) {
            voci.set_row_data(i, v);
        }
    }
}
