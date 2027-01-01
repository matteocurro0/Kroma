//! What is done to all the selected photos at once: pasting settings, a preset, back to the
//! original, and editing them together in the develop view (each change of the open photo is
//! made on the others too).

use crate::ui::{MainWindow, Selezione, TipoAptico};
use kroma_motore::DevelopSettings;
use kroma_motore::preset::Preset;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};

type Cambio = Box<dyn FnOnce() + Send>;

thread_local! {
    static WEAK: RefCell<Option<slint::Weak<MainWindow>>> = const { RefCell::new(None) };
    static INSIEME: Cell<bool> = const { Cell::new(false) };
    /// The work, done in the order it was asked for.
    static CODA: RefCell<Option<Sender<Cambio>>> = const { RefCell::new(None) };
    /// The settings the last batch replaced, to take it back.
    static PRIMA: RefCell<Vec<(PathBuf, DevelopSettings)>> = const { RefCell::new(Vec::new()) };
}

/// Batches asked for and not finished.
static IN_CORSO: AtomicU32 = AtomicU32::new(0);

/// Connects the bar of the selection.
pub fn avvia(app: &MainWindow) {
    WEAK.set(Some(app.as_weak()));
    let (tx, rx) = channel::<Cambio>();
    let _ = std::thread::Builder::new()
        .name("kroma-insieme".into())
        .spawn(move || rx.into_iter().for_each(|c| c()));
    CODA.set(Some(tx));
    let g = app.global::<Selezione>();
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $corpo:expr) => {{
            let weak = app.as_weak();
            g.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $corpo;
                }
            });
        }};
    }
    collega!(on_tutte, |app| crate::libreria::seleziona_tutte(&app, true));
    collega!(on_nessuna, |app| crate::libreria::seleziona_tutte(
        &app, false
    ));
    collega!(on_esporta, |app| crate::esportazione::apri_selezione(&app));
    collega!(on_copia, |app| crate::preset_sviluppo::copia(&app));
    collega!(on_incolla, |_app| incolla());
    collega!(on_preset, |_app, i| {
        if let Some(p) = crate::preset_sviluppo::numero(i) {
            let nome = p.name.clone();
            applica(p, nome);
        }
    });
    collega!(on_azzera, |_app| cambia("@azzera", |_, s| {
        // The crop and the retouching stay: "original" is about the look.
        let vuote = kroma_motore::preset::copia(&DevelopSettings::default());
        Ok(vuote.apply(s, 1.0))
    }));
    collega!(on_annulla, |app| annulla(&app));
    collega!(on_modifica_insieme, |app, si| {
        INSIEME.set(si);
        if si && app.get_in_libreria() {
            crate::libreria::apri_selezionata(&app);
        }
        mostra(&app);
        crate::libreria::mostra_valutazione(&app);
    });
}

/// Whether the selected photos are edited together with the open one.
pub fn insieme() -> bool {
    INSIEME.get()
}

/// Shows how many photos are selected and what can be done.
pub fn mostra(app: &MainWindow) {
    let quante = crate::libreria::scelte().len();
    if quante < 2 {
        INSIEME.set(false);
    }
    let g = app.global::<Selezione>();
    g.set_quante(i32::try_from(quante).unwrap_or(i32::MAX));
    g.set_insieme(INSIEME.get());
    g.set_c_e_copia(crate::preset_sviluppo::appunti().is_some());
    g.set_annullabile(PRIMA.with_borrow(|p| !p.is_empty()));
}

/// Pastes the copied settings on the selected photos.
pub fn incolla() {
    if let Some(p) = crate::preset_sviluppo::appunti() {
        applica(p, "@incolla".into());
    }
}

/// Applies `p` to the selected photos.
fn applica(p: Preset, nota: String) {
    // White balance in Kelvin depends on each photo's camera: only then the file is opened.
    let bianco = p.settings.get("wb").is_some();
    // Masks look at each photo.
    let maschere = p.settings.get("masks").is_some();
    cambia(&nota, move |foto, s| {
        if !bianco && !maschere {
            return Ok(p.apply(s, 1.0));
        }
        let f = kroma_motore::carica(foto, if maschere { 1600 } else { 64 })
            .map_err(|e| e.to_string())?;
        let n = kroma_motore::preset::applica(&p, s, &f);
        if kroma_motore::preset::da_completare(&n, s) {
            return crate::ricerca::completa(&Arc::new(f), n, s);
        }
        Ok(n)
    });
}

/// Changes the settings of every selected photo with `f`, on the worker.
fn cambia(
    nota: &str,
    f: impl Fn(&std::path::Path, &DevelopSettings) -> Result<DevelopSettings, String>
    + Send
    + Sync
    + 'static,
) {
    let foto = crate::libreria::scelte();
    if foto.is_empty() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    lavora(foto, nota.to_owned(), Arc::new(f), true);
}

type Regola =
    dyn Fn(&std::path::Path, &DevelopSettings) -> Result<DevelopSettings, String> + Send + Sync;

/// Puts in the queue the change `f` of `foto`; `annullabile` remembers what they were.
fn lavora(foto: Vec<PathBuf>, nota: String, f: Arc<Regola>, annullabile: bool) {
    let Some(weak) = WEAK.with_borrow(Clone::clone) else {
        return;
    };
    IN_CORSO.fetch_add(1, Ordering::SeqCst);
    let lavoro = move || {
        let tutte = foto.len();
        let mut fatte = Vec::with_capacity(tutte);
        let mut prima = Vec::with_capacity(tutte);
        for (k, p) in foto.into_iter().enumerate() {
            let mut era = None;
            let esito = crate::modifiche::modifica_file(&p, &nota, |s| {
                let nuove = f(&p, s)?;
                era = Some(std::mem::replace(s, nuove));
                Ok(())
            });
            match esito {
                Ok(file) => {
                    if let Some(era) = era {
                        prima.push((p.clone(), era));
                    }
                    fatte.push((p, file));
                }
                Err(e) => avviso!("cannot change {}: {e}", p.display()),
            }
            if tutte > 1 {
                let quota = (k + 1) as f32 / tutte as f32;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.global::<Selezione>().set_avanzamento(quota);
                });
            }
        }
        let resta = IN_CORSO.fetch_sub(1, Ordering::SeqCst) - 1;
        let _ = weak.upgrade_in_event_loop(move |app| {
            if annullabile {
                PRIMA.set(prima);
                crate::aptica::vibra(TipoAptico::Conferma);
            }
            crate::libreria::cambiate(&app, fatte);
            mostra(&app);
            if resta == 0 {
                app.global::<Selezione>().set_avanzamento(1.0);
            }
        });
    };
    CODA.with_borrow(|c| {
        if let Some(c) = c {
            let _ = c.send(Box::new(lavoro));
        }
    });
}

/// Gives the photos of the last batch the settings they had.
fn annulla(app: &MainWindow) {
    let prima = PRIMA.take();
    let foto = prima.iter().map(|(p, _)| p.clone()).collect();
    lavora(
        foto,
        "@annulla".into(),
        Arc::new(move |p, s| {
            Ok(prima
                .iter()
                .find(|(x, _)| x == p)
                .map_or_else(|| s.clone(), |(_, i)| i.clone()))
        }),
        false,
    );
    mostra(app);
}

/// The open photo went from `prima` to `dopo`: the photos edited together with it follow.
pub fn propaga(prima: &DevelopSettings, dopo: &DevelopSettings, nota: &str) {
    if !insieme() || prima == dopo {
        return;
    }
    let aperta = WEAK.with_borrow(|w| w.as_ref()?.upgrade().map(|a| a.get_indice_aperto() >= 0))
        == Some(true);
    let mut foto = crate::libreria::scelte();
    let qui = crate::libreria::aperta();
    foto.retain(|p| Some(p) != qui.as_ref());
    if !aperta || foto.is_empty() {
        return;
    }
    let (prima, dopo) = (prima.clone(), dopo.clone());
    lavora(
        foto,
        nota.to_owned(),
        Arc::new(move |p, s| {
            let mut n = kroma_motore::cronologia::trasferisci(&prima, &dopo, s);
            let maschere = kroma_motore::intelligenti::da_ritrovare(&n, s);
            let linee = kroma_motore::automatico::da_raddrizzare(&n);
            if maschere || linee {
                let f = kroma_motore::carica(p, 1600).map_err(|e| e.to_string())?;
                let f = Arc::new(f);
                if maschere {
                    n = crate::ricerca::completa(&f, n, s)?;
                }
                if linee {
                    let modo = kroma_motore::automatico::raddrizzata(&n);
                    kroma_motore::automatico::raddrizza(&mut n, &f, modo);
                }
            }
            Ok(n)
        }),
        false,
    );
}
