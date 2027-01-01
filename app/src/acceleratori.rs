//! What the neural networks run on: told to the engine at the start, shown and chosen in the
//! settings.

use crate::ui::{MainWindow, ProvaRete, Reti, TipoAptico};
use kroma_motore::acceleratore::{self, Acceleratore, Dove, Esito, Scelta};
use slint::{ComponentHandle, Model, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The networks, as the interface counts them: those tiled in several sizes are one.
const NOMI: [(&str, i32); 10] = [
    ("soggetto", 0),
    ("persone", 1),
    ("tocco", 2),
    ("volto", 3),
    ("profondita", 4),
    ("oggetti", 5),
    ("cancella", 6),
    ("rumore256", 7),
    ("doppia256", 8),
    ("doppia192", 8),
];

thread_local! {
    /// Stops the download, while there is one.
    static SCARICO: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Where the libraries that come with the app may be.
fn librerie() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("KROMA_LIBRERIE") {
        v.extend(std::env::split_paths(&d));
    }
    if cfg!(not(target_os = "android"))
        && let Some(d) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        v.push(d.join("../lib/kroma"));
        v.push(d);
    }
    v
}

pub fn avvia(app: &MainWindow, config: Option<&Path>, scelta: &str) {
    #[cfg(target_os = "android")]
    let chip = kroma_android::chip();
    #[cfg(windows)]
    let chip = processore();
    #[cfg(not(any(target_os = "android", windows)))]
    let chip = String::new();
    if !chip.is_empty() {
        crate::registro::annota(&format!("chip: {chip}"));
    }
    acceleratore::prepara(Dove {
        librerie: librerie(),
        cartella: config.map(|c| c.join("reti")),
        chip,
    });
    let g = app.global::<Reti>();
    g.set_scelta(scelta.into());
    acceleratore::scegli(da(scelta));
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $corpo:expr) => {{
            let weak = app.as_weak();
            g.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $corpo;
                }
            });
        }};
    }
    collega!(on_aggiorna, |app| mostra(&app));
    collega!(on_scegli, |app, id| {
        app.global::<Reti>().set_scelta(id.clone());
        acceleratore::scegli(da(&id));
        app.invoke_impostazioni_cambiate();
        mostra(&app);
    });
    collega!(on_riprova, |app| {
        acceleratore::dimentica();
        mostra(&app);
    });
    collega!(on_scarica, |app| scarica(&app));
    collega!(on_togli, |app| {
        for a in Acceleratore::TUTTI {
            if acceleratore::scaricate(a) {
                acceleratore::togli(a);
            }
        }
        mostra(&app);
    });
    mostra(app);
}

/// The name of the processor of a computer that may have Qualcomm's NPU.
#[cfg(windows)]
fn processore() -> String {
    if cfg!(not(target_arch = "aarch64")) {
        return String::new();
    }
    windows_registry::LOCAL_MACHINE
        .open("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0")
        .and_then(|k| k.get_string("ProcessorNameString"))
        .unwrap_or_default()
}

/// What the settings keep, as the engine wants it.
fn da(id: &str) -> Scelta {
    match (id, Acceleratore::da(id)) {
        (_, Some(a)) => Scelta::Solo(a),
        ("cpu", None) => Scelta::Processore,
        _ => Scelta::Automatica,
    }
}

fn mostra(app: &MainWindow) {
    let g = app.global::<Reti>();
    let ci_sono: Vec<slint::SharedString> = Acceleratore::TUTTI
        .into_iter()
        .filter(|a| acceleratore::possibile(*a))
        .map(|a| a.id().into())
        .collect();
    if !g.get_ci_sono().iter().eq(ci_sono.iter().cloned()) {
        g.set_ci_sono(Rc::new(VecModel::from(ci_sono)).into());
    }
    let offerto = acceleratore::da_scaricare();
    g.set_offerto(offerto.map_or("", |(a, _)| a.id()).into());
    g.set_mb(offerto.map_or(0, |(_, n)| i32::try_from(n / 1_000_000).unwrap_or(i32::MAX)));
    g.set_scaricate(
        Acceleratore::TUTTI
            .into_iter()
            .find(|a| acceleratore::scaricate(*a))
            .map_or("", Acceleratore::id)
            .into(),
    );
    // Each network once: on what does it best, or on the last that did not.
    let scelta = da(&g.get_scelta());
    let mut righe: Vec<ProvaRete> = Vec::new();
    for (nome, quale) in NOMI {
        let mut riga: Option<ProvaRete> = None;
        for a in Acceleratore::TUTTI {
            if scelta == Scelta::Processore || matches!(scelta, Scelta::Solo(s) if s != a) {
                continue;
            }
            for (_, p) in acceleratore::prove(a)
                .into_iter()
                .filter(|(n, _)| n == nome)
            {
                let nuova = ProvaRete {
                    quale,
                    su: a.id().into(),
                    esito: match p.esito {
                        Esito::Buona => 0,
                        Esito::InProva => 1,
                        Esito::Lenta => 2,
                        Esito::Sbagliata => 3,
                        Esito::Errore => 4,
                        Esito::Caduta => 5,
                    },
                    ms: p.ms,
                    prima: p.prima,
                };
                if riga
                    .as_ref()
                    .is_none_or(|r| r.esito != 0 || (nuova.esito == 0 && nuova.ms < r.ms))
                {
                    riga = Some(nuova);
                }
            }
        }
        if let Some(r) = riga
            && !righe.iter().any(|v| v.quale == quale)
        {
            righe.push(r);
        }
    }
    if !g.get_prove().iter().eq(righe.iter().cloned()) {
        g.set_prove(Rc::new(VecModel::from(righe)).into());
    }
}

/// Downloads the libraries of the chip's maker, or stops doing it.
fn scarica(app: &MainWindow) {
    let g = app.global::<Reti>();
    if let Some(f) = SCARICO.take() {
        f.store(true, Ordering::Relaxed);
        return;
    }
    let Some((a, _)) = acceleratore::da_scaricare() else {
        return;
    };
    let ferma = Arc::new(AtomicBool::new(false));
    SCARICO.set(Some(ferma.clone()));
    g.set_fallito(false);
    g.set_quanto(0.0);
    let weak = app.as_weak();
    let filo = std::thread::Builder::new()
        .name("kroma-librerie".into())
        .spawn(move || {
            let mut detto = 0;
            let r = acceleratore::scarica(a, &ferma, &mut |q| {
                let ora = (q * 100.0) as i32;
                if ora != detto {
                    detto = ora;
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        let g = app.global::<Reti>();
                        // Not after the end.
                        if g.get_quanto() >= 0.0 {
                            g.set_quanto(q);
                        }
                    });
                }
            });
            let fermato = ferma.load(Ordering::Relaxed);
            if let Err(e) = &r
                && !fermato
            {
                avviso!("{}: {e}", a.id());
            }
            let _ = weak.upgrade_in_event_loop(move |app| {
                let g = app.global::<Reti>();
                g.set_quanto(-1.0);
                g.set_fallito(r.is_err() && !fermato);
                SCARICO.set(None);
                if r.is_ok() {
                    app.global::<crate::ui::Aptica>()
                        .invoke_vibra(TipoAptico::Conferma);
                }
                mostra(&app);
            });
        });
    if let Err(e) = filo {
        avviso!("{}: {e}", a.id());
        SCARICO.set(None);
        g.set_quanto(-1.0);
        g.set_fallito(true);
    }
}
