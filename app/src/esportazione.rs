//! Exporting: the dialog's choices, presets (built-in and the user's own), and a queue that
//! develops and writes the photos one after another on a worker thread, reporting progress.

use crate::ui::MainWindow;
use kroma_motore::esporta::{Formato, Opzioni, Spazio};
use kroma_motore::sidecar;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Long-edge choices, in the dialog's order (0 = full size).
const LATI: &[Option<u32>] = &[None, Some(4096), Some(2048), Some(1080)];

/// A named set of export options.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub nome: String,
    pub opzioni: Opzioni,
}

/// What is remembered between sessions: the user's presets, the last options and folder.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memoria {
    preset: Vec<Preset>,
    ultime: Option<Opzioni>,
    cartella: Option<PathBuf>,
}

/// The built-in presets.
fn predefiniti() -> Vec<Preset> {
    vec![
        Preset {
            nome: "Web".into(),
            opzioni: Opzioni {
                formato: Formato::Jpeg(85),
                spazio: Spazio::Srgb,
                lato: Some(2048),
                metadati: false,
            },
        },
        Preset {
            nome: "JPEG".into(),
            opzioni: Opzioni {
                formato: Formato::Jpeg(95),
                spazio: Spazio::Srgb,
                lato: None,
                metadati: true,
            },
        },
        Preset {
            nome: "TIFF 16".into(),
            opzioni: Opzioni {
                formato: Formato::Tiff16,
                spazio: Spazio::AdobeRgb,
                lato: None,
                metadati: true,
            },
        },
    ]
}

struct Stato {
    config: Option<PathBuf>,
    memoria: Memoria,
    /// The photos the open dialog will export.
    foto: Vec<PathBuf>,
    /// Stops the running queue.
    ferma: Arc<AtomicBool>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
}

fn con<R>(f: impl FnOnce(&mut Stato) -> R) -> Option<R> {
    STATO.with_borrow_mut(|s| s.as_mut().map(f))
}

fn salva(s: &Stato) {
    let Some(d) = &s.config else { return };
    let _ = std::fs::create_dir_all(d);
    if let Ok(t) = serde_json::to_string_pretty(&s.memoria) {
        let _ = std::fs::write(d.join("esportazione.json"), t);
    }
}

/// Reads the saved presets and options.
pub fn avvia(app: &MainWindow, config: Option<PathBuf>) {
    let memoria: Memoria = config
        .as_ref()
        .and_then(|d| std::fs::read_to_string(d.join("esportazione.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    STATO.with_borrow_mut(|s| {
        *s = Some(Stato {
            config,
            memoria,
            foto: Vec::new(),
            ferma: Arc::new(AtomicBool::new(false)),
        })
    });
    mostra_preset(app);
}

fn tutti_i_preset() -> Vec<Preset> {
    let mut v = predefiniti();
    v.extend(con(|s| s.memoria.preset.clone()).unwrap_or_default());
    v
}

fn mostra_preset(app: &MainWindow) {
    let nomi: Vec<SharedString> = tutti_i_preset()
        .iter()
        .map(|p| p.nome.as_str().into())
        .collect();
    app.set_esp_preset(ModelRc::new(VecModel::from(nomi)));
}

/// Puts `o` in the dialog.
fn mostra_opzioni(app: &MainWindow, o: &Opzioni) {
    let (formato, qualita) = match o.formato {
        Formato::Jpeg(q) => (0, i32::from(q)),
        Formato::Png => (1, 90),
        Formato::Tiff16 => (2, 90),
    };
    app.set_esp_formato(formato);
    app.set_esp_qualita(qualita as f32);
    app.set_esp_spazio(match o.spazio {
        Spazio::Srgb => 0,
        Spazio::DisplayP3 => 1,
        Spazio::AdobeRgb => 2,
    });
    app.set_esp_lato(LATI.iter().position(|l| *l == o.lato).unwrap_or(0) as i32);
    app.set_esp_metadati(o.metadati);
}

/// The dialog's choices.
fn opzioni(app: &MainWindow) -> Opzioni {
    Opzioni {
        formato: match app.get_esp_formato() {
            1 => Formato::Png,
            2 => Formato::Tiff16,
            _ => Formato::Jpeg(app.get_esp_qualita().round().clamp(1.0, 100.0) as u8),
        },
        spazio: match app.get_esp_spazio() {
            1 => Spazio::DisplayP3,
            2 => Spazio::AdobeRgb,
            _ => Spazio::Srgb,
        },
        lato: LATI
            .get(usize::try_from(app.get_esp_lato()).unwrap_or(0))
            .copied()
            .flatten(),
        metadati: app.get_esp_metadati(),
    }
}

/// The folder exports go to by default: "Kroma export" beside the photos (desktop), or
/// Pictures/Kroma (Android).
fn cartella_predefinita(prima: Option<&PathBuf>) -> PathBuf {
    if cfg!(target_os = "android") {
        return kroma_android::radice().join("Pictures").join("Kroma");
    }
    prima
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), |d| d.join("Kroma export"))
}

/// Opens the dialog for `foto`.
pub fn apri(app: &MainWindow, foto: Vec<PathBuf>) {
    if foto.is_empty() {
        return;
    }
    let (ultime, cartella) = con(|s| {
        s.foto = foto.clone();
        (s.memoria.ultime.clone(), s.memoria.cartella.clone())
    })
    .unwrap_or((None, None));
    let o = ultime.unwrap_or_else(|| predefiniti()[0].opzioni.clone());
    mostra_opzioni(app, &o);
    let cartella = cartella.unwrap_or_else(|| cartella_predefinita(foto.first()));
    app.set_esp_cartella(cartella.display().to_string().into());
    app.set_esp_quante(foto.len() as i32);
    app.set_esportazione_aperta(true);
}

/// Changes which photos the open dialog will export (keeping its choices).
pub fn cambia_foto(app: &MainWindow, foto: Vec<PathBuf>) {
    app.set_esp_quante(foto.len() as i32);
    con(|s| s.foto = foto);
}

/// Opens the dialog for the photo being edited.
pub fn apri_aperta(app: &MainWindow) {
    let p = crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
    crate::modifiche::registra(app, true);
    apri(app, p.into_iter().collect());
}

/// Opens the dialog for the folder shown in the library (`solo_scelte`: only picked photos).
pub fn apri_cartella(app: &MainWindow, solo_scelte: bool) {
    let foto = crate::libreria::percorsi(solo_scelte);
    apri(app, foto);
}

/// Preset chip `i`.
pub fn preset(app: &MainWindow, i: i32) {
    if let Some(p) = tutti_i_preset().get(usize::try_from(i).unwrap_or(0)) {
        mostra_opzioni(app, &p.opzioni);
    }
}

/// Saves the dialog's choices as a preset called `nome`.
pub fn salva_preset(app: &MainWindow, nome: &str) {
    let nome = nome.trim();
    if nome.is_empty() {
        return;
    }
    let o = opzioni(app);
    con(|s| {
        s.memoria.preset.retain(|p| p.nome != nome);
        s.memoria.preset.push(Preset {
            nome: nome.into(),
            opzioni: o,
        });
        salva(s);
    });
    mostra_preset(app);
}

/// Picks another destination folder (desktop: the system dialog).
pub fn scegli_cartella(app: &MainWindow) {
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        std::thread::spawn(move || {
            if let Some(c) = rfd::FileDialog::new().pick_folder() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        app.set_esp_cartella(c.display().to_string().into());
                    }
                });
            }
        });
    }
    #[cfg(target_os = "android")]
    let _ = app;
}

/// Starts the queue with the dialog's choices.
pub fn avvia_coda(app: &MainWindow) {
    let o = opzioni(app);
    let cartella = PathBuf::from(app.get_esp_cartella().as_str());
    let Some((foto, ferma)) = con(|s| {
        s.memoria.ultime = Some(o.clone());
        s.memoria.cartella = Some(cartella.clone());
        salva(s);
        s.ferma.store(false, Ordering::SeqCst);
        (std::mem::take(&mut s.foto), s.ferma.clone())
    }) else {
        return;
    };
    app.set_esportazione_aperta(false);
    let totale = foto.len() as i32;
    app.set_esp_totale(totale);
    app.set_esp_fatte(0);
    app.set_esp_in_corso(true);
    app.set_esp_esito(SharedString::new());
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut fatte = 0;
        let mut errori = Vec::new();
        for (i, percorso) in foto.iter().enumerate() {
            if ferma.load(Ordering::SeqCst) {
                break;
            }
            let esito = (|| -> Result<(), String> {
                let f = kroma_motore::carica(percorso, usize::MAX).map_err(|e| e.to_string())?;
                let s = sidecar::leggi(&sidecar::percorso(percorso))
                    .ok()
                    .flatten()
                    .map_or_else(|| f.impostazioni_iniziali(), |x| x.impostazioni);
                let dest = kroma_motore::esporta::nome_libero(&cartella, percorso, o.estensione());
                kroma_motore::esporta::esporta(&f, &s, &o, &dest).map(|_| ())
            })();
            match esito {
                Ok(()) => fatte += 1,
                Err(e) => {
                    eprintln!("kroma: export of {} failed: {e}", percorso.display());
                    errori.push(
                        percorso
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    );
                }
            }
            let (w, n) = (weak.clone(), i as i32 + 1);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = w.upgrade() {
                    app.set_esp_fatte(n);
                }
            });
        }
        let cartella_testo = cartella.display().to_string();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            app.set_esp_in_corso(false);
            app.set_esp_riuscite(fatte);
            app.set_esp_fallite(errori.len() as i32);
            app.set_esp_esito(cartella_testo.into());
        });
    });
}

/// Stops the queue after the photo being written.
pub fn ferma() {
    con(|s| s.ferma.store(true, Ordering::SeqCst));
}

/// Opens the export folder in the system's file manager (desktop).
pub fn mostra_cartella(app: &MainWindow) {
    let c = app.get_esp_esito().to_string();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(&c).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(&c).spawn();
    let _ = c;
}
