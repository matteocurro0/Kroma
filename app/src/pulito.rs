//! Noise taken out of the RAW: made once per photo, in the background, the first time it is
//! asked for. The photo is then read again with it.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Pulito};
use kroma_motore::pulito::{self, Avanzamento, Errore};
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
struct Lavoro {
    /// The photo being cleaned, and how it is going.
    ora: Option<(PathBuf, Arc<Avanzamento>)>,
    /// The last one that could not be, and why: it is not tried again by itself.
    guasta: Option<(PathBuf, Errore)>,
    orologio: Timer,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

pub fn avvia(app: &MainWindow, config: Option<&std::path::Path>) {
    if let Some(c) = config {
        pulito::cartella(c.join("puliti"));
    }
    let weak = app.as_weak();
    app.global::<Pulito>().on_ferma(move || {
        LAVORO.with_borrow(|l| {
            if let Some((_, a)) = &l.ora {
                a.ferma();
            }
        });
        // Nothing to wait for any more: the photo as it is.
        STATO.with_borrow_mut(|s| s.impostazioni.enhance.denoise = 0.0);
        if let Some(app) = weak.upgrade() {
            crate::pannello::cambiate(&app);
        }
    });
}

/// Starts what the open photo needs, and shows how it is going.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Pulito>();
    let Some((foto, raw, voluta, fatta)) = STATO.with_borrow(|s| {
        let f = s.foto.as_ref()?;
        Some((
            f.percorso.clone(),
            f.info.raw,
            pulito::quanto(&s.impostazioni) > 0.0,
            f.pulita.is_some(),
        ))
    }) else {
        return;
    };
    LAVORO.with_borrow_mut(|l| {
        if l.guasta
            .as_ref()
            .is_some_and(|(p, _)| *p != foto || !voluta)
        {
            l.guasta = None;
        }
        // Another photo is open: its turn, the other one can wait to be opened again.
        if let Some((p, a)) = &l.ora
            && *p != foto
        {
            a.ferma();
        }
    });
    g.set_adatta(raw);
    let serve = raw && voluta && !fatta && !pulito::pronta(&foto);
    let guasta = LAVORO.with_borrow(|l| l.guasta.as_ref().map(|(_, e)| *e == Errore::NonAdatta));
    g.set_guasto(match guasta {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    });
    let libero = LAVORO.with_borrow(|l| l.ora.is_none());
    if serve && guasta.is_none() && libero {
        inizia(app, foto.clone());
    }
    let sua = LAVORO.with_borrow(|l| l.ora.as_ref().is_some_and(|(p, _)| *p == foto));
    g.set_lavora(sua && serve);
}

fn inizia(app: &MainWindow, foto: PathBuf) {
    let a = Arc::new(Avanzamento::default());
    app.global::<Pulito>().set_quanto(0.0);
    let weak = app.as_weak();
    LAVORO.with_borrow_mut(|l| {
        l.ora = Some((foto.clone(), a.clone()));
        let (w, a) = (weak.clone(), a.clone());
        l.orologio.start(
            TimerMode::Repeated,
            std::time::Duration::from_millis(120),
            move || {
                if let Some(app) = w.upgrade() {
                    app.global::<Pulito>().set_quanto(a.quanto());
                }
            },
        );
    });
    std::thread::spawn(move || {
        let esito = pulito::fai(&foto, &a);
        let _ = weak.upgrade_in_event_loop(move |app| {
            LAVORO.with_borrow_mut(|l| {
                l.orologio.stop();
                l.ora = None;
                match esito {
                    Ok(()) => crate::aptica::vibra(crate::ui::TipoAptico::Conferma),
                    Err(Errore::Fermata) => {}
                    Err(e) => {
                        avviso!("cannot clean {}: {e}", foto.display());
                        l.guasta = Some((foto, e));
                    }
                }
            });
            aggiorna(&app);
            app.window().request_redraw();
        });
    });
}
