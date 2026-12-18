//! Saved edits and their history. Every change marks the photo as changed; once the user has
//! stopped for a moment the change becomes one undo step and the photo's `.kroma` file is
//! rewritten (on a worker thread). Undo and redo move through the steps.

use crate::sviluppo::STATO;
use crate::ui::{ErroreApertura, MainWindow};
use kroma_motore::cronologia::Cronologia;
use kroma_motore::sidecar::{self, Sidecar};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long the user must pause before a change becomes a step and is saved.
const PAUSA: Duration = Duration::from_millis(600);

/// The open photo's saved state (UI thread, inside [`crate::sviluppo::Stato`]).
pub struct Modifiche {
    pub percorso: PathBuf,
    pub file: Sidecar,
    pub cronologia: Cronologia,
    /// When the settings last changed without being recorded yet.
    pub cambiato: Option<Instant>,
    /// Saving already failed once for this photo (warn only once).
    pub avvisato: bool,
    /// The existing `.kroma` file could not be read (damaged, or from a newer Kroma): never
    /// overwrite it.
    pub sola_lettura: bool,
}

impl Modifiche {
    /// The state of a photo just opened: its `.kroma` file if it had one.
    #[must_use]
    pub fn nuove(
        foto: &std::path::Path,
        file: Option<Sidecar>,
        iniziali: &kroma_motore::DevelopSettings,
    ) -> Self {
        let file = file.unwrap_or_else(|| Sidecar::nuovo(iniziali.clone()));
        Self {
            percorso: sidecar::percorso(foto),
            cronologia: Cronologia::nuova(file.impostazioni.clone()),
            file,
            cambiato: None,
            avvisato: false,
            sola_lettura: false,
        }
    }
}

/// The settings changed (a dial, a curve point, a reset): record them after the pause.
pub fn segna() {
    STATO.with_borrow_mut(|s| {
        if let Some(m) = s.modifiche.as_mut() {
            m.cambiato = Some(Instant::now());
        }
    });
}

/// Records the pending change as a step and saves, if the pause is over (or `subito`).
pub fn registra(app: &MainWindow, subito: bool) {
    let da_scrivere = STATO.with_borrow_mut(|s| {
        let impostazioni = s.impostazioni.clone();
        let m = s.modifiche.as_mut()?;
        let quando = m.cambiato?;
        if !subito && quando.elapsed() < PAUSA {
            return None;
        }
        m.cambiato = None;
        m.cronologia.registra(&impostazioni);
        m.file.impostazioni = impostazioni;
        (!m.sola_lettura).then(|| (m.percorso.clone(), m.file.clone()))
    });
    aggiorna_pulsanti(app);
    if let Some((percorso, file)) = da_scrivere {
        scrivi(app, percorso, file);
    }
}

/// Writes the `.kroma` file on a worker thread; a failure is shown once per photo.
pub fn scrivi(app: &MainWindow, percorso: PathBuf, file: Sidecar) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        if let Err(e) = sidecar::scrivi(&percorso, &file) {
            eprintln!("kroma: cannot save {}: {e}", percorso.display());
            let testo = format!("{}: {e}", percorso.display());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(app) = weak.upgrade() else { return };
                let primo = STATO.with_borrow_mut(|s| {
                    s.modifiche
                        .as_mut()
                        .is_some_and(|m| !std::mem::replace(&mut m.avvisato, true))
                });
                if primo {
                    app.set_errore_dettaglio(testo.into());
                    app.set_errore(ErroreApertura::Salvataggio);
                }
            });
        }
    });
}

/// Undo (`indietro`) or redo one step.
pub fn passo(app: &MainWindow, indietro: bool) {
    registra(app, true);
    let mosso = STATO.with_borrow_mut(|s| {
        let m = s.modifiche.as_mut()?;
        let nuove = if indietro {
            m.cronologia.annulla()
        } else {
            m.cronologia.ripristina()
        }?
        .clone();
        m.file.impostazioni = nuove.clone();
        let file = (m.percorso.clone(), m.file.clone());
        s.impostazioni = nuove;
        Some((file, m.sola_lettura))
    });
    let Some(((percorso, file), sola_lettura)) = mosso else {
        return;
    };
    crate::aptica::vibra(crate::ui::TipoAptico::Scatto);
    crate::pannello::aggiorna(app);
    crate::curva::disegna(app);
    crate::ritaglio::aggiorna(app);
    aggiorna_pulsanti(app);
    if !sola_lettura {
        scrivi(app, percorso, file);
    }
    app.window().request_redraw();
}

/// Saves a pending change right away, on this thread (the window is closing).
pub fn salva_ora() {
    let da_scrivere = STATO.with_borrow_mut(|s| {
        let impostazioni = s.impostazioni.clone();
        let m = s.modifiche.as_mut()?;
        m.cambiato.take()?;
        m.file.impostazioni = impostazioni;
        (!m.sola_lettura).then(|| (m.percorso.clone(), m.file.clone()))
    });
    if let Some((percorso, file)) = da_scrivere
        && let Err(e) = sidecar::scrivi(&percorso, &file)
    {
        eprintln!("kroma: cannot save {}: {e}", percorso.display());
    }
}

/// Enables the undo and redo buttons as the history allows.
pub fn aggiorna_pulsanti(app: &MainWindow) {
    let (a, r) = STATO.with_borrow(|s| {
        s.modifiche.as_ref().map_or((false, false), |m| {
            // A pending change can always be undone (it becomes a step first).
            (
                m.cronologia.puo_annullare() || m.cambiato.is_some(),
                m.cronologia.puo_ripristinare() && m.cambiato.is_none(),
            )
        })
    });
    app.set_puo_annullare(a);
    app.set_puo_ripristinare(r);
}
