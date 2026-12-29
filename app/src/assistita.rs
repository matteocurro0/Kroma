//! Assisted culling: looks at the photos of the grid on a few workers, tells which are alike,
//! blurred, with eyes shut or copies, and selects those asked for. What to do with them stays
//! with who looks at them.

use crate::libreria;
use crate::ui::{Assistita, MainWindow, TipoAptico};
use kroma_motore::scelta::{self, Esame, Verdetto};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

/// What was found in each photo, as its file was at that time.
type Viste = HashMap<(PathBuf, Option<SystemTime>), Esame>;

/// What was found of the photos already looked at, until their files change.
static VISTE: LazyLock<Mutex<Viste>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Stato {
    foto: Vec<PathBuf>,
    verdetto: Verdetto,
    /// Stops the workers.
    ferma: Arc<AtomicBool>,
}

thread_local! {
    static STATO: RefCell<Stato> = RefCell::default();
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Assistita>();
    let weak = app.as_weak();
    g.on_apri(move || {
        if let Some(app) = weak.upgrade() {
            apri(&app);
        }
    });
    let weak = app.as_weak();
    g.on_chiudi(move || {
        if let Some(app) = weak.upgrade() {
            chiudi(&app);
        }
    });
    let weak = app.as_weak();
    g.on_scegli(move |che| {
        if let Some(app) = weak.upgrade() {
            let foto = STATO.with_borrow(|s| {
                let v = &s.verdetto;
                let quali = match che {
                    0 => v.altre(),
                    1 => v.gruppi.iter().map(|g| g[0]).collect(),
                    2 => v.mosse.clone(),
                    3 => v.chiusi.clone(),
                    _ => v.doppie.clone(),
                };
                quali
                    .into_iter()
                    .map(|i| s.foto[i].clone())
                    .collect::<Vec<_>>()
            });
            chiudi(&app);
            crate::aptica::vibra(TipoAptico::Conferma);
            libreria::scegli_queste(&app, &foto);
        }
    });
}

fn chiudi(app: &MainWindow) {
    app.global::<Assistita>().set_aperta(false);
    STATO.with_borrow_mut(|s| {
        s.ferma.store(true, Ordering::Relaxed);
        *s = Stato::default();
    });
}

fn guarda(foto: &Path) -> Option<Esame> {
    let quando = std::fs::metadata(foto).and_then(|m| m.modified()).ok();
    let chiave = (foto.to_path_buf(), quando);
    if let Some(e) = VISTE.lock().ok()?.get(&chiave) {
        return Some(e.clone());
    }
    let e = scelta::esamina(foto)?;
    VISTE.lock().ok()?.insert(chiave, e.clone());
    Some(e)
}

/// Looks at the photos selected, when they are several, or at all those the grid shows.
fn apri(app: &MainWindow) {
    let scelte = libreria::scelte();
    let foto = if scelte.len() > 1 {
        scelte
    } else {
        libreria::percorsi(false)
    };
    // Virtual copies are the same shot on purpose, not one too many.
    let foto: Vec<_> = foto
        .into_iter()
        .filter(|p| !kroma_motore::copie::e_copia(p))
        .collect();
    if foto.is_empty() || !app.get_in_libreria() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    let g = app.global::<Assistita>();
    g.set_quante(foto.len() as i32);
    g.set_guardate(0);
    g.set_in_corso(true);
    g.set_aperta(true);
    let ferma = Arc::new(AtomicBool::new(false));
    STATO.with_borrow_mut(|s| {
        s.ferma.store(true, Ordering::Relaxed);
        *s = Stato {
            foto: foto.clone(),
            ferma: ferma.clone(),
            ..Stato::default()
        };
    });
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let prossima = AtomicUsize::new(0);
        let fatte = AtomicUsize::new(0);
        let esami: Vec<Mutex<Option<Esame>>> = foto.iter().map(|_| Mutex::default()).collect();
        // Half the cores: the grid stays quick, and a phone does not heat up.
        let quanti = std::thread::available_parallelism()
            .map_or(1, |n| n.get() / 2)
            .clamp(1, 4);
        std::thread::scope(|sc| {
            for _ in 0..quanti {
                sc.spawn(|| {
                    loop {
                        let i = prossima.fetch_add(1, Ordering::Relaxed);
                        if i >= foto.len() || ferma.load(Ordering::Relaxed) {
                            return;
                        }
                        let e = guarda(&foto[i]);
                        if let Ok(mut m) = esami[i].lock() {
                            *m = e;
                        }
                        let n = fatte.fetch_add(1, Ordering::Relaxed) + 1;
                        let f = ferma.clone();
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            let g = app.global::<Assistita>();
                            if !f.load(Ordering::Relaxed) && g.get_guardate() < n as i32 {
                                g.set_guardate(n as i32);
                            }
                        });
                    }
                });
            }
        });
        if ferma.load(Ordering::Relaxed) {
            return;
        }
        let esami: Vec<Option<Esame>> = esami
            .into_iter()
            .map(|m| m.into_inner().ok().flatten())
            .collect();
        let v = scelta::giudica(&esami);
        let _ = weak.upgrade_in_event_loop(move |app| {
            if ferma.load(Ordering::Relaxed) {
                return;
            }
            let g = app.global::<Assistita>();
            g.set_gruppi(v.gruppi.len() as i32);
            g.set_altre(v.altre().len() as i32);
            g.set_mosse(v.mosse.len() as i32);
            g.set_chiusi(v.chiusi.len() as i32);
            g.set_doppie(v.doppie.len() as i32);
            g.set_in_corso(false);
            crate::aptica::vibra(TipoAptico::Conferma);
            STATO.with_borrow_mut(|s| s.verdetto = v);
        });
    });
}
