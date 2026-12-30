//! The archive in the app: its index kept up to date in the background, the search, and the
//! card of the photo selected or open.

use crate::libreria::{self, Segno};
use crate::ui::{Archivio as Vista, MainWindow, ParolaDati};
use kroma_motore::archivio::Archivio;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The newest update of the index: older ones stop.
static GIRO: AtomicU64 = AtomicU64::new(0);

/// Keywords listed beside the folders.
const PAROLE: usize = 40;

/// Keywords suggested for a photo.
const IDEE: usize = 6;

thread_local! {
    /// The index as last made (`None` until it is read from the disk).
    static INDICE: RefCell<Option<Arc<Archivio>>> = const { RefCell::new(None) };
}

/// Connects the search and the keywords.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Vista>();
    // A search starts when the typing pauses.
    let attesa = Rc::new(slint::Timer::default());
    let weak = app.as_weak();
    g.on_cerca(move |t| {
        let weak = weak.clone();
        attesa.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(180),
            move || {
                if let Some(app) = weak.upgrade() {
                    cerca(&app, &t);
                }
            },
        );
    });
    let weak = app.as_weak();
    g.on_aggiungi_parole(move |t| {
        if let Some(app) = weak.upgrade()
            && !t.trim().is_empty()
        {
            libreria::segna(&app, Segno::Parole(t.to_string()));
        }
    });
    let weak = app.as_weak();
    g.on_togli_parola(move |i| {
        if let (Some(app), Ok(i)) = (weak.upgrade(), usize::try_from(i)) {
            libreria::segna(&app, Segno::TogliParola(i));
        }
    });
    let weak = app.as_weak();
    g.on_scrivi_titolo(move |t| {
        if let Some(app) = weak.upgrade() {
            libreria::segna(&app, Segno::Titolo(t.to_string()));
        }
    });
    let weak = app.as_weak();
    g.on_scrivi_didascalia(move |t| {
        if let Some(app) = weak.upgrade() {
            libreria::segna(&app, Segno::Didascalia(t.to_string()));
        }
    });
    let weak = app.as_weak();
    g.on_rifai(move || {
        if let Some(app) = weak.upgrade() {
            INDICE.set(Some(Arc::default()));
            aggiorna(&app);
        }
    });
}

/// Brings the index up to date on a worker, then shows it.
pub fn aggiorna(app: &MainWindow) {
    let giro = GIRO.fetch_add(1, Ordering::SeqCst) + 1;
    let (cartelle, _) = libreria::cartelle();
    let file = libreria::config().map(|d| d.join("archivio.json"));
    let vecchio = INDICE.with_borrow(Clone::clone);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let vecchio = vecchio.unwrap_or_else(|| {
            let letto = Arc::new(file.as_deref().map(Archivio::carica).unwrap_or_default());
            // What it knew last time answers meanwhile.
            let copia = letto.clone();
            let _ = weak.upgrade_in_event_loop(move |app| {
                if INDICE.with_borrow(Option::is_none) {
                    usa(&app, copia);
                }
            });
            letto
        });
        let avanti = |fatte: usize, tutte: usize| {
            if fatte.is_multiple_of(20) || fatte == tutte {
                let a = fatte as f32 / tutte.max(1) as f32;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if GIRO.load(Ordering::SeqCst) == giro {
                        app.global::<Vista>()
                            .set_avanzamento(if tutte == 0 { 1.0 } else { a });
                    }
                });
            }
            GIRO.load(Ordering::SeqCst) == giro
        };
        let Some(nuovo) = vecchio.aggiornato(&cartelle, &libreria::e_foto, &avanti) else {
            return;
        };
        if let Some(f) = &file
            && let Err(e) = nuovo.salva(f)
        {
            avviso!("cannot save the index: {e}");
        }
        let _ = weak.upgrade_in_event_loop(move |app| {
            if GIRO.load(Ordering::SeqCst) == giro {
                app.global::<Vista>().set_avanzamento(1.0);
                usa(&app, Arc::new(nuovo));
            }
        });
    });
}

/// Takes `indice` as the current one and shows what depends on it.
fn usa(app: &MainWindow, indice: Arc<Archivio>) {
    INDICE.set(Some(indice));
    mostra(app);
    let ricerca = app.global::<Vista>().get_ricerca();
    if app.get_in_libreria() && !ricerca.trim().is_empty() {
        cerca(app, &ricerca);
    }
    libreria::mostra_valutazione(app);
    libreria::indice_cambiato(app);
    crate::mappa::cambiata();
    crate::volti::guarda_nuove(app);
}

/// Every photo of the archive, the newest first.
pub fn foto() -> Vec<PathBuf> {
    INDICE.with_borrow(|i| i.as_ref().map_or_else(Vec::new, |i| i.foto()))
}

/// What the index knows of `foto`.
pub fn scheda(foto: &Path) -> Option<kroma_motore::archivio::Scheda> {
    INDICE.with_borrow(|i| i.as_ref()?.scheda(foto).cloned())
}

/// Makes the search written in the field again.
pub fn ripeti(app: &MainWindow) {
    let ricerca = app.global::<Vista>().get_ricerca();
    cerca(app, &ricerca);
}

/// The index's own data: how many photos, and the keywords used.
fn mostra(app: &MainWindow) {
    let g = app.global::<Vista>();
    INDICE.with_borrow(|i| {
        let Some(i) = i else { return };
        g.set_quante(i32::try_from(i.quante()).unwrap_or(i32::MAX));
        let parole: Vec<ParolaDati> = i
            .parole()
            .into_iter()
            .take(PAROLE)
            .map(|(nome, n)| ParolaDati {
                nome: nome.into(),
                quante: i32::try_from(n).unwrap_or(i32::MAX),
            })
            .collect();
        g.set_parole_usate(ModelRc::new(VecModel::from(parole)));
    });
}

/// Shows the photos that match `testo`; nothing to look for goes back to the folder.
fn cerca(app: &MainWindow, testo: &str) {
    if testo.trim().is_empty() {
        if app.get_cartella_scelta() < 0 {
            libreria::scegli(app, libreria::cartelle().1);
        }
        return;
    }
    let trovate = INDICE.with_borrow(|i| i.as_ref().map(|i| i.cerca(testo)));
    let mut trovate = trovate.unwrap_or_default();
    // By who is in them, too.
    for p in crate::volti::cerca(testo) {
        if !trovate.contains(&p) {
            trovate.push(p);
        }
    }
    libreria::mostra_trovate(app, trovate);
}

/// The photos of these `.kroma` files have new keywords.
pub fn segna(app: &MainWindow, file: &[(PathBuf, kroma_motore::sidecar::Sidecar)]) {
    INDICE.with_borrow_mut(|i| {
        if let Some(i) = i {
            let i = Arc::make_mut(i);
            for (kroma, f) in file {
                i.segna(&kroma.with_extension(""), &f.parole);
                if !f.titolo.is_empty() || !f.didascalia.is_empty() {
                    i.scrivi_testo(
                        &kroma.with_extension(""),
                        &format!("{} {}", f.titolo, f.didascalia),
                    );
                }
            }
        }
    });
    mostra(app);
}

/// The photos of `posti` were put somewhere.
pub fn messe(posti: &[(PathBuf, [f64; 2])]) {
    INDICE.with_borrow_mut(|i| {
        if let Some(i) = i {
            let i = Arc::make_mut(i);
            for (f, q) in posti {
                i.metti(f, *q);
            }
        }
    });
}

/// The capture time of `foto` was moved by `di` seconds.
pub fn date_spostate(app: &MainWindow, foto: &[PathBuf], di: i64) {
    INDICE.with_borrow_mut(|i| {
        if let Some(i) = i {
            let i = Arc::make_mut(i);
            for f in foto {
                i.sposta_data(f, di);
            }
        }
    });
    libreria::indice_cambiato(app);
}

/// Shows the title and caption saved in `file`.
pub fn mostra_testi(app: &MainWindow, file: Option<&kroma_motore::sidecar::Sidecar>) {
    let g = app.global::<Vista>();
    let (t, d) = file.map_or(("", ""), |f| (f.titolo.as_str(), f.didascalia.as_str()));
    g.set_titolo(t.into());
    g.set_didascalia(d.into());
}

/// Shows the card of `foto`, with its keywords.
pub fn mostra_scheda(app: &MainWindow, foto: Option<&Path>, parole: &[(String, bool)]) {
    let g = app.global::<Vista>();
    let (nomi, tutte): (Vec<SharedString>, Vec<bool>) =
        parole.iter().map(|(p, t)| (p.into(), *t)).unzip();
    g.set_parole(ModelRc::new(VecModel::from(nomi)));
    g.set_parole_di_tutte(ModelRc::new(VecModel::from(tutte)));
    g.set_c_e(foto.is_some());
    let ha: Vec<String> = parole.iter().map(|(p, _)| p.clone()).collect();
    let idee: Vec<SharedString> = INDICE
        .with_borrow(|i| Some(i.as_ref()?.suggerite(foto?, &ha, IDEE)))
        .unwrap_or_default()
        .iter()
        .map(SharedString::from)
        .collect();
    g.set_suggerite(ModelRc::new(VecModel::from(idee)));
    let sep = crate::pannello::separatore(app);
    let s = INDICE.with_borrow(|i| {
        foto.and_then(|f| i.as_ref()?.scheda(f).cloned())
            .unwrap_or_default()
    });
    let mut scatto = Vec::new();
    if s.tempo > 0.0 {
        scatto.push(if s.tempo < 0.3 {
            format!("1/{:.0} s", 1.0 / s.tempo)
        } else {
            format!("{} s", (s.tempo * 10.0).round() / 10.0)
        });
    }
    if s.diaframma > 0.0 {
        scatto.push(format!("f/{}", (s.diaframma * 10.0).round() / 10.0));
    }
    if s.iso > 0 {
        scatto.push(format!("ISO {}", s.iso));
    }
    if s.focale > 0.0 {
        scatto.push(format!("{} mm", s.focale.round()));
    }
    g.set_fotocamera(s.fotocamera.into());
    g.set_obiettivo(s.obiettivo.into());
    g.set_scatto(scatto.join("  ").replace('.', &sep).into());
    g.set_quando(s.quando.into());
    g.set_luogo(s.luogo.map(crate::mappa::nome).unwrap_or_default().into());
}
