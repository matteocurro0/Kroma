//! Prints and contact sheets: the photos selected laid out on paper, shown as they will be, and
//! written as a PDF that the system then opens to print.

use crate::ui::{MainWindow, Stampa, TipoAptico};
use kroma_motore::miniature::{di, rapida, sviluppata};
use kroma_motore::stampa::{self, Pagina};
use slint::{ComponentHandle, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

/// The long side of the photos in the page shown.
const PICCOLA: u32 = 420;

/// The newest page to show, and the newest writing: older ones stop.
static GIRO: AtomicU64 = AtomicU64::new(0);
static SCRITTURA: AtomicU64 = AtomicU64::new(0);

/// The photos already made small for the page shown.
static PICCOLE: LazyLock<Mutex<HashMap<PathBuf, Option<kroma_motore::Rgba8>>>> =
    LazyLock::new(Mutex::default);

thread_local! {
    static FOTO: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Stampa>();
    let carte: Vec<slint::SharedString> = stampa::CARTE.iter().map(|c| c.0.into()).collect();
    g.set_carte(ModelRc::new(VecModel::from(carte)));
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
    g.on_cambia(move || {
        if let Some(app) = weak.upgrade() {
            mostra(&app);
        }
    });
    let weak = app.as_weak();
    g.on_scrivi(move || {
        if let Some(app) = weak.upgrade() {
            scrivi(&app);
        }
    });
}

fn apri(app: &MainWindow) {
    let foto: Vec<PathBuf> = crate::libreria::da_trattare(app)
        .into_iter()
        .map(|g| g.foto)
        .collect();
    if foto.is_empty() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    let g = app.global::<Stampa>();
    // One photo is a print, many are a contact sheet.
    let (c, r) = match foto.len() {
        1 => (1, 1),
        2 => (1, 2),
        3..=4 => (2, 2),
        5..=6 => (2, 3),
        _ => (4, 5),
    };
    g.set_colonne(c);
    g.set_righe(r);
    g.set_nomi(foto.len() > 6);
    g.set_colonne_base(c);
    g.set_righe_base(r);
    g.set_nomi_base(foto.len() > 6);
    g.set_pagina(0);
    g.set_fatte(-1);
    g.set_errore(Default::default());
    FOTO.set(foto);
    g.set_aperta(true);
    mostra(app);
}

fn chiudi(app: &MainWindow) {
    GIRO.fetch_add(1, Ordering::SeqCst);
    SCRITTURA.fetch_add(1, Ordering::SeqCst);
    let g = app.global::<Stampa>();
    g.set_aperta(false);
    g.set_fatte(-1);
    g.set_foglio(Default::default());
    PICCOLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

/// The page as the dialog asks for it.
fn pagina(app: &MainWindow) -> Pagina {
    let g = app.global::<Stampa>();
    let n = |v: i32| usize::try_from(v).unwrap_or(1).max(1);
    Pagina {
        carta: usize::try_from(g.get_carta()).unwrap_or(0),
        orizzontale: g.get_orizzontale(),
        colonne: n(g.get_colonne()),
        righe: n(g.get_righe()),
        margine: f64::from(g.get_margine()),
        nomi: g.get_nomi(),
        riempi: g.get_riempi(),
    }
}

/// `p` as it is edited, its long side at most `lato`.
fn sviluppa(p: &Path, lato: u32) -> Option<kroma_motore::Rgba8> {
    let bytes = kroma_motore::copie::byte(p).ok()?;
    let s = kroma_motore::segni::leggi(p)
        .ok()
        .flatten()
        .map(|f| f.impostazioni)
        .filter(|s| *s != kroma_motore::DevelopSettings::default());
    // The computer has more of the photo than this device.
    if let Some(i) = crate::lontano::sviluppata(p, &s.clone().unwrap_or_default(), lato) {
        return Some(i);
    }
    match s {
        // The camera's own picture is enough while it is large enough.
        None => rapida(&bytes, lato)
            .filter(|i| i.width.max(i.height) as f64 > f64::from(lato) * 0.6)
            .or_else(|| sviluppata(bytes, &Default::default(), lato).ok()),
        Some(s) => di(p, bytes, &s, lato).ok(),
    }
}

/// Shows the page chosen, on a worker.
fn mostra(app: &MainWindow) {
    let giro = GIRO.fetch_add(1, Ordering::SeqCst) + 1;
    let g = app.global::<Stampa>();
    let p = pagina(app);
    let foto = FOTO.with_borrow(Clone::clone);
    let pagine = p.pagine(foto.len());
    g.set_quante(foto.len() as i32);
    g.set_pagine(pagine as i32);
    let quale = usize::try_from(g.get_pagina())
        .unwrap_or(0)
        .min(pagine.max(1) - 1);
    g.set_pagina(quale as i32);
    let (w, h) = p.misure();
    g.set_forma((w / h) as f32);
    let di_pagina: Vec<PathBuf> = foto
        .iter()
        .skip(quale * p.per_pagina())
        .take(p.per_pagina())
        .cloned()
        .collect();
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut celle = Vec::with_capacity(di_pagina.len());
        for f in di_pagina {
            if GIRO.load(Ordering::SeqCst) != giro {
                return;
            }
            let gia = PICCOLE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&f)
                .cloned();
            let img = gia.unwrap_or_else(|| {
                let i = sviluppa(&f, PICCOLA);
                PICCOLE
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(f.clone(), i.clone());
                i
            });
            let nome = f
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            celle.push((img, nome));
        }
        let (w, h) = p.misure();
        let foglio = stampa::disegna(&p, &celle, 900.0 / w.max(h) * 25.4);
        let img = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            foglio.data.as_flattened(),
            foglio.width as u32,
            foglio.height as u32,
        );
        let _ = weak.upgrade_in_event_loop(move |app| {
            if GIRO.load(Ordering::SeqCst) == giro {
                app.global::<Stampa>()
                    .set_foglio(slint::Image::from_rgba8(img));
            }
        });
    });
}

/// Writes the PDF beside the exports, then lets the system open it.
fn scrivi(app: &MainWindow) {
    let g = app.global::<Stampa>();
    let p = pagina(app);
    let foto = FOTO.with_borrow(Clone::clone);
    let giro = SCRITTURA.fetch_add(1, Ordering::SeqCst) + 1;
    g.set_fatte(0);
    g.set_errore(Default::default());
    let cartella = crate::esportazione::cartella_predefinita(foto.first());
    let nome = g.get_nome_file().to_string();
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let avanti = |n: usize| {
            let _ = weak.upgrade_in_event_loop(move |app| {
                if SCRITTURA.load(Ordering::SeqCst) == giro {
                    app.global::<Stampa>().set_fatte(n as i32);
                }
            });
            SCRITTURA.load(Ordering::SeqCst) == giro
        };
        let esito = stampa::pdf(&p, &foto, &|f, lato| sviluppa(f, lato), &avanti).and_then(|b| {
            let Some(b) = b else { return Ok(None) };
            std::fs::create_dir_all(&cartella).map_err(|e| e.to_string())?;
            let file = kroma_motore::esporta::nome_libero(&cartella, &nome, "pdf");
            std::fs::write(&file, b).map_err(|e| e.to_string())?;
            Ok(Some(file))
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            if SCRITTURA.load(Ordering::SeqCst) != giro {
                return;
            }
            let g = app.global::<Stampa>();
            match esito {
                Ok(Some(file)) => {
                    crate::aptica::vibra(TipoAptico::Conferma);
                    g.set_fatte(i32::MAX);
                    g.set_scritto(file.display().to_string().into());
                    #[cfg(not(target_os = "android"))]
                    crate::window::apri_con_il_sistema(&file);
                }
                Ok(None) => {}
                Err(e) => {
                    avviso!("cannot write the PDF: {e}");
                    g.set_fatte(-1);
                    g.set_errore(e.into());
                }
            }
        });
    });
}
