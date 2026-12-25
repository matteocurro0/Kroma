//! The look of one photo given to another: the photo it comes from is chosen in the library or
//! among the files, then its look is put on the open photo.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Stile as Globale};
use kroma_motore::stile::{self, Aspetto};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    /// The photo the look comes from, and its look once read.
    static MODELLO: RefCell<Option<(PathBuf, Option<Aspetto>)>> = const { RefCell::new(None) };
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Globale>();
    let weak = app.as_weak();
    g.on_prendi(move || {
        if let Some(app) = weak.upgrade()
            && let Some(p) = crate::libreria::scelte().into_iter().next()
        {
            usa(&app, p);
        }
    });
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        g.on_scegli(move |titolo| {
            let (weak, titolo) = (weak.clone(), titolo.to_string());
            std::thread::spawn(move || {
                let d = rfd::FileDialog::new().set_title(&titolo);
                if let Some(p) = d.pick_file() {
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        usa(&app, p);
                        applica(&app);
                    });
                }
            });
        });
    }
    let weak = app.as_weak();
    g.on_applica(move || {
        if let Some(app) = weak.upgrade() {
            applica(&app);
        }
    });
}

/// The look comes from `p` from now on.
fn usa(app: &MainWindow, p: PathBuf) {
    let g = app.global::<Globale>();
    g.set_nome(
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    g.set_errore(false);
    MODELLO.set(Some((p, None)));
    crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
}

/// Gives the open photo the look, on a worker.
fn applica(app: &MainWindow) {
    let g = app.global::<Globale>();
    let Some((modello, letto)) = MODELLO.with_borrow(Clone::clone) else {
        return;
    };
    let Some((aperta, s)) = STATO.with_borrow(|s| {
        s.foto
            .as_ref()
            .map(|f| (f.percorso.clone(), s.impostazioni.clone()))
    }) else {
        return;
    };
    if g.get_al_lavoro() {
        return;
    }
    g.set_al_lavoro(true);
    g.set_errore(false);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = letto
            .map_or_else(|| stile::di(&modello), Ok)
            .and_then(|come| {
                // A small copy of the photo is enough, and quick.
                let foto = kroma_motore::carica_per(&aperta, stile::LATO * 3, &s)
                    .map_err(|e| e.to_string())?;
                Ok((stile::dai(&foto, &s, &come), come))
            });
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Globale>();
            g.set_al_lavoro(false);
            let (nuove, come) = match esito {
                Ok(x) => x,
                Err(e) => {
                    avviso!("cannot take the look of {}: {e}", modello.display());
                    g.set_errore(true);
                    return;
                }
            };
            MODELLO.with_borrow_mut(|m| {
                if let Some((p, a)) = m
                    && *p == modello
                {
                    *a = Some(come);
                }
            });
            let ancora =
                STATO.with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == aperta));
            if ancora {
                // Only the look: what was changed meanwhile stays.
                crate::preset_sviluppo::usa(&app, "@stile", |s, _| {
                    let mut s = s.clone();
                    s.curve = nuove.curve;
                    s.color.saturation = nuove.color.saturation;
                    s.treatment = nuove.treatment;
                    s
                });
            }
        });
    });
}
