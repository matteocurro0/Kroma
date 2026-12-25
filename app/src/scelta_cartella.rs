//! The in-app folder picker (Android, where a native app has no system picker to call), and
//! the access request it starts with when Kroma cannot read the shared storage yet.

use crate::ui::MainWindow;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// What the folder is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scopo {
    /// Added to the library.
    Libreria,
    /// Its presets are imported.
    Preset,
    /// Its camera profiles and LUTs are imported.
    Profili,
    /// The profiles of printers in it.
    Carte,
    /// The photos chosen move there.
    Sposta,
    /// The photos chosen are copied there.
    Copia,
    /// One of the folders of an import.
    Importa(crate::importazione::Quale),
}

thread_local! {
    static SCOPO: Cell<Scopo> = const { Cell::new(Scopo::Libreria) };
    static CORRENTE: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) };
    static SOTTO: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// Opens the picker for `scopo`.
pub fn apri_per(app: &MainWindow, scopo: Scopo) {
    mostra(app, scopo);
}

/// Opens the picker to add a folder to the library.
pub fn apri(app: &MainWindow) {
    mostra(app, Scopo::Libreria);
}

/// Opens the picker: the access explanation first if needed, else the photo folders. Asking
/// Android (Java) happens on a worker: repeated calls from the UI thread broke rendering.
fn mostra(app: &MainWindow, scopo: Scopo) {
    SCOPO.set(scopo);
    app.set_scelta_preset(matches!(
        scopo,
        Scopo::Preset | Scopo::Profili | Scopo::Carte
    ));
    app.set_scelta_verso(match scopo {
        Scopo::Sposta => 1,
        Scopo::Copia => 2,
        Scopo::Importa(_) => 3,
        _ => 0,
    });
    app.set_scelta_aperta(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let accesso = kroma_android::ha_accesso();
        let partenza = accesso.then(|| {
            let radice = kroma_android::radice();
            let dcim = radice.join(
                if matches!(scopo, Scopo::Preset | Scopo::Profili | Scopo::Carte) {
                    "Download"
                } else {
                    "DCIM"
                },
            );
            if dcim.is_dir() { dcim } else { radice }
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            app.set_scelta_accesso(accesso);
            if let Some(p) = partenza {
                vai(&app, p);
            }
        });
    });
}

/// While the access page is shown, checks whether the user granted it (on return from the
/// system settings). The check calls into Java: it runs on a worker, never the UI thread.
pub fn controlla(app: &MainWindow) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static IN_CORSO: AtomicBool = AtomicBool::new(false);
    if !app.get_scelta_aperta() || app.get_scelta_accesso() || IN_CORSO.swap(true, Ordering::SeqCst)
    {
        return;
    }
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let accesso = kroma_android::ha_accesso();
        IN_CORSO.store(false, Ordering::SeqCst);
        if accesso {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = weak.upgrade()
                    && app.get_scelta_aperta()
                {
                    mostra(&app, SCOPO.get());
                }
            });
        }
    });
}

/// Shows `cartella`: its subfolders (hidden ones left out) and how many photos it holds.
pub fn vai(app: &MainWindow, cartella: PathBuf) {
    let mut sotto: Vec<PathBuf> = std::fs::read_dir(&cartella)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && !p
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                })
                .collect()
        })
        .unwrap_or_default();
    sotto.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    let foto = std::fs::read_dir(&cartella)
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| match SCOPO.get() {
                    Scopo::Libreria | Scopo::Sposta | Scopo::Copia | Scopo::Importa(_) => {
                        crate::libreria::e_foto(&e.path())
                    }
                    Scopo::Preset => kroma_motore::importa::e_preset(&e.path()),
                    Scopo::Carte => kroma_motore::prova::e_carta(&e.path()),
                    Scopo::Profili => kroma_motore::miei_profili::e_profilo(&e.path()),
                })
                .count()
        })
        .unwrap_or(0);
    let nomi: Vec<SharedString> = sotto
        .iter()
        .map(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into()
        })
        .collect();
    app.set_scelta_percorso(cartella.display().to_string().into());
    app.set_scelta_sottocartelle(ModelRc::new(VecModel::from(nomi)));
    app.set_scelta_foto(foto as i32);
    CORRENTE.with_borrow_mut(|c| *c = cartella);
    SOTTO.with_borrow_mut(|s| *s = sotto);
}

/// Into subfolder `i`.
pub fn entra(app: &MainWindow, i: usize) {
    if let Some(p) = SOTTO.with_borrow(|s| s.get(i).cloned()) {
        vai(app, p);
    }
}

/// Up one level.
pub fn su(app: &MainWindow) {
    if let Some(p) = CORRENTE.with_borrow(|c| c.parent().map(PathBuf::from)) {
        vai(app, p);
    }
}

/// Adds the folder shown to the library.
pub fn usa(app: &MainWindow) {
    let cartella = CORRENTE.with_borrow(Clone::clone);
    app.set_scelta_aperta(false);
    match SCOPO.get() {
        Scopo::Libreria => crate::libreria::aggiungi(app, cartella),
        Scopo::Preset => crate::preset_sviluppo::importa(app, vec![cartella]),
        Scopo::Carte => crate::prova::importa(app, vec![cartella]),
        Scopo::Profili => crate::profili::importa(app, vec![cartella]),
        Scopo::Sposta => crate::gestione::verso(app, true, cartella),
        Scopo::Copia => crate::gestione::verso(app, false, cartella),
        Scopo::Importa(q) => crate::importazione::usa(app, q, cartella),
    }
    app.window().request_redraw();
}
