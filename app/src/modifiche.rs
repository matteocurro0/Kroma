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
            cronologia: Cronologia::ripresa(file.cronologia.as_ref(), &file.impostazioni),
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
        crate::selezione::propaga(m.cronologia.attuale(), &s.impostazioni, &nota);
        m.cronologia.registra_con(&s.impostazioni, nota);
        m.file.impostazioni = s.impostazioni.clone();
        m.file.cronologia = m.cronologia.salvata();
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

/// What Kroma wrote in each photo's `.xmp` in this session.
static BASI: Mutex<BTreeMap<PathBuf, kroma_motore::segni::Marchi>> = Mutex::new(BTreeMap::new());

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
    let mut file = file.clone();
    if XMP.load(Ordering::Relaxed) {
        if let Err(e) = kroma_motore::segni::scrivi_xmp(&percorso.with_extension(""), &mut file) {
            avviso!("cannot write the .xmp of {}: {e}", percorso.display());
        }
        if let (Ok(mut b), Some(m)) = (BASI.lock(), &file.xmp) {
            b.insert(percorso.to_path_buf(), m.clone());
        }
    } else if let Some(m) = BASI.lock().ok().and_then(|b| b.get(percorso).cloned()) {
        // Written there earlier in this session: the copy in memory does not know.
        file.xmp = Some(m);
    }
    sidecar::scrivi(percorso, &file)?;
    scritti.insert(percorso.to_path_buf(), n);
    drop(scritti);
    crate::lontano::cambiata(percorso);
    Ok(())
}

/// Writes the edits of `foto` that came from another device, if those on the disk still have
/// the print `su` (`None`: there are none); whether it did. `xmp`: as Kroma reads them, with the
/// marks of the photo's `.xmp`.
pub fn scrivi_se(foto: &Path, su: Option<&str>, file: &Sidecar, xmp: bool) -> Result<bool, String> {
    let percorso = sidecar::percorso(foto);
    let n = prenota();
    let mut scritti = SCRITTI.lock().unwrap_or_else(PoisonError::into_inner);
    let ora = if xmp {
        kroma_motore::segni::leggi(foto)
    } else {
        sidecar::leggi(&percorso)
    }
    .map_err(|e| e.to_string())?;
    if ora.as_ref().map(kroma_rete::copia::impronta).as_deref() != su {
        return Ok(false);
    }
    let mut file = file.clone();
    // The marks last seen in the `.xmp` are this device's business.
    file.xmp = ora.and_then(|o| o.xmp);
    if XMP.load(Ordering::Relaxed) {
        if let Err(e) = kroma_motore::segni::scrivi_xmp(foto, &mut file) {
            avviso!("cannot write the .xmp of {}: {e}", percorso.display());
        }
        if let (Ok(mut b), Some(m)) = (BASI.lock(), &file.xmp) {
            b.insert(percorso.clone(), m.clone());
        }
    }
    sidecar::scrivi(&percorso, &file).map_err(|e| e.to_string())?;
    scritti.insert(percorso, n);
    Ok(true)
}

/// Changes the saved settings of a photo that is not open, on the calling (worker) thread. The
/// file as it is now.
pub fn modifica_file(
    foto: &Path,
    nota: &str,
    f: impl FnOnce(&mut kroma_motore::DevelopSettings) -> Result<(), String>,
) -> Result<Sidecar, String> {
    let percorso = sidecar::percorso(foto);
    let n = prenota();
    let mut file = sidecar::leggi(&percorso)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| Sidecar::nuovo(kroma_motore::DevelopSettings::default()));
    let mut c = Cronologia::ripresa(file.cronologia.as_ref(), &file.impostazioni);
    f(&mut file.impostazioni)?;
    c.registra_con(&file.impostazioni, nota.to_owned());
    file.cronologia = c.salvata();
    salva(&percorso, &file, n).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Writes the `.kroma` file on a worker thread; a failure is shown once per photo.
pub fn scrivi(app: &MainWindow, percorso: PathBuf, file: Sidecar) {
    let weak = app.as_weak();
    let n = prenota();
    IN_VOLO.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let esito = salva(&percorso, &file, n);
        IN_VOLO.fetch_sub(1, Ordering::SeqCst);
        if let Err(e) = esito {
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

/// Saves asked for and not finished.
static IN_VOLO: AtomicU64 = AtomicU64::new(0);

/// Whether a save asked for is not on the disk yet.
pub fn in_volo() -> bool {
    IN_VOLO.load(Ordering::SeqCst) > 0
}

/// Waits, on a worker, until every save asked for is on the disk (or takes far too long).
pub fn attendi() {
    let da = std::time::Instant::now();
    while IN_VOLO.load(Ordering::SeqCst) > 0 && da.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Writes many files on one worker thread, one after the other.
pub fn scrivi_molti(file: Vec<(PathBuf, Sidecar)>) {
    let file: Vec<_> = file.into_iter().map(|(p, f)| (prenota(), p, f)).collect();
    IN_VOLO.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        for (n, p, f) in file {
            if let Err(e) = salva(&p, &f, n) {
                avviso!("cannot save {}: {e}", p.display());
            }
        }
        IN_VOLO.fetch_sub(1, Ordering::SeqCst);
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
        let prima = m.cronologia.attuale().clone();
        let nuove = f(&mut m.cronologia)?;
        crate::selezione::propaga(&prima, &nuove, "");
        m.file.impostazioni = nuove.clone();
        m.file.cronologia = m.cronologia.salvata();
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

/// Takes the settings of `file`, written outside the develop view, for the open photo.
pub fn riprendi(app: &MainWindow, file: &Sidecar) {
    STATO.with_borrow_mut(|s| {
        s.impostazioni = file.impostazioni.clone();
        s.prova = None;
        if let Some(m) = s.modifiche.as_mut() {
            m.cronologia = Cronologia::ripresa(file.cronologia.as_ref(), &file.impostazioni);
            m.file = file.clone();
            m.cambiato = None;
        }
    });
    crate::pannello::aggiorna(app);
    crate::curva::disegna(app);
    crate::ritaglio::aggiorna(app);
    crate::tela::aggiorna(app);
    aggiorna_pulsanti(app);
    crate::profili::aggiorna(app);
    crate::storia::mostra(app);
    crate::conflitti::aperta(app);
    app.window().request_redraw();
}

/// Saves a pending change right away, on this thread (the window is closing).
pub fn salva_ora() {
    let da_scrivere = STATO.with_borrow_mut(|s| {
        let impostazioni = s.impostazioni.clone();
        let m = s.modifiche.as_mut()?;
        m.cambiato.take()?;
        let nota = std::mem::take(&mut m.nota);
        m.cronologia.registra_con(&impostazioni, nota);
        m.file.impostazioni = impostazioni;
        m.file.cronologia = m.cronologia.salvata();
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
