//! Tells of a newer Kroma, for who wants to know.

use crate::ui::{MainWindow, Novita};
use kroma_motore::novita;
use slint::ComponentHandle;

/// Seconds between one question and the next.
const OGNI: u64 = 24 * 3600;

fn ora() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn avvia(app: &MainWindow, cerca: bool, chiesto: u64, vista: &str) {
    let g = app.global::<Novita>();
    g.set_cerca(cerca);
    g.set_vista(vista.into());
    CHIESTO.set(chiesto);
    let weak = app.as_weak();
    g.on_chiedi(move |subito| {
        if let Some(app) = weak.upgrade() {
            chiedi(&app, subito);
        }
    });
    g.on_scarica(|| apri(novita::PAGINA));
}

thread_local! {
    static CHIESTO: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// When GitHub was asked last.
pub fn chiesto() -> u64 {
    CHIESTO.get()
}

/// Asks, unless it did today already (`subito`: anyway, and says so when there is nothing new).
fn chiedi(app: &MainWindow, subito: bool) {
    let g = app.global::<Novita>();
    if g.get_chiede() || (!subito && (!g.get_cerca() || ora().abs_diff(CHIESTO.get()) < OGNI)) {
        return;
    }
    g.set_chiede(true);
    g.set_esito(0);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let r = novita::piu_nuova(env!("CARGO_PKG_VERSION"));
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Novita>();
            g.set_chiede(false);
            match r {
                Ok(v) => {
                    CHIESTO.set(ora());
                    g.set_esito(if v.is_some() { 2 } else { 1 });
                    g.set_versione(v.unwrap_or_default().into());
                    app.invoke_impostazioni_cambiate();
                }
                Err(e) => {
                    // Offline is no news: only who asked is told.
                    avviso!("updates: {e}");
                    g.set_esito(3);
                }
            }
        });
    });
}

/// Opens a page in the browser.
fn apri(url: &str) {
    #[cfg(target_os = "android")]
    if let Err(e) = kroma_android::apri_pagina(url) {
        avviso!("cannot open {url}: {e}");
    }
    #[cfg(not(target_os = "android"))]
    crate::window::apri_con_il_sistema(std::path::Path::new(url));
}
