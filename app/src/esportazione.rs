//! Exporting: the dialog's choices, presets (built-in and the user's own), and a queue that
//! develops and writes the photos one after another on a worker thread, reporting progress.

use crate::ui::{Esporto, MainWindow};
use kroma_motore::esporta::{Filigrana, Formato, Nitidezza, Opzioni, Spazio};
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
    let p = |nome: &str, opzioni| Preset {
        nome: nome.into(),
        opzioni,
    };
    vec![
        p(
            "Web",
            Opzioni {
                formato: Formato::Jpeg(85),
                lato: Some(2048),
                metadati: false,
                hdr: false,
                nitidezza: Nitidezza::Schermo,
                ..Opzioni::default()
            },
        ),
        p(
            "JPEG",
            Opzioni {
                formato: Formato::Jpeg(95),
                hdr: false,
                ..Opzioni::default()
            },
        ),
        p(
            "HDR",
            Opzioni {
                formato: Formato::Jpeg(92),
                spazio: Spazio::DisplayP3,
                ..Opzioni::default()
            },
        ),
        p(
            "TIFF 16",
            Opzioni {
                formato: Formato::Tiff16,
                spazio: Spazio::AdobeRgb,
                ..Opzioni::default()
            },
        ),
    ]
}

struct Stato {
    config: Option<PathBuf>,
    memoria: Memoria,
    /// The photos the open dialog will export.
    foto: Vec<PathBuf>,
    /// What the first of them says of itself, for the example of a name.
    esempio: Option<(PathBuf, kroma_motore::Metadati)>,
    /// The files the last export wrote.
    scritte: Vec<PathBuf>,
    /// Stops the running queue.
    ferma: Arc<AtomicBool>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
    /// The dialog was opened for the selection.
    static SELEZIONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
            esempio: None,
            scritte: Vec::new(),
            ferma: Arc::new(AtomicBool::new(false)),
        })
    });
    let weak = app.as_weak();
    app.global::<Esporto>().on_nome_cambiato(move || {
        if let Some(app) = weak.upgrade() {
            mostra_esempio(&app);
        }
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

/// The size choice after [`LATI`]: twice the photo's own.
const DOPPIA: i32 = 4;
/// Largest file choices in KB, in the dialog's order.
const LIMITI: &[Option<u32>] = &[None, Some(500), Some(1024), Some(3072), Some(10240)];

/// Puts `o` in the dialog.
fn mostra_opzioni(app: &MainWindow, o: &Opzioni) {
    let g = app.global::<Esporto>();
    let (formato, qualita) = match o.formato {
        Formato::Jpeg(q) => (0, q),
        Formato::Png => (1, 90),
        Formato::Tiff16 => (2, 90),
        Formato::Avif(q) => (3, q),
        Formato::Jxl(q) => (4, q),
        Formato::Webp => (5, 90),
        Formato::Psd => (6, 90),
        Formato::Dng => (7, 90),
    };
    let posto_di = |v: &[Option<u32>], x| v.iter().position(|l| *l == x).unwrap_or(0) as i32;
    g.set_formato(formato);
    g.set_qualita(f32::from(qualita));
    g.set_spazio(match o.spazio {
        Spazio::Srgb => 0,
        Spazio::DisplayP3 => 1,
        Spazio::AdobeRgb => 2,
    });
    g.set_lato(if o.doppia {
        DOPPIA
    } else {
        posto_di(LATI, o.lato)
    });
    g.set_limite(posto_di(LIMITI, o.limite_kb));
    g.set_hdr(o.hdr);
    g.set_nitidezza(match o.nitidezza {
        Nitidezza::No => 0,
        Nitidezza::Schermo => 1,
        Nitidezza::Opaca => 2,
        Nitidezza::Lucida => 3,
    });
    g.set_scontorna(o.scontorna);
    g.set_nome(o.nome.as_str().into());
    g.set_metadati(o.metadati);
    g.set_luogo(o.luogo);
    // A preset without an author keeps the one written.
    if !o.autore.is_empty() {
        g.set_autore(o.autore.as_str().into());
    }
    if !o.diritti.is_empty() {
        g.set_diritti(o.diritti.as_str().into());
    }
    match &o.filigrana {
        Some(f) => {
            g.set_filigrana(f.testo.as_str().into());
            g.set_posto(i32::from(f.posto));
            g.set_opacita((f.opacita * 100.0).round());
            g.set_misura((f.misura * 100.0).round());
        }
        None => g.set_filigrana(SharedString::new()),
    }
    mostra_esempio(app);
}

/// The dialog's choices.
fn opzioni(app: &MainWindow) -> Opzioni {
    let g = app.global::<Esporto>();
    let q = g.get_qualita().round().clamp(1.0, 100.0) as u8;
    let scelto =
        |v: &[Option<u32>], i: i32| v.get(usize::try_from(i).unwrap_or(0)).copied().flatten();
    Opzioni {
        formato: match g.get_formato() {
            1 => Formato::Png,
            2 => Formato::Tiff16,
            3 => Formato::Avif(q),
            4 => Formato::Jxl(q),
            5 => Formato::Webp,
            6 => Formato::Psd,
            7 => Formato::Dng,
            _ => Formato::Jpeg(q),
        },
        spazio: match g.get_spazio() {
            1 => Spazio::DisplayP3,
            2 => Spazio::AdobeRgb,
            _ => Spazio::Srgb,
        },
        lato: scelto(LATI, g.get_lato()),
        doppia: g.get_lato() == DOPPIA,
        metadati: g.get_metadati(),
        luogo: g.get_luogo(),
        hdr: g.get_hdr(),
        nitidezza: match g.get_nitidezza() {
            1 => Nitidezza::Schermo,
            2 => Nitidezza::Opaca,
            3 => Nitidezza::Lucida,
            _ => Nitidezza::No,
        },
        scontorna: g.get_scontorna() && g.get_porta_alfa(),
        limite_kb: scelto(LIMITI, g.get_limite()),
        nome: g.get_nome().trim().to_owned(),
        autore: g.get_autore().trim().to_owned(),
        diritti: g.get_diritti().trim().to_owned(),
        filigrana: Some(g.get_filigrana().trim().to_owned())
            .filter(|t| !t.is_empty())
            .map(|testo| Filigrana {
                testo,
                posto: g.get_posto().clamp(0, 4) as u8,
                opacita: g.get_opacita() / 100.0,
                misura: g.get_misura() / 100.0,
            }),
    }
}

/// Shows the name the first photo will have.
fn mostra_esempio(app: &MainWindow) {
    let g = app.global::<Esporto>();
    let o = opzioni(app);
    let nome = con(|s| {
        let p = s.foto.first()?;
        if s.esempio.as_ref().is_none_or(|(x, _)| x != p) {
            s.esempio = Some((p.clone(), kroma_motore::esporta::meta_di(p)));
        }
        let (_, m) = s.esempio.as_ref()?;
        Some(format!(
            "{}.{}",
            kroma_motore::esporta::nome_da(&o.nome, p, m, 1),
            o.estensione()
        ))
    })
    .flatten();
    g.set_esempio(nome.unwrap_or_default().into());
}

/// The folder exports go to by default: "Kroma export" beside the photos (desktop), or
/// Pictures/Kroma (Android). Beside the photos of another computer it would go to that one, or
/// away with the folder: then it is in the user's own.
pub fn cartella_predefinita(prima: Option<&PathBuf>) -> PathBuf {
    if cfg!(target_os = "android") {
        return kroma_android::radice().join("Pictures").join("Kroma");
    }
    if prima.is_some_and(|p| crate::lontano::collegata(p))
        && let Some(casa) = crate::dispositivi::casa()
    {
        return casa.join(kroma_rete::casa::ESPORTATE);
    }
    prima.and_then(|p| p.parent()).map_or_else(
        || PathBuf::from("."),
        |d| d.join(kroma_rete::casa::ESPORTATE),
    )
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
    // One in another device's folder goes away with it.
    let cartella = cartella.filter(|c| !crate::lontano::collegata(c));
    let cartella = cartella.unwrap_or_else(|| cartella_predefinita(foto.first()));
    app.set_esp_cartella(cartella.display().to_string().into());
    app.set_esp_quante(foto.len() as i32);
    mostra_hdr(app, &foto);
    app.set_esportazione_aperta(true);
}

/// Notes whether any of `foto` is developed in HDR.
fn mostra_hdr(app: &MainWindow, foto: &[PathBuf]) {
    let c_e = foto.iter().any(|p| {
        kroma_motore::segni::leggi(p)
            .ok()
            .flatten()
            .is_some_and(|s| s.impostazioni.hdr.enabled)
    });
    app.global::<Esporto>().set_c_e_hdr(c_e);
}

/// Changes which photos the open dialog will export (keeping its choices).
pub fn cambia_foto(app: &MainWindow, foto: Vec<PathBuf>) {
    app.set_esp_quante(foto.len() as i32);
    mostra_hdr(app, &foto);
    con(|s| s.foto = foto);
    mostra_esempio(app);
}

/// Opens the dialog for the photo being edited.
pub fn apri_aperta(app: &MainWindow) {
    let p = crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
    crate::modifiche::registra(app, true);
    apri(app, p.into_iter().collect());
}

/// Opens the dialog for the folder shown in the library (`solo_scelte`: only picked photos).
pub fn apri_cartella(app: &MainWindow, solo_scelte: bool) {
    SELEZIONE.set(false);
    apri(app, crate::libreria::da_esportare(solo_scelte, false));
}

/// Opens the dialog for the selected photos, even when it is one.
pub fn apri_selezione(app: &MainWindow) {
    SELEZIONE.set(true);
    app.set_esp_solo_scelte(false);
    apri(app, crate::libreria::da_esportare(false, true));
}

/// The dialog's switch: only the picked photos among those it was opened for.
pub fn solo_scelte(app: &MainWindow, v: bool) {
    cambia_foto(app, crate::libreria::da_esportare(v, SELEZIONE.get()));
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
        // Only a folder the user chose: the usual one follows the photos.
        s.memoria.cartella =
            Some(cartella.clone()).filter(|c| *c != cartella_predefinita(s.foto.first()));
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
    con(|s| s.scritte.clear());
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut scritte = Vec::new();
        let mut fatte = 0;
        // Made from the reduced photo here, the computer with the original being away.
        let mut piccole = 0;
        let mut errori = Vec::new();
        for (i, percorso) in foto.iter().enumerate() {
            if ferma.load(Ordering::SeqCst) {
                break;
            }
            let esito = (|| -> Result<(), String> {
                let segni = kroma_motore::segni::leggi(percorso).ok().flatten();
                let avanza = |parte: f32| {
                    let w = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(app) = w.upgrade() {
                            app.global::<Esporto>().set_parte(parte);
                        }
                    });
                    !ferma.load(Ordering::SeqCst)
                };
                let s = segni
                    .as_ref()
                    .map(|x| x.impostazioni.clone())
                    .unwrap_or_default();
                // The original is on the computer: it makes the file.
                if crate::lontano::collegata(percorso) {
                    let meta = kroma_motore::esporta::meta_di(&kroma_motore::copie::vero(percorso));
                    let nome = kroma_motore::esporta::nome_da(&o.nome, percorso, &meta, i + 1);
                    let dest = kroma_motore::esporta::nome_libero(&cartella, &nome, o.estensione());
                    std::fs::create_dir_all(&cartella).map_err(|e| e.to_string())?;
                    match crate::lontano::esporta(percorso, &s, &o, &dest, &avanza)? {
                        crate::lontano::Esportata::Li => {
                            scritte.push(dest);
                            return Ok(());
                        }
                        crate::lontano::Esportata::Assente => piccole += 1,
                        crate::lontano::Esportata::Qui => {}
                    }
                }
                // A DNG is made from the file: decoding it here is only for its data.
                let lato = if o.formato == Formato::Dng {
                    64
                } else {
                    usize::MAX
                };
                if o.formato != Formato::Dng {
                    kroma_motore::pulito::assicura(percorso, &s).map_err(|e| e.to_string())?;
                }
                let f = kroma_motore::carica_per(percorso, lato, &s).map_err(|e| e.to_string())?;
                if o.formato != Formato::Dng {
                    kroma_motore::cancella::assicura(&f, &s)?;
                    kroma_motore::cielo::assicura(&f, &s);
                }
                let nome = kroma_motore::esporta::nome_da(&o.nome, percorso, &f.meta, i + 1);
                let dest = kroma_motore::esporta::nome_libero(&cartella, &nome, o.estensione());
                kroma_motore::esporta::esporta_con(&f, &s, segni.as_ref(), &o, &dest, &avanza)?;
                scritte.push(dest);
                Ok(())
            })();
            match esito {
                Ok(()) => fatte += 1,
                Err(_) if ferma.load(Ordering::SeqCst) => {}
                Err(e) => {
                    avviso!("export of {} failed: {e}", percorso.display());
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
                    app.global::<Esporto>().set_parte(0.0);
                }
            });
        }
        let cartella_testo = cartella.display().to_string();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            con(|s| s.scritte = scritte);
            app.set_esp_in_corso(false);
            app.set_esp_riuscite(fatte);
            app.set_esp_fallite(errori.len() as i32);
            app.global::<Esporto>().set_piccole(piccole);
            app.set_esp_esito(cartella_testo.into());
        });
    });
}

/// Stops the queue after the photo being written.
pub fn ferma() {
    con(|s| s.ferma.store(true, Ordering::SeqCst));
}

/// Offers the files just written to the other apps (Android).
pub fn condividi() {
    let file = con(|s| s.scritte.clone()).unwrap_or_default();
    if file.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = kroma_android::condividi(&file, "Kroma") {
            avviso!("cannot share: {e}");
        }
    });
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
