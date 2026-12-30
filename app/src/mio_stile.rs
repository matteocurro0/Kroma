//! The user's own style: learnt from the archive when they ask, kept beside the settings, and put
//! on the open photo.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Stile as Globale};
use kroma_motore::mio_stile::MioStile;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The learning under way: an older one stops.
static GIRO: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static MIO: RefCell<Option<Arc<MioStile>>> = const { RefCell::new(None) };
}

pub fn avvia(app: &MainWindow, cartella: Option<PathBuf>) {
    let file = cartella.map(|c| c.join("mio_stile.json"));
    tieni(app, file.as_deref().and_then(MioStile::carica));
    let g = app.global::<Globale>();
    let weak = app.as_weak();
    g.on_impara(move || {
        if let Some(app) = weak.upgrade() {
            impara(&app, file.clone());
        }
    });
    let weak = app.as_weak();
    g.on_applica_mio(move || {
        if let Some(app) = weak.upgrade() {
            applica(&app);
        }
    });
}

fn tieni(app: &MainWindow, s: Option<MioStile>) {
    app.global::<Globale>()
        .set_mio(s.as_ref().map_or(0, |s| s.foto as i32));
    MIO.set(s.map(Arc::new));
}

fn impara(app: &MainWindow, file: Option<PathBuf>) {
    let g = app.global::<Globale>();
    let giro = GIRO.fetch_add(1, Ordering::Relaxed) + 1;
    if g.get_impara_a() >= 0.0 {
        g.set_impara_a(-1.0);
        return;
    }
    g.set_poche(-1);
    g.set_impara_a(0.0);
    let foto = crate::archivio::foto();
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = kroma_motore::mio_stile::impara(&foto, |n, tutte| {
            let _ = weak.upgrade_in_event_loop(move |app| {
                let g = app.global::<Globale>();
                if GIRO.load(Ordering::Relaxed) == giro {
                    g.set_impara_a(g.get_impara_a().max(n as f32 / tutte.max(1) as f32));
                }
            });
            GIRO.load(Ordering::Relaxed) == giro
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            if GIRO.load(Ordering::Relaxed) != giro {
                return;
            }
            let g = app.global::<Globale>();
            g.set_impara_a(-1.0);
            match esito {
                Ok(s) => {
                    if let Some(Err(e)) = file.map(|f| s.salva(&f)) {
                        avviso!("cannot keep the learnt style: {e}");
                    }
                    tieni(&app, Some(s));
                    crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
                }
                Err(quante) => g.set_poche(quante.map_or(-1, |n| n as i32)),
            }
        });
    });
}

/// Puts the style on the open photo, on a worker.
fn applica(app: &MainWindow) {
    let Some(mio) = MIO.with_borrow(Clone::clone) else {
        return;
    };
    let Some((aperta, s)) = STATO.with_borrow(|s| {
        s.foto
            .as_ref()
            .map(|f| (f.percorso.clone(), s.impostazioni.clone()))
    }) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        // A small copy of the photo is enough, and quick.
        let nuove = kroma_motore::carica_per(&aperta, kroma_motore::stile::LATO * 3, &s)
            .ok()
            .and_then(|foto| mio.dai(&foto, &s));
        let _ = weak.upgrade_in_event_loop(move |app| {
            let ancora =
                STATO.with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == aperta));
            if let Some(nuove) = nuove.filter(|_| ancora) {
                // What was changed meanwhile and is no part of a style stays.
                crate::preset_sviluppo::usa(&app, "@mio", |s, _| {
                    let mut n = nuove;
                    n.crop = s.crop;
                    n.orientation = s.orientation;
                    n.masks.clone_from(&s.masks);
                    n.spots.clone_from(&s.spots);
                    n.erase.clone_from(&s.erase);
                    n.layers.clone_from(&s.layers);
                    n
                });
            }
        });
    });
}
