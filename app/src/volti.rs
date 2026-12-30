//! The people in the photos: looks for faces when the user asked to once, and shows who was
//! found. Names, groups and faces stay beside the settings.

use crate::libreria;
use crate::ui::{MainWindow, PersonaDati, TipoAptico, Volti as Globale};
use kroma_motore::volti::{self, Occhio, Volti};
use slint::{ComponentHandle, Model, ModelRc, Timer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// A face as shown, in pixels.
const LATO: usize = 264;
/// How many shown at once at most: past them, the name is what one looks for.
const MASSIMO: usize = 400;

struct Stato {
    config: PathBuf,
    volti: Volti,
    modello: Rc<VecModel<PersonaDati>>,
    ritratti: HashMap<(PathBuf, [u32; 4]), slint::Image>,
    chiesti: HashSet<(PathBuf, [u32; 4])>,
    /// Stops what is under way.
    ferma: Option<Arc<AtomicBool>>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
    static DA_SALVARE: Cell<bool> = const { Cell::new(false) };
}

fn con<R>(f: impl FnOnce(&mut Stato) -> R) -> Option<R> {
    STATO.with_borrow_mut(|s| s.as_mut().map(f))
}

pub fn avvia(app: &MainWindow, config: Option<PathBuf>) {
    let Some(config) = config else { return };
    let g = app.global::<Globale>();
    let modello = Rc::new(VecModel::default());
    g.set_persone(ModelRc::from(modello.clone()));
    g.set_pronti(volti::pronti(&config));
    STATO.set(Some(Stato {
        volti: Volti::carica(&config.join("volti.json")),
        config,
        modello,
        ritratti: HashMap::new(),
        chiesti: HashSet::new(),
        ferma: None,
    }));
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
    collega!(on_avvia, |app| {
        let ferma = con(|s| s.ferma.take()).flatten();
        if let Some(f) = ferma {
            f.store(true, Ordering::Relaxed);
            let g = app.global::<Globale>();
            g.set_scarico(-1.0);
            g.set_cerca(false);
        } else if app.global::<Globale>().get_pronti() {
            guarda(&app);
        } else {
            scarica(&app);
        }
    });
    collega!(on_cambiata_scelta, |app| {
        crate::aptica::vibra(TipoAptico::Tocco);
        mostra(&app);
    });
    collega!(on_nomina, |app, chi, nome| {
        con(|s| s.volti.nomina(chi as u32, &nome));
        cambiato(&app);
    });
    collega!(on_nascondi, |app, chi| {
        let si = !app.global::<Globale>().get_nascoste();
        con(|s| s.volti.nascondi(chi as u32, si));
        cambiato(&app);
    });
    collega!(on_apri, |app, chi| apri(&app, chi));
    collega!(on_non_e, |app| {
        let g = app.global::<Globale>();
        let chi = g.get_mostrata();
        let foto = libreria::scelte();
        con(|s| s.volti.non_e(chi as u32, &foto));
        crate::aptica::vibra(TipoAptico::Conferma);
        cambiato(&app);
        apri(&app, chi);
    });
    collega!(on_dimentica, |app| {
        con(|s| {
            if let Some(f) = s.ferma.take() {
                f.store(true, Ordering::Relaxed);
            }
            let _ = std::fs::remove_file(s.config.join("volti.json"));
            let _ = std::fs::remove_dir_all(s.config.join("volti"));
            s.volti = Volti::carica(&s.config.join("volti.json"));
            s.ritratti.clear();
            s.chiesti.clear();
        });
        let g = app.global::<Globale>();
        g.set_pronti(false);
        g.set_cerca(false);
        g.set_scarico(-1.0);
        g.set_nascoste(false);
        mostra(&app);
    });
    mostra(app);
}

/// Something the user said changed: shown now, saved once they stop.
fn cambiato(app: &MainWindow) {
    mostra(app);
    if !DA_SALVARE.replace(true) {
        Timer::single_shot(Duration::from_millis(700), salva);
    }
}

fn salva() {
    DA_SALVARE.set(false);
    if let Some((v, p)) = con(|s| (s.volti.clone(), s.config.join("volti.json"))) {
        std::thread::spawn(move || {
            // One at a time, in order.
            static UNO: Mutex<()> = Mutex::new(());
            let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
            if let Err(e) = v.salva(&p) {
                avviso!("cannot save the faces: {e}");
            }
        });
    }
}

/// The photos of those whose name holds `testo`.
pub fn cerca(testo: &str) -> Vec<PathBuf> {
    con(|s| s.volti.cerca(testo)).unwrap_or_default()
}

/// The photos of `chi` in the grid.
fn apri(app: &MainWindow, chi: i32) {
    let foto = con(|s| s.volti.foto_di(chi as u32)).unwrap_or_default();
    app.global::<Globale>().set_aperta(false);
    libreria::mostra_trovate(app, foto);
    app.global::<Globale>().set_mostrata(chi);
}

/// The grid shows something else than a person's photos.
pub fn altro(app: &MainWindow) {
    app.global::<Globale>().set_mostrata(-1);
}

fn chiave(v: &(PathBuf, [f32; 4])) -> (PathBuf, [u32; 4]) {
    (v.0.clone(), v.1.map(f32::to_bits))
}

/// Everyone, with the faces made so far; the others are made.
fn mostra(app: &MainWindow) {
    let g = app.global::<Globale>();
    let (almeno, nascoste) = (if g.get_anche_soli() { 1 } else { 2 }, g.get_nascoste());
    let mancano = con(|s| {
        let v = s.volti.mostra(almeno, nascoste);
        let mut mancano = Vec::new();
        let righe: Vec<PersonaDati> = v
            .into_iter()
            .take(MASSIMO)
            .map(|m| {
                let k = chiave(&m.volto);
                let immagine = s.ritratti.get(&k).cloned();
                if immagine.is_none() && s.chiesti.insert(k) {
                    mancano.push(m.volto);
                }
                PersonaDati {
                    chi: m.chi as i32,
                    nome: m.nome.into(),
                    quante: m.foto as i32,
                    pronta: immagine.is_some(),
                    immagine: immagine.unwrap_or_default(),
                }
            })
            .collect();
        // Only what changed: a name being written stays under the fingers.
        if s.modello.row_count() == righe.len() {
            for (i, r) in righe.into_iter().enumerate() {
                if s.modello.row_data(i).as_ref() != Some(&r) {
                    s.modello.set_row_data(i, r);
                }
            }
        } else {
            s.modello.set_vec(righe);
        }
        mancano
    })
    .unwrap_or_default();
    if mancano.is_empty() {
        return;
    }
    let weak = app.as_weak();
    std::thread::spawn(move || {
        for v in mancano {
            let Some(img) = volti::ritratto(&v.0, v.1, LATO) else {
                continue;
            };
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                img.data.as_flattened(),
                LATO as u32,
                LATO as u32,
            );
            let _ = weak.upgrade_in_event_loop(move |app| {
                con(|s| s.ritratti.insert(chiave(&v), slint::Image::from_rgba8(buf)));
                mostra(&app);
            });
        }
    });
}

fn scarica(app: &MainWindow) {
    let g = app.global::<Globale>();
    let ferma = Arc::new(AtomicBool::new(false));
    let Some(config) = con(|s| {
        s.ferma = Some(ferma.clone());
        s.config.clone()
    }) else {
        return;
    };
    g.set_fallito(false);
    g.set_scarico(0.0);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut detto = 0;
        let r = volti::scarica(&config, &ferma, |a| {
            let cento = (a * 100.0) as i32;
            if cento != detto {
                detto = cento;
                let ferma = ferma.clone();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !ferma.load(Ordering::Relaxed) {
                        app.global::<Globale>().set_scarico(a);
                    }
                });
            }
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            if ferma.load(Ordering::Relaxed) {
                return;
            }
            con(|s| s.ferma = None);
            let g = app.global::<Globale>();
            g.set_scarico(-1.0);
            match r {
                Ok(()) => {
                    g.set_pronti(true);
                    guarda(&app);
                }
                Err(e) => {
                    avviso!("cannot download the face models: {e}");
                    g.set_fallito(true);
                }
            }
        });
    });
}

/// The archive changed: whoever asked for faces once has the new photos looked at too.
pub fn guarda_nuove(app: &MainWindow) {
    if app.global::<Globale>().get_pronti() && con(|s| s.ferma.is_none()) == Some(true) {
        guarda(app);
    }
}

/// Looks at the photos of the archive not seen yet, on workers.
fn guarda(app: &MainWindow) {
    let tutte = crate::archivio::foto();
    let ferma = Arc::new(AtomicBool::new(false));
    let Some((config, nuove)) = con(|s| {
        if !tutte.is_empty() {
            // Those on a disk that is away stay: their names would be lost.
            let ci_sono: HashSet<&PathBuf> = tutte.iter().collect();
            s.volti.restano(|p| {
                ci_sono.contains(&p.to_path_buf())
                    || !p.parent().is_some_and(std::path::Path::is_dir)
            });
        }
        let mut nuove = s.volti.da_guardare(&tutte);
        // Looking at a photo left on the computer would bring it all here.
        nuove.retain(|p| !crate::lontano::al_volo(p));
        (s.config.clone(), nuove)
    }) else {
        return;
    };
    let g = app.global::<Globale>();
    g.set_fallito(false);
    if nuove.is_empty() {
        mostra(app);
        return;
    }
    con(|s| s.ferma = Some(ferma.clone()));
    g.set_lette(0);
    g.set_tutte(nuove.len() as i32);
    g.set_cerca(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let occhio = match Occhio::apri(&config) {
            Ok(o) => Arc::new(o),
            Err(e) => {
                avviso!("cannot open the face models: {e}");
                let _ = weak.upgrade_in_event_loop(move |app| {
                    con(|s| s.ferma = None);
                    let g = app.global::<Globale>();
                    g.set_cerca(false);
                    g.set_pronti(false);
                    g.set_fallito(true);
                });
                return;
            }
        };
        // Developing goes on meanwhile: half the processor at most.
        let quanti = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
        let prossima = AtomicUsize::new(0);
        std::thread::scope(|sc| {
            for _ in 0..quanti {
                sc.spawn(|| {
                    while !ferma.load(Ordering::Relaxed) {
                        let i = prossima.fetch_add(1, Ordering::Relaxed);
                        let Some(p) = nuove.get(i).cloned() else {
                            break;
                        };
                        let v = occhio.volti(&p);
                        let ferma = ferma.clone();
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            if ferma.load(Ordering::Relaxed) {
                                return;
                            }
                            let g = app.global::<Globale>();
                            g.set_lette(g.get_lette() + 1);
                            con(|s| s.volti.metti(&p, v));
                            if g.get_lette() % 25 == 0 {
                                cambiato(&app);
                            }
                        });
                    }
                });
            }
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            if ferma.load(Ordering::Relaxed) {
                cambiato(&app);
                return;
            }
            let Some(mut v) = con(|s| s.volti.clone()) else {
                return;
            };
            let weak = app.as_weak();
            std::thread::spawn(move || {
                let prima = v.clone();
                v.riunisci();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if ferma.load(Ordering::Relaxed) {
                        return;
                    }
                    con(|s| {
                        s.ferma = None;
                        // A name given meanwhile is worth more: they gather at the next look.
                        if s.volti == prima {
                            s.volti = v;
                        }
                    });
                    app.global::<Globale>().set_cerca(false);
                    cambiato(&app);
                });
            });
        });
    });
}
