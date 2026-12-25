//! Soft proofing in the app: what is simulated, the printers' profiles the user brought, and the
//! colours that do not fit.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Prova as Globale, TipoAptico};
use kroma_motore::prova::{self, Prova};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Where the copies of the user's profiles are kept.
static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    /// The papers listed, after the spaces.
    static CARTE: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// The spaces before the papers in the list.
const SPAZI: usize = 3;

pub fn avvia(app: &MainWindow, config: Option<&Path>) {
    if let Some(c) = config {
        let _ = CARTELLA.set(c.join("carte"));
    }
    elenca(app);
    let g = app.global::<Globale>();
    let weak = app.as_weak();
    g.on_cambiata(move || {
        if let Some(app) = weak.upgrade() {
            cambia(&app);
        }
    });
    let weak = app.as_weak();
    g.on_togli(move |i| {
        if let Some(app) = weak.upgrade() {
            togli(&app, i);
        }
    });
    let weak = app.as_weak();
    g.on_importa(move |titolo| {
        let Some(app) = weak.upgrade() else { return };
        if crate::window::sceglitore_interno() {
            crate::scelta_cartella::apri_per(&app, crate::scelta_cartella::Scopo::Carte);
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            let (weak, titolo) = (app.as_weak(), titolo.to_string());
            std::thread::spawn(move || {
                let scelti = rfd::FileDialog::new()
                    .set_title(&titolo)
                    .add_filter(titolo, &["icc", "icm", "ICC", "ICM"])
                    .pick_files();
                if let Some(p) = scelti {
                    let _ = weak.upgrade_in_event_loop(move |app| importa(&app, p));
                }
            });
        }
        #[cfg(target_os = "android")]
        let _ = titolo;
    });
}

fn elenca(app: &MainWindow) {
    let mut carte: Vec<PathBuf> = CARTELLA
        .get()
        .and_then(|c| std::fs::read_dir(c).ok())
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| prova::e_carta(p))
                .collect()
        })
        .unwrap_or_default();
    carte.sort();
    let nomi: Vec<SharedString> = carte
        .iter()
        .map(|p| {
            p.file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into()
        })
        .collect();
    CARTE.set(carte);
    app.global::<Globale>()
        .set_carte(ModelRc::new(VecModel::from(nomi)));
}

/// Copies the profiles in `percorsi` and lists them; the first one that came is shown.
pub fn importa(app: &MainWindow, percorsi: Vec<PathBuf>) {
    let Some(cartella) = CARTELLA.get() else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let (quante, errori) = prova::importa(&percorsi, cartella);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let prima = CARTE.with_borrow(Vec::clone);
            elenca(&app);
            let g = app.global::<Globale>();
            g.set_errore(match errori.first() {
                Some((nome, perche)) => format!("{nome}: {perche}").into(),
                None if quante == 0 => "0".into(),
                None => SharedString::default(),
            });
            let nuova =
                CARTE.with_borrow(|c| c.iter().position(|p| quante > 0 && !prima.contains(p)));
            if let Some(i) = nuova {
                g.set_scelta((SPAZI + i) as i32);
                cambia(&app);
            }
        });
    });
}

fn togli(app: &MainWindow, i: i32) {
    let p = usize::try_from(i)
        .ok()
        .and_then(|i| CARTE.with_borrow(|c| c.get(i).cloned()));
    // Only ever our own copy.
    if let Some(p) = p
        && let Err(e) = std::fs::remove_file(&p)
    {
        avviso!("cannot remove {}: {e}", p.display());
    }
    app.global::<Globale>().set_scelta(0);
    elenca(app);
    cambia(app);
}

/// Shows the photo as the interface asks now.
pub fn cambia(app: &MainWindow) {
    let g = app.global::<Globale>();
    let scelta = usize::try_from(g.get_scelta()).unwrap_or(0);
    let mut p = g.get_attiva().then(|| Prova {
        carta: 0,
        spazio: scelta.min(SPAZI - 1) as u8,
        fuori: g.get_fuori(),
        schermo: g.get_schermo(),
    });
    if let Some(p) = &mut p
        && scelta >= SPAZI
        && let Some(file) = CARTE.with_borrow(|c| c.get(scelta - SPAZI).cloned())
    {
        match prova::carta(&file, g.get_bianco(), g.get_relativo()) {
            Ok((id, _)) => p.carta = id,
            Err(e) => {
                g.set_errore(e.into());
                g.set_scelta(0);
                p.spazio = 0;
            }
        }
    }
    let cambiata = STATO.with_borrow_mut(|s| {
        let c = s.sopra.prova != p;
        s.sopra.prova = p;
        c
    });
    if cambiata {
        crate::aptica::vibra(TipoAptico::Tocco);
        app.window().request_redraw();
    }
}
