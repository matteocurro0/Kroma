//! Saved edits and their history. Every change marks the photo as changed; once the user has
//! stopped for a moment the change becomes one undo step and the photo's `.kroma` file is
//! rewritten (on a worker thread). Undo and redo move through the steps.

use crate::sviluppo::STATO;
use crate::ui::{ErroreApertura, MainWindow};
use kroma_motore::cronologia::Cronologia;
use kroma_motore::sidecar::{self, Sidecar};
use slint::ComponentHandle;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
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
    /// What made the pending change, when it was not a control.
    pub nota: String,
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
        let mut file = file.unwrap_or_else(|| Sidecar::nuovo(iniziali.clone()));
        // Rated, but never edited: it starts as any other.
        if file.impostazioni == kroma_motore::DevelopSettings::default() {
            file.impostazioni = iniziali.clone();
        }
        Self {
            percorso: sidecar::percorso(foto),
            cronologia: Cronologia::nuova(file.impostazioni.clone()),
            file,
            cambiato: None,
            nota: String::new(),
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

/// [`segna`], telling what made the change: a preset's name, or `@azzera`, `@incolla`.
pub fn segna_con(nota: &str) {
    segna();
    STATO.with_borrow_mut(|s| {
        if let Some(m) = s.modifiche.as_mut() {
            nota.clone_into(&mut m.nota);
        }
    });
}

/// Records the pending change as a step and saves, if the pause is over (or `subito`).
pub fn registra(app: &MainWindow, subito: bool) {
    let registrato = STATO.with_borrow_mut(|s| {
        let m = s.modifiche.as_mut()?;
        let quando = m.cambiato?;
        if !subito && quando.elapsed() < PAUSA {
            return None;
        }
        m.cambiato = None;
        let nota = std::mem::take(&mut m.nota);
        m.cronologia.registra_con(&s.impostazioni, nota);
        m.file.impostazioni = s.impostazioni.clone();
        Some((!m.sola_lettura).then(|| (m.percorso.clone(), m.file.clone())))
    });
    aggiorna_pulsanti(app);
    let Some(da_scrivere) = registrato else {
        return;
    };
    crate::profili::aggiorna(app);
    crate::storia::mostra(app);
    if let Some((percorso, file)) = da_scrivere {
        scrivi(app, percorso, file);
    }
}

/// The newest save written of each file. Held while writing, so saves go one at a time.
static SCRITTI: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());
static NUMERO: AtomicU64 = AtomicU64::new(1);

/// Whether the marks go in `.xmp` files too (a setting).
pub static XMP: AtomicBool = AtomicBool::new(false);

/// The number of a new save, in the order they are asked for (on the UI thread).
fn prenota() -> u64 {
    NUMERO.fetch_add(1, Ordering::Relaxed)
}

/// Writes save number `n`, unless a newer one of the same file was written already: on slow
/// storage saves overlap, and an old one must not end up on top.
fn salva(percorso: &Path, file: &Sidecar, n: u64) -> Result<(), sidecar::ErroreSidecar> {
    let mut scritti = SCRITTI.lock().unwrap_or_else(PoisonError::into_inner);
    if scritti.get(percorso).is_some_and(|u| *u > n) {
        return Ok(());
    }
    sidecar::scrivi(percorso, file)?;
    scritti.insert(percorso.to_path_buf(), n);
    if XMP.load(Ordering::Relaxed)
        && let Err(e) = kroma_motore::segni::scrivi_xmp(&percorso.with_extension(""), file)
    {
        avviso!("cannot write the .xmp of {}: {e}", percorso.display());
    }
    Ok(())
}

/// Changes the saved settings of a photo that is not open, on the calling (worker) thread. The
/// file as it is now.
pub fn modifica_file(
    foto: &Path,
    f: impl FnOnce(&mut kroma_motore::DevelopSettings) -> Result<(), String>,
) -> Result<Sidecar, String> {
    let percorso = sidecar::percorso(foto);
    let n = prenota();
    let mut file = sidecar::leggi(&percorso)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| Sidecar::nuovo(kroma_motore::DevelopSettings::default()));
    f(&mut file.impostazioni)?;
    salva(&percorso, &file, n).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Writes the `.kroma` file on a worker thread; a failure is shown once per photo.
pub fn scrivi(app: &MainWindow, percorso: PathBuf, file: Sidecar) {
    let weak = app.as_weak();
    let n = prenota();
    std::thread::spawn(move || {
        if let Err(e) = salva(&percorso, &file, n) {
            avviso!("cannot save {}: {e}", percorso.display());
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
    sposta(app, |c| {
        if indietro {
            c.annulla()
        } else {
            c.ripristina()
        }
        .cloned()
    });
}

/// Goes to step `i` of the history.
pub fn vai(app: &MainWindow, i: usize) {
    STATO.with_borrow_mut(|s| s.prova = None);
    sposta(app, |c| c.vai(i).cloned());
}

/// Moves through the history and shows where it lands.
fn sposta(
    app: &MainWindow,
    f: impl FnOnce(&mut Cronologia) -> Option<kroma_motore::DevelopSettings>,
) {
    registra(app, true);
    let mosso = STATO.with_borrow_mut(|s| {
        let m = s.modifiche.as_mut()?;
        let nuove = f(&mut m.cronologia)?;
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
    crate::tela::aggiorna(app);
    aggiorna_pulsanti(app);
    crate::profili::aggiorna(app);
    crate::storia::mostra(app);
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
        && let Err(e) = salva(&percorso, &file, prenota())
    {
        avviso!("cannot save {}: {e}", percorso.display());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_old_save_does_not_replace_a_newer_one() {
        let d = std::env::temp_dir().join(format!("kroma-ordine-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("dir");
        let p = d.join("a.kroma");
        let con = |ev: f64| {
            let mut i = kroma_motore::DevelopSettings::default();
            i.light.exposure = ev;
            Sidecar::nuovo(i)
        };
        let (vecchio, nuovo) = (prenota(), prenota());
        salva(&p, &con(2.0), nuovo).expect("save");
        salva(&p, &con(1.0), vecchio).expect("save");
        let letto = sidecar::leggi(&p).expect("read").expect("there");
        assert_eq!(letto.impostazioni.light.exposure, 2.0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
