//! The library: the folders the user added, the photos of the chosen one as a grid of
//! thumbnails, and moving between photos. No catalogue: a folder is read when it is shown,
//! each photo's rating and edits come from its `.kroma` file.
//!
//! Thumbnails are made by a few worker threads, only for the rows on screen (and a little
//! around them), and cached on disk; rows far off screen drop their images to save memory.

use crate::ui::{MainWindow, Miniatura};
use kroma_motore::sidecar::{self, Bandiera, Sidecar};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

/// Long edge of a thumbnail, in pixels.
const LATO: u32 = 320;

/// The folders, saved in the config folder as `libreria.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cartelle {
    pub cartelle: Vec<PathBuf>,
    pub scelta: usize,
}

impl Cartelle {
    fn carica(dir: Option<&Path>) -> Self {
        dir.and_then(|d| std::fs::read_to_string(d.join("libreria.json")).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn salva(&self, dir: Option<&Path>) {
        let Some(d) = dir else { return };
        let _ = std::fs::create_dir_all(d);
        if let Ok(t) = serde_json::to_string_pretty(self)
            && let Err(e) = std::fs::write(d.join("libreria.json"), t)
        {
            eprintln!("kroma: cannot save the folder list: {e}");
        }
    }
}

/// One photo of the shown folder.
#[derive(Clone)]
struct Voce {
    percorso: PathBuf,
    nome: String,
    file: Option<Sidecar>,
}

/// A thumbnail to make.
struct Richiesta {
    indice: usize,
    percorso: PathBuf,
    impostazioni: Option<kroma_motore::DevelopSettings>,
    generazione: u64,
}

/// The work queue the thumbnail threads share; the newest requests go first.
#[derive(Default)]
struct Coda {
    richieste: Mutex<VecDeque<Richiesta>>,
    segnale: Condvar,
}

struct Stato {
    config: Option<PathBuf>,
    cartelle: Cartelle,
    voci: Vec<Voce>,
    modello: Rc<VecModel<Miniatura>>,
    /// Rows whose thumbnail is shown or on its way.
    caricate: HashSet<usize>,
    generazione: u64,
    coda: Arc<Coda>,
    /// The photo open in the develop view, as an index of `voci`.
    aperta: Option<usize>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
}

fn con<R>(f: impl FnOnce(&mut Stato) -> R) -> Option<R> {
    STATO.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Whether `path` names a photo, by its extension (reading every file would be slow).
pub fn e_foto(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    crate::window::ESTENSIONI
        .iter()
        .any(|e| e.eq_ignore_ascii_case(ext))
}

/// Starts the library: the saved folders, the thumbnail threads, the first folder shown.
pub fn avvia(app: &MainWindow, config: Option<PathBuf>) {
    let cartelle = Cartelle::carica(config.as_deref());
    let coda = Arc::new(Coda::default());
    let n = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(2, 4)
        - 1;
    for i in 0..n.max(1) {
        let (coda, weak, cache) = (
            coda.clone(),
            app.as_weak(),
            config.as_ref().map(|c| c.join("miniature")),
        );
        let _ = std::thread::Builder::new()
            .name(format!("kroma-miniature-{i}"))
            .spawn(move || lavora(&coda, &weak, cache.as_deref()));
    }
    let modello = Rc::new(VecModel::<Miniatura>::default());
    app.set_miniature(ModelRc::from(modello.clone()));
    STATO.with_borrow_mut(|s| {
        *s = Some(Stato {
            config,
            cartelle,
            voci: Vec::new(),
            modello,
            caricate: HashSet::new(),
            generazione: 0,
            coda,
            aperta: None,
        });
    });
    mostra_cartelle(app);
    let scelta = con(|s| s.cartelle.scelta).unwrap_or(0);
    scegli(app, scelta);
}

/// The folder names in the UI.
fn mostra_cartelle(app: &MainWindow) {
    let nomi: Vec<SharedString> = con(|s| {
        s.cartelle
            .cartelle
            .iter()
            .map(|c| {
                c.file_name()
                    .map_or_else(
                        || c.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                    .into()
            })
            .collect()
    })
    .unwrap_or_default();
    app.set_cartelle(ModelRc::new(VecModel::from(nomi)));
}

/// Adds `cartella` (if new) and shows it.
pub fn aggiungi(app: &MainWindow, cartella: PathBuf) {
    let indice = con(|s| {
        let i = s
            .cartelle
            .cartelle
            .iter()
            .position(|c| *c == cartella)
            .unwrap_or_else(|| {
                s.cartelle.cartelle.push(cartella.clone());
                s.cartelle.cartelle.len() - 1
            });
        s.cartelle.salva(s.config.as_deref());
        i
    });
    mostra_cartelle(app);
    if let Some(i) = indice {
        scegli(app, i);
    }
}

/// Removes folder `i` from the list (nothing on disk changes).
pub fn rimuovi(app: &MainWindow, i: usize) {
    let scelta = con(|s| {
        if i < s.cartelle.cartelle.len() {
            s.cartelle.cartelle.remove(i);
        }
        s.cartelle.scelta = s
            .cartelle
            .scelta
            .min(s.cartelle.cartelle.len().saturating_sub(1));
        s.cartelle.salva(s.config.as_deref());
        s.cartelle.scelta
    });
    mostra_cartelle(app);
    scegli(app, scelta.unwrap_or(0));
}

/// Shows folder `i`: its photos are listed (and their `.kroma` files read) on a worker.
pub fn scegli(app: &MainWindow, i: usize) {
    let Some(Some((cartella, generazione))) = con(|s| {
        s.generazione += 1;
        s.voci.clear();
        s.caricate.clear();
        s.modello.set_vec(Vec::new());
        s.coda.richieste.lock().map(|mut c| c.clear()).ok();
        s.aperta = None;
        if i >= s.cartelle.cartelle.len() {
            return None;
        }
        s.cartelle.scelta = i;
        s.cartelle.salva(s.config.as_deref());
        Some((s.cartelle.cartelle[i].clone(), s.generazione))
    }) else {
        app.set_cartella_scelta(-1);
        app.set_stato_libreria(StatoLibreria::NessunaCartella);
        return;
    };
    app.set_cartella_scelta(i as i32);
    app.set_stato_libreria(StatoLibreria::Lettura);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut voci: Vec<Voce> = std::fs::read_dir(&cartella)
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && e_foto(p))
                    .map(|p| Voce {
                        nome: p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        file: sidecar::leggi(&sidecar::percorso(&p)).ok().flatten(),
                        percorso: p,
                    })
                    .collect()
            })
            .unwrap_or_default();
        voci.sort_by_key(|v| v.nome.to_lowercase());
        let illeggibile = std::fs::read_dir(&cartella).is_err();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            let vuota = voci.is_empty();
            let righe = con(|s| {
                if s.generazione != generazione {
                    return false;
                }
                let righe: Vec<Miniatura> = voci.iter().map(miniatura_vuota).collect();
                s.modello.set_vec(righe);
                s.voci = voci;
                true
            });
            if righe == Some(true) {
                app.set_stato_libreria(if illeggibile {
                    StatoLibreria::Illeggibile
                } else if vuota {
                    StatoLibreria::Vuota
                } else {
                    StatoLibreria::Pronta
                });
                app.invoke_richiedi_visibili();
            }
        });
    });
}

use crate::ui::StatoLibreria;

fn miniatura_vuota(v: &Voce) -> Miniatura {
    let (valutazione, bandiera, etichetta, modificata) =
        v.file
            .as_ref()
            .map_or((0, 0, SharedString::new(), false), |f| {
                (
                    i32::from(f.valutazione),
                    match f.bandiera {
                        Bandiera::Nessuna => 0,
                        Bandiera::Scelta => 1,
                        Bandiera::Scartata => -1,
                    },
                    f.etichetta.as_str().into(),
                    f.impostazioni != kroma_motore::DevelopSettings::default(),
                )
            });
    Miniatura {
        nome: v.nome.as_str().into(),
        immagine: slint::Image::default(),
        pronta: false,
        valutazione,
        bandiera,
        etichetta,
        modificata,
    }
}

/// The grid shows rows `da..a` (thumbnail indices): make those thumbnails (and the next
/// screen's), drop the ones far away.
pub fn visibili(da: usize, a: usize) {
    con(|s| {
        let n = s.voci.len();
        if n == 0 {
            return;
        }
        let schermo = a.saturating_sub(da).max(1);
        let (vicino_da, vicino_a) = (da.saturating_sub(schermo), (a + schermo).min(n));
        let (lontano_da, lontano_a) = (da.saturating_sub(4 * schermo), (a + 4 * schermo).min(n));
        // Far rows give their images back.
        let via: Vec<usize> = s
            .caricate
            .iter()
            .copied()
            .filter(|&i| i < lontano_da || i >= lontano_a)
            .collect();
        for i in via {
            s.caricate.remove(&i);
            if let Some(mut m) = s.modello.row_data(i) {
                m.immagine = slint::Image::default();
                m.pronta = false;
                s.modello.set_row_data(i, m);
            }
        }
        // Visible rows first, then the screen after and before.
        let ordine = (da..a.min(n))
            .chain(a.min(n)..vicino_a)
            .chain((vicino_da..da).rev());
        let mut nuove = Vec::new();
        for i in ordine {
            if s.caricate.insert(i) {
                let v = &s.voci[i];
                nuove.push(Richiesta {
                    indice: i,
                    percorso: v.percorso.clone(),
                    impostazioni: v.file.as_ref().map(|f| f.impostazioni.clone()),
                    generazione: s.generazione,
                });
            }
        }
        if let Ok(mut c) = s.coda.richieste.lock() {
            // These go before anything still queued from an earlier scroll position.
            for r in nuove.into_iter().rev() {
                c.push_front(r);
            }
        }
        s.coda.segnale.notify_all();
    });
}

/// A thumbnail thread: takes requests, reads the disk cache or makes the thumbnail, and hands
/// it to the UI.
fn lavora(coda: &Coda, weak: &slint::Weak<MainWindow>, cache: Option<&Path>) {
    loop {
        let r = {
            let Ok(mut c) = coda.richieste.lock() else {
                return;
            };
            loop {
                if let Some(r) = c.pop_front() {
                    break r;
                }
                c = match coda.segnale.wait(c) {
                    Ok(c) => c,
                    Err(_) => return,
                };
            }
        };
        let Some(img) = miniatura(&r, cache) else {
            continue;
        };
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            img.data.as_flattened(),
            img.width as u32,
            img.height as u32,
        );
        let (weak, indice, generazione) = (weak.clone(), r.indice, r.generazione);
        let _ = slint::invoke_from_event_loop(move || {
            if weak.upgrade().is_none() {
                return;
            }
            con(|s| {
                if s.generazione != generazione || !s.caricate.contains(&indice) {
                    return;
                }
                if let Some(mut m) = s.modello.row_data(indice) {
                    m.immagine = slint::Image::from_rgba8(buf);
                    m.pronta = true;
                    s.modello.set_row_data(indice, m);
                }
            });
        });
    }
}

/// One thumbnail: from the disk cache, else the camera's preview (unedited photos) or a small
/// development (edited ones, or files without a preview), then cached.
fn miniatura(r: &Richiesta, cache: Option<&Path>) -> Option<kroma_motore::Rgba8> {
    let modificata = r
        .impostazioni
        .as_ref()
        .filter(|s| **s != kroma_motore::DevelopSettings::default());
    let chiave = kroma_motore::miniature::chiave(&r.percorso, modificata);
    let file_cache = cache.map(|c| c.join(format!("{chiave:016x}.png")));
    if let Some(f) = &file_cache
        && let Some(img) = leggi_png(f)
    {
        return Some(img);
    }
    let bytes = std::fs::read(&r.percorso).ok()?;
    let img = match modificata {
        None => kroma_motore::miniature::rapida(&bytes, LATO).map_or_else(
            || kroma_motore::miniature::sviluppata(bytes, &Default::default(), LATO).ok(),
            Some,
        ),
        Some(s) => kroma_motore::miniature::sviluppata(bytes, s, LATO).ok(),
    }?;
    if let Some(f) = &file_cache {
        scrivi_png(f, &img);
    }
    Some(img)
}

fn leggi_png(f: &Path) -> Option<kroma_motore::Rgba8> {
    let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(f).ok()?));
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    let data = buf
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    Some(kroma_motore::Rgba8 {
        width: info.width as usize,
        height: info.height as usize,
        data,
    })
}

fn scrivi_png(f: &Path, img: &kroma_motore::Rgba8) {
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let Ok(file) = std::fs::File::create(f) else {
        return;
    };
    let mut e = png::Encoder::new(
        std::io::BufWriter::new(file),
        img.width as u32,
        img.height as u32,
    );
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    if let Ok(mut w) = e.write_header() {
        let _ = w.write_image_data(img.data.as_flattened());
    }
}

/// The photo being left (for another, or for the grid) saves its last change, and its
/// thumbnail and marks are made again from its `.kroma` file.
fn rinfresca_aperta(app: &MainWindow) {
    crate::modifiche::registra(app, true);
    let file =
        crate::sviluppo::STATO.with_borrow(|st| st.modifiche.as_ref().map(|m| m.file.clone()));
    con(|s| {
        let Some(i) = s.aperta else { return };
        if let (Some(v), Some(f)) = (s.voci.get_mut(i), file) {
            v.file = Some(f);
            let m = miniatura_vuota(v);
            s.modello.set_row_data(i, m);
            s.caricate.remove(&i);
        }
    });
}

/// Opens thumbnail `i` in the develop view.
pub fn apri(app: &MainWindow, i: usize) {
    rinfresca_aperta(app);
    let percorso = con(|s| {
        let p = s.voci.get(i)?.percorso.clone();
        s.aperta = Some(i);
        Some(p)
    })
    .flatten();
    let Some(percorso) = percorso else { return };
    app.set_indice_aperto(i as i32);
    app.set_in_libreria(false);
    let weak = app.as_weak();
    std::thread::spawn(move || crate::window::carica(percorso, weak));
}

/// The photos of the folder shown, or only the picked ones.
pub fn percorsi(solo_scelte: bool) -> Vec<PathBuf> {
    con(|s| {
        s.voci
            .iter()
            .filter(|v| {
                !solo_scelte
                    || v.file
                        .as_ref()
                        .is_some_and(|f| f.bandiera == Bandiera::Scelta)
            })
            .map(|v| v.percorso.clone())
            .collect()
    })
    .unwrap_or_default()
}

/// Opens the next (`passo` 1) or previous (−1) photo of the folder.
pub fn vicina(app: &MainWindow, passo: i32) {
    let i = con(|s| {
        let n = s.voci.len() as i64;
        let a = s.aperta? as i64 + i64::from(passo);
        (0..n).contains(&a).then_some(a as usize)
    })
    .flatten();
    if let Some(i) = i {
        apri(app, i);
    }
}

/// Back to the grid: the photo just edited gets a fresh thumbnail and marks.
pub fn torna(app: &MainWindow) {
    rinfresca_aperta(app);
    app.set_in_libreria(true);
    app.invoke_richiedi_visibili();
}
