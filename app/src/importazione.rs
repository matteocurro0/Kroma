//! Photos brought in from a camera or a card: where from, where to, by day or together, with a
//! second copy; then the copying, which can be stopped, and the photos that came shown.

use crate::libreria;
use crate::ui::{Importazione, MainWindow, TipoAptico};
use kroma_motore::file::{Gruppo, Mossa};
use kroma_motore::scheda::{self, Importa, Ordine};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which folder is being chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quale {
    Da,
    A,
    Copia,
}

#[derive(Default)]
struct Stato {
    schede: Vec<(String, PathBuf)>,
    da: Option<PathBuf>,
    a: Option<PathBuf>,
    copia: Option<PathBuf>,
    foto: Vec<Gruppo>,
    ferma: Arc<AtomicBool>,
}

thread_local! {
    static STATO: RefCell<Stato> = RefCell::default();
    /// Grows with every search: the answer of an older one is dropped.
    static GIRO: Cell<u64> = const { Cell::new(0) };
}

pub fn avvia(app: &MainWindow) {
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Importazione>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_apri, |app| apri(&app));
    collega!(on_chiudi, |app| {
        STATO.with_borrow(|s| s.ferma.store(true, Ordering::Relaxed));
        app.global::<Importazione>().set_aperta(false);
    });
    collega!(on_scheda, |app, i| {
        let p = STATO.with_borrow(|s| {
            usize::try_from(i)
                .ok()
                .and_then(|i| Some(s.schede.get(i)?.1.clone()))
        });
        if let Some(p) = p {
            usa(&app, Quale::Da, p);
        }
    });
    collega!(on_scegli, |app, quale, titolo| scegli(
        &app,
        match quale {
            0 => Quale::Da,
            1 => Quale::A,
            _ => Quale::Copia,
        },
        &titolo
    ));
    collega!(on_senza_copia, |app| {
        STATO.with_borrow_mut(|s| s.copia = None);
        mostra(&app);
    });
    collega!(on_importa, |app| importa(&app));
}

fn nome(p: &Path) -> SharedString {
    p.file_name()
        .map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
        .into()
}

fn mostra(app: &MainWindow) {
    let g = app.global::<Importazione>();
    g.set_sulla_scheda(false);
    STATO.with_borrow(|s| {
        let testo = |p: &Option<PathBuf>| p.as_deref().map(nome).unwrap_or_default();
        g.set_schede(ModelRc::new(VecModel::from(
            s.schede
                .iter()
                .map(|(n, _)| n.as_str().into())
                .collect::<Vec<SharedString>>(),
        )));
        g.set_scheda_scelta(
            s.schede
                .iter()
                .position(|(_, p)| Some(p) == s.da.as_ref())
                .map_or(-1, |i| i as i32),
        );
        g.set_da(testo(&s.da));
        g.set_a(testo(&s.a));
        g.set_copia(testo(&s.copia));
        g.set_quante(s.foto.len() as i32);
    });
}

fn apri(app: &MainWindow) {
    let g = app.global::<Importazione>();
    if g.get_in_corso() {
        g.set_aperta(true);
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    let (cartelle, scelta) = libreria::cartelle();
    STATO.with_borrow_mut(|s| {
        // To the folder shown, until another is chosen.
        if s.a.as_ref().is_none_or(|a| !a.is_dir()) {
            s.a = cartelle.get(scelta).cloned();
        }
        s.da = None;
        s.foto.clear();
    });
    g.set_fatte(-1);
    g.set_cercando(true);
    g.set_aperta(true);
    mostra(app);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let schede = scheda::schede();
        let _ = weak.upgrade_in_event_loop(move |app| {
            let prima = schede.first().map(|(_, p)| p.clone());
            STATO.with_borrow_mut(|s| s.schede = schede);
            app.global::<Importazione>().set_cercando(false);
            mostra(&app);
            if let Some(p) = prima {
                usa(&app, Quale::Da, p);
            }
        });
    });
}

fn scegli(app: &MainWindow, quale: Quale, titolo: &str) {
    if crate::window::sceglitore_interno() {
        crate::scelta_cartella::apri_per(app, crate::scelta_cartella::Scopo::Importa(quale));
        return;
    }
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        crate::window::scegli_cartella_sistema(titolo, move |p| {
            if let Some(app) = weak.upgrade() {
                usa(&app, quale, p);
            }
        });
    }
    #[cfg(target_os = "android")]
    let _ = titolo;
}

/// `cartella` was chosen for `quale`.
pub fn usa(app: &MainWindow, quale: Quale, cartella: PathBuf) {
    STATO.with_borrow_mut(|s| match quale {
        Quale::Da => {
            s.da = Some(cartella.clone());
            s.foto.clear();
        }
        Quale::A => s.a = Some(cartella.clone()),
        Quale::Copia => s.copia = Some(cartella.clone()),
    });
    mostra(app);
    if quale != Quale::Da {
        return;
    }
    let giro = GIRO.get() + 1;
    GIRO.set(giro);
    app.global::<Importazione>().set_cercando(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let foto = scheda::elenca(&cartella, libreria::e_foto);
        let _ = weak.upgrade_in_event_loop(move |app| {
            if GIRO.get() == giro {
                STATO.with_borrow_mut(|s| s.foto = foto);
                app.global::<Importazione>().set_cercando(false);
                mostra(&app);
            }
        });
    });
}

fn importa(app: &MainWindow) {
    let g = app.global::<Importazione>();
    // The card stays as it is: nothing is written on it, not even a second copy.
    let sulla_scheda = STATO.with_borrow(|s| {
        s.da.as_ref().is_some_and(|da| {
            [&s.a, &s.copia]
                .into_iter()
                .flatten()
                .any(|p| p.starts_with(da))
        })
    });
    g.set_sulla_scheda(sulla_scheda);
    if sulla_scheda {
        crate::aptica::vibra(TipoAptico::Scatto);
        return;
    }
    let ordine = match g.get_ordine() {
        0 => Ordine::Insieme,
        1 => Ordine::Giorno,
        _ => Ordine::Anno,
    };
    let ferma = Arc::new(AtomicBool::new(false));
    let Some((foto, come)) = STATO.with_borrow_mut(|s| {
        s.ferma = ferma.clone();
        let come = Importa {
            a: s.a.clone()?,
            copia: s.copia.clone(),
            ordine,
        };
        (!s.foto.is_empty()).then(|| (s.foto.clone(), come))
    }) else {
        return;
    };
    if g.get_in_corso() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    g.set_fatte(0);
    g.set_in_corso(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let e = scheda::importa(&foto, &come, |n| {
            let _ = weak.upgrade_in_event_loop(move |app| {
                app.global::<Importazione>().set_fatte(n as i32);
            });
            !ferma.load(Ordering::Relaxed)
        });
        for (p, x) in &e.errori {
            avviso!("cannot import {}: {x}", p.display());
        }
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Importazione>();
            g.set_in_corso(false);
            g.set_arrivate(e.arrivate.len() as i32);
            g.set_gia(e.gia as i32);
            g.set_fallite(e.errori.len() as i32);
            g.set_perche(
                e.errori
                    .first()
                    .map(|(_, x)| x.as_str().into())
                    .unwrap_or_default(),
            );
            crate::aptica::vibra(TipoAptico::Conferma);
            if e.arrivate.is_empty() {
                return;
            }
            // The folder joins the library, and what came is shown.
            let mosse: Vec<Mossa> = e
                .arrivate
                .iter()
                .map(|p| Mossa {
                    da: p.clone(),
                    a: p.clone(),
                })
                .collect();
            if !libreria::cartelle().0.iter().any(|c| come.a.starts_with(c)) {
                libreria::aggiungi(&app, come.a.clone());
            }
            libreria::arrivate(&app, &mosse);
            libreria::mostra_trovate(&app, e.arrivate);
        });
    });
}
