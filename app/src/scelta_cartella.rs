//! The in-app folder picker (Android, where a native app has no system picker to call), and
//! the access request it starts with when Kroma cannot read the shared storage yet.

use crate::ui::MainWindow;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

thread_local! {
    /// The folder is for importing presets, not for the library.
    static PER_PRESET: Cell<bool> = const { Cell::new(false) };
    static CORRENTE: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) };
    static SOTTO: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// Opens the picker to import the presets of a folder.
pub fn apri_per_preset(app: &MainWindow) {
    mostra(app, true);
}

/// Opens the picker to add a folder to the library.
pub fn apri(app: &MainWindow) {
    mostra(app, false);
}

/// Opens the picker: the access explanation first if needed, else the photo folders. Asking
/// Android (Java) happens on a worker: repeated calls from the UI thread broke rendering.
fn mostra(app: &MainWindow, per_preset: bool) {
    PER_PRESET.set(per_preset);
    app.set_scelta_preset(per_preset);
    app.set_scelta_aperta(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let accesso = kroma_android::ha_accesso();
        let partenza = accesso.then(|| {
            let radice = kroma_android::radice();
            let dcim = radice.join(if per_preset { "Download" } else { "DCIM" });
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
                    mostra(&app, PER_PRESET.get());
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
                .filter(|e| {
                    if PER_PRESET.get() {
                        kroma_motore::importa::e_preset(&e.path())
                    } else {
                        crate::libreria::e_foto(&e.path())
                    }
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
    if PER_PRESET.get() {
        crate::preset_sviluppo::importa(app, vec![cartella]);
        return;
    }
    crate::libreria::aggiungi(app, cartella);
    app.window().request_redraw();
}
