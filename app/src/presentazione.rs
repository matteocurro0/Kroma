//! The slideshow: the photos selected, or all those in the grid, one after the other over the
//! whole screen, as they are edited.

use crate::libreria;
use crate::ui::{MainWindow, Presentazione, TipoAptico};
use kroma_motore::miniature::{di, rapida, sviluppata};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// The long edge a photo is opened at.
const LATO: u32 = if cfg!(target_os = "android") {
    2200
} else {
    3000
};

type Pronta = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Default)]
struct Stato {
    foto: Vec<PathBuf>,
    /// The one shown, and the next one made ready ahead.
    ora: usize,
    pronta: Option<(usize, Pronta)>,
    /// The one being waited for: shown as soon as it is ready.
    attesa: Option<usize>,
    /// Being made on a worker.
    in_corso: Option<usize>,
    giro: u64,
    /// The window was full screen before.
    era_piena: bool,
}

thread_local! {
    static STATO: RefCell<Stato> = RefCell::default();
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Presentazione>();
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
    g.on_vai(move |passo| {
        if let Some(app) = weak.upgrade() {
            vai(&app, passo);
        }
    });
}

fn apri(app: &MainWindow) {
    let scelte: Vec<PathBuf> = libreria::da_trattare(app)
        .into_iter()
        .map(|g| g.foto)
        .collect();
    // One photo alone is no slideshow: from it on, through all the others.
    let (foto, ora) = if scelte.len() > 1 {
        (scelte, 0)
    } else {
        let tutte = libreria::in_griglia();
        let ora = scelte
            .first()
            .and_then(|p| tutte.iter().position(|q| q == p))
            .unwrap_or(0);
        (tutte, ora)
    };
    if foto.is_empty() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    let g = app.global::<Presentazione>();
    g.set_quante(foto.len() as i32);
    g.set_ora(ora as i32);
    g.set_pausa(false);
    g.set_pronta(false);
    let era_piena = app.window().is_fullscreen();
    STATO.with_borrow_mut(|s| {
        *s = Stato {
            foto,
            ora,
            attesa: Some(ora),
            giro: s.giro + 1,
            era_piena,
            ..Stato::default()
        };
    });
    g.set_aperta(true);
    if !cfg!(target_os = "android") {
        app.window().set_fullscreen(true);
    }
    prepara(app, ora);
}

fn chiudi(app: &MainWindow) {
    let g = app.global::<Presentazione>();
    g.set_aperta(false);
    g.set_prima(Default::default());
    g.set_seconda(Default::default());
    let era_piena = STATO.with_borrow_mut(|s| {
        let era = s.era_piena;
        *s = Stato {
            giro: s.giro + 1,
            ..Stato::default()
        };
        era
    });
    if !cfg!(target_os = "android") && !era_piena {
        app.window().set_fullscreen(false);
    }
}

/// The photo `passo` places away, round and round.
fn vai(app: &MainWindow, passo: i32) {
    let Some(i) = STATO.with_borrow_mut(|s| {
        // Still waiting for one: a timer does not run ahead of the disk.
        if s.foto.is_empty() || (s.attesa.is_some() && passo == 1) {
            return None;
        }
        let n = s.foto.len() as i64;
        let i = (s.attesa.unwrap_or(s.ora) as i64 + i64::from(passo)).rem_euclid(n) as usize;
        s.attesa = Some(i);
        Some(i)
    }) else {
        return;
    };
    match STATO.with_borrow_mut(|s| s.pronta.take_if(|(j, _)| *j == i)) {
        Some((_, img)) => mostra(app, i, img),
        None => prepara(app, i),
    }
}

/// Shows photo `i`, over the one before it, and makes the next one ready.
fn mostra(app: &MainWindow, i: usize, img: Pronta) {
    let quante = STATO.with_borrow_mut(|s| {
        s.ora = i;
        s.attesa = None;
        s.foto.len()
    });
    let g = app.global::<Presentazione>();
    let img = slint::Image::from_rgba8(img);
    if g.get_turno() {
        g.set_prima(img);
    } else {
        g.set_seconda(img);
    }
    g.set_turno(!g.get_turno());
    g.set_ora(i as i32);
    g.set_pronta(true);
    if quante > 1 {
        prepara(app, (i + 1) % quante);
    }
}

/// `p` as it was left, its long side at most `lato`, ready for the screen.
pub fn fai(p: &Path, lato: u32) -> Option<Pronta> {
    let bytes = kroma_motore::copie::byte(p).ok()?;
    let s = kroma_motore::segni::leggi(p)
        .ok()
        .flatten()
        .map(|f| f.impostazioni)
        .filter(|s| *s != kroma_motore::DevelopSettings::default());
    let lui = crate::lontano::sviluppata(p, &s.clone().unwrap_or_default(), lato);
    let mut img = match (lui, s) {
        // The computer has more of the photo than this device.
        (Some(i), _) => i,
        (None, None) => {
            rapida(&bytes, lato).or_else(|| sviluppata(bytes, &Default::default(), lato).ok())?
        }
        (None, Some(s)) => di(p, bytes, &s, lato).ok()?,
    };
    kroma_motore::schermo::adatta(&mut img);
    Some(SharedPixelBuffer::clone_from_slice(
        img.data.as_flattened(),
        img.width as u32,
        img.height as u32,
    ))
}

fn prepara(app: &MainWindow, i: usize) {
    let Some((p, giro)) = STATO.with_borrow_mut(|s| {
        if s.in_corso.is_some() {
            return None;
        }
        s.in_corso = Some(i);
        Some((s.foto.get(i)?.clone(), s.giro))
    }) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let img = fai(&p, LATO);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let attesa = STATO.with_borrow_mut(|s| {
                if s.giro != giro {
                    return None;
                }
                s.in_corso = None;
                Some(s.attesa)
            });
            let Some(attesa) = attesa else { return };
            match (attesa, img) {
                (Some(j), Some(img)) if j == i => mostra(&app, i, img),
                // Cannot be opened: on to the next, unless it was the only one.
                (Some(j), None) if j == i => {
                    let salta = STATO.with_borrow_mut(|s| {
                        s.attesa = None;
                        s.ora = i;
                        s.foto.remove(i);
                        !s.foto.is_empty()
                    });
                    if salta {
                        let n = STATO.with_borrow(|s| s.foto.len());
                        app.global::<Presentazione>().set_quante(n as i32);
                        STATO.with_borrow_mut(|s| s.attesa = Some(i % n));
                        prepara(&app, i % n);
                    } else {
                        chiudi(&app);
                    }
                }
                // Another one is wanted by now.
                (Some(j), _) => prepara(&app, j),
                (None, Some(img)) => {
                    STATO.with_borrow_mut(|s| s.pronta = Some((i, img)));
                }
                (None, None) => {}
            }
        });
    });
}
