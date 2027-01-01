//! The library: the folders the user added, the photos of the chosen one as a grid of
//! thumbnails, and moving between photos. No catalogue: a folder is read when it is shown,
//! each photo's rating and edits come from its `.kroma` file.
//!
//! Thumbnails are made by a few worker threads, only for the rows on screen (and a little
//! around them), and cached on disk; rows far off screen drop their images to save memory.

use crate::ui::{MainWindow, Miniatura};
use kroma_motore::file::{self, Gruppo, Mossa};
use kroma_motore::segni;
use kroma_motore::sidecar::{self, Bandiera, Sidecar};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Long edge of a thumbnail, in pixels.
const LATO: u32 = 320;

/// Whether a RAW and the camera's JPEG are one photo.
pub static ABBINA: AtomicBool = AtomicBool::new(true);

/// The folders, saved in the config folder as `libreria.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cartelle {
    pub cartelle: Vec<PathBuf>,
    pub scelta: usize,
    /// How the photos are ordered.
    pub ordine: Ordine,
    /// From the last to the first.
    pub inverso: bool,
    /// The photos in the folders inside the one shown are shown too.
    pub sotto: bool,
}

/// What the grid is ordered by. The name decides between equals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ordine {
    #[default]
    Nome,
    Scatto,
    Modifica,
    Stelle,
    Etichetta,
    Fotocamera,
    Obiettivo,
    Tipo,
}

impl Ordine {
    /// In the order the interface shows them.
    const TUTTI: [Self; 8] = [
        Self::Nome,
        Self::Scatto,
        Self::Modifica,
        Self::Stelle,
        Self::Etichetta,
        Self::Fotocamera,
        Self::Obiettivo,
        Self::Tipo,
    ];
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
            avviso!("cannot save the folder list: {e}");
        }
    }
}

/// What a photo is ordered by. What is not known goes last.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chiave {
    Pari,
    Numero(u8),
    Tempo(std::time::SystemTime),
    Testo(String),
    Ultima,
}

/// A name as people order it: `IMG_9` before `IMG_10`.
fn naturale(nome: &str) -> Vec<(u64, String)> {
    let mut pezzi = Vec::new();
    let mut resto = nome;
    while !resto.is_empty() {
        let lettere = resto
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(resto.len());
        let (testo, dopo) = resto.split_at(lettere);
        let cifre = dopo
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(dopo.len());
        let (numero, dopo) = dopo.split_at(cifre);
        pezzi.push((0, testo.to_lowercase()));
        pezzi.push((numero.parse().unwrap_or(u64::MAX), numero.to_owned()));
        resto = dopo;
    }
    pezzi
}

/// One photo of the shown folder.
#[derive(Clone)]
struct Voce {
    percorso: PathBuf,
    /// The camera's JPEG of the same shot.
    gemella: Option<PathBuf>,
    nome: String,
    file: Option<Sidecar>,
    /// When its edits were last saved.
    quando: Option<std::time::SystemTime>,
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

/// A pile: its folder, and the name of the photo on top of it.
type Pila = (PathBuf, String);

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
    /// The photo selected in the grid (desktop: click selects, double click opens).
    selezionata: Option<usize>,
    /// All the selected photos: what is done goes to each. `selezionata` is one of them.
    scelte: BTreeSet<usize>,
    /// Where a run of selected rows starts (shift).
    ancora: Option<usize>,
    /// Which photos the grid shows.
    filtro: Filtro,
    /// The grid's rows: indices of `voci` passing the filter, in order.
    righe: Vec<usize>,
    /// For each of `voci`, its row in the grid, if shown.
    riga_di: Vec<Option<usize>>,
    /// The piles open in the grid.
    aperte: HashSet<Pila>,
    /// The photos of a pile the grid shows: how many are in it, whether it is open, whether the
    /// photo is on top.
    pile: HashMap<usize, (usize, bool, bool)>,
    /// The only photo the mark being given goes to.
    sola: Option<usize>,
}

/// The grid's filter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filtro {
    /// At least this many stars.
    pub stelle: u8,
    /// Only picked photos.
    pub scelte: bool,
    /// Rejected photos hidden.
    pub nascondi_scartate: bool,
    /// Only photos with saved edits.
    pub modificate: bool,
    /// Only this colour label ("" any).
    pub etichetta: String,
}

impl Filtro {
    fn passa(&self, v: &Voce) -> bool {
        let f = v.file.as_ref();
        let stelle = f.map_or(0, |f| f.valutazione);
        let bandiera = f.map_or(Bandiera::Nessuna, |f| f.bandiera);
        stelle >= self.stelle
            && (!self.scelte || bandiera == Bandiera::Scelta)
            && (!self.nascondi_scartate || bandiera != Bandiera::Scartata)
            && (!self.modificate
                || f.is_some_and(|f| f.impostazioni != kroma_motore::DevelopSettings::default()))
            && (self.etichetta.is_empty() || f.is_some_and(|f| f.etichetta == self.etichetta))
    }
}

impl Stato {
    /// Rebuilds the grid's rows from the filter (thumbnails are made again as they show).
    fn ricostruisci(&mut self, pronte: HashMap<usize, slint::Image>) {
        self.righe = (0..self.voci.len())
            .filter(|&i| self.filtro.passa(&self.voci[i]))
            .collect();
        self.ordina();
        self.impila();
        self.riga_di = vec![None; self.voci.len()];
        for (r, &i) in self.righe.iter().enumerate() {
            self.riga_di[i] = Some(r);
        }
        self.caricate.clear();
        if let Ok(mut c) = self.coda.richieste.lock() {
            c.clear();
        }
        // The pictures already made stay on their photos.
        self.caricate.extend(pronte.keys().copied());
        let righe: Vec<Miniatura> = self
            .righe
            .iter()
            .map(|&i| {
                let mut m = self.miniatura(i);
                if let Some(img) = pronte.get(&i) {
                    m.immagine = img.clone();
                    m.pronta = true;
                }
                m
            })
            .collect();
        self.modello.set_vec(righe);
        crate::mappa::cambiata();
    }

    /// The pictures the grid has now, by photo.
    fn pronte(&self) -> HashMap<usize, slint::Image> {
        self.righe
            .iter()
            .enumerate()
            .filter_map(|(r, &i)| {
                let m = self.modello.row_data(r)?;
                (m.pronta && self.caricate.contains(&i)).then_some((i, m.immagine))
            })
            .collect()
    }

    /// Puts the rows in the order chosen.
    fn ordina(&mut self) {
        let voci = &self.voci;
        let ordine = self.cartelle.ordine;
        let nome = |i: usize| naturale(&voci[i].nome);
        // What the index knows of a photo; one it has not read yet goes last.
        let scheda = |i: usize| crate::archivio::scheda(&voci[i].percorso);
        let segno = |i: usize| voci[i].file.as_ref();
        self.righe.sort_by_cached_key(|&i| {
            let prima = match ordine {
                Ordine::Nome => Chiave::Pari,
                Ordine::Scatto => scheda(i).map_or(Chiave::Ultima, |s| Chiave::Testo(s.quando)),
                Ordine::Modifica => voci[i].quando.map_or(Chiave::Ultima, Chiave::Tempo),
                Ordine::Stelle => Chiave::Numero(segno(i).map_or(0, |f| f.valutazione)),
                Ordine::Etichetta => segno(i)
                    .filter(|f| !f.etichetta.is_empty())
                    .map_or(Chiave::Ultima, |f| Chiave::Testo(f.etichetta.clone())),
                Ordine::Fotocamera => {
                    scheda(i).map_or(Chiave::Ultima, |s| Chiave::Testo(s.fotocamera))
                }
                Ordine::Obiettivo => {
                    scheda(i).map_or(Chiave::Ultima, |s| Chiave::Testo(s.obiettivo))
                }
                Ordine::Tipo => Chiave::Testo(
                    voci[i]
                        .percorso
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default(),
                ),
            };
            (prima, nome(i))
        });
        if self.cartelle.inverso {
            self.righe.reverse();
        }
    }

    /// The pile of photo `i`.
    fn pila(&self, i: usize) -> Option<Pila> {
        let v = self.voci.get(i)?;
        let nome = &v.file.as_ref()?.pila;
        (!nome.is_empty()).then(|| {
            (
                v.percorso.parent().unwrap_or(Path::new("")).to_path_buf(),
                nome.clone(),
            )
        })
    }

    /// Brings the photos of each pile together, where its first one is, under the one on top:
    /// that one alone when the pile is closed.
    fn impila(&mut self) {
        self.pile.clear();
        let mut pile: HashMap<Pila, Vec<usize>> = HashMap::new();
        for &i in &self.righe {
            if let Some(p) = self.pila(i) {
                pile.entry(p).or_default().push(i);
            }
        }
        pile.retain(|_, v| v.len() > 1);
        if pile.is_empty() {
            return;
        }
        let righe = std::mem::take(&mut self.righe);
        let mut viste = HashSet::new();
        for i in righe {
            let Some((p, tutte)) = self.pila(i).and_then(|p| pile.get_key_value(&p)) else {
                self.righe.push(i);
                continue;
            };
            if !viste.insert(p) {
                continue;
            }
            let cima = tutte
                .iter()
                .copied()
                .find(|&i| nome_file(&self.voci[i].percorso) == p.1)
                .unwrap_or(tutte[0]);
            let aperta = self.aperte.contains(p);
            self.pile.insert(cima, (tutte.len(), aperta, true));
            self.righe.push(cima);
            if aperta {
                for i in tutte.iter().copied().filter(|&i| i != cima) {
                    self.pile.insert(i, (tutte.len(), true, false));
                    self.righe.push(i);
                }
            }
        }
    }

    /// Updates the row of photo `i` after its `.kroma` changed (its thumbnail is made again).
    fn rinfresca(&mut self, i: usize) {
        if let Some(Some(r)) = self.riga_di.get(i).copied() {
            self.modello.set_row_data(r, self.miniatura(i));
        }
        self.caricate.remove(&i);
    }

    /// Photo `i`'s cell, without its picture.
    fn miniatura(&self, i: usize) -> Miniatura {
        Miniatura {
            scelta: self.scelte.contains(&i),
            pila: self.pile.get(&i).map_or(0, |p| p.0 as i32),
            pila_aperta: self.pile.get(&i).is_some_and(|p| p.1),
            pila_cima: self.pile.get(&i).is_some_and(|p| p.2),
            ..miniatura_vuota(&self.voci[i])
        }
    }

    /// Updates the marks of photo `i`, whose picture is as it was.
    fn rinfresca_segni(&mut self, i: usize) {
        if let Some(Some(r)) = self.riga_di.get(i).copied()
            && let Some(m) = self.modello.row_data(r)
        {
            self.modello.set_row_data(
                r,
                Miniatura {
                    immagine: m.immagine,
                    pronta: m.pronta,
                    ..self.miniatura(i)
                },
            );
        }
    }

    /// Selects `nuove`, with `attiva` the one whose data are shown.
    fn scegli(&mut self, nuove: BTreeSet<usize>, attiva: Option<usize>) {
        let prima = std::mem::replace(&mut self.scelte, nuove);
        self.selezionata = attiva;
        let cambiate: Vec<usize> = prima.symmetric_difference(&self.scelte).copied().collect();
        for i in cambiate {
            if let Some(Some(r)) = self.riga_di.get(i).copied()
                && let Some(mut m) = self.modello.row_data(r)
            {
                m.scelta = self.scelte.contains(&i);
                self.modello.set_row_data(r, m);
            }
        }
    }

    /// The grid row of photo `i`, or −1.
    fn riga(&self, i: Option<usize>) -> i32 {
        i.and_then(|i| self.riga_di.get(i).copied().flatten())
            .map_or(-1, |r| r as i32)
    }
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
}

fn con<R>(f: impl FnOnce(&mut Stato) -> R) -> Option<R> {
    STATO.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Whether `path` names a photo, by its extension (reading every file would be slow). Hidden
/// files are not: macOS leaves `._IMG_1.CR2` beside a photo, Android's trash `.trashed-…`.
pub fn e_foto(path: &Path) -> bool {
    if path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
    {
        return false;
    }
    // A virtual copy is one as long as its photo is there.
    if kroma_motore::copie::e_copia(path) {
        return kroma_motore::copie::vero(path).is_file();
    }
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
            selezionata: None,
            scelte: BTreeSet::new(),
            ancora: None,
            filtro: Filtro::default(),
            righe: Vec::new(),
            riga_di: Vec::new(),
            aperte: HashSet::new(),
            pile: HashMap::new(),
            sola: None,
        });
    });
    mostra_cartelle(app);
    mostra_ordine(app);
    let scelta = con(|s| s.cartelle.scelta).unwrap_or(0);
    scegli(app, scelta);
    crate::archivio::aggiorna(app);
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
    cartelle_nuove(app);
}

/// The other devices hear which folders there are; those that are another's are marked.
pub fn cartelle_nuove(app: &MainWindow) {
    let (tutte, _) = cartelle();
    crate::dispositivi::cartelle_cambiate(&tutte);
    let tipi: Vec<i32> = tutte
        .iter()
        .map(|c| crate::dispositivi::tipo_di(c))
        .collect();
    app.global::<crate::ui::Dispositivi>()
        .set_tipi(ModelRc::new(VecModel::from(tipi)));
}

/// Takes `cartella` out of the list, if it is there; what is shown stays.
pub fn rimuovi_questa(app: &MainWindow, cartella: &Path) {
    let (tutte, scelta) = cartelle();
    let Some(i) = tutte.iter().position(|c| c == cartella) else {
        cartelle_nuove(app);
        return;
    };
    if i == scelta && app.get_cartella_scelta() >= 0 {
        rimuovi(app, i);
        return;
    }
    con(|s| {
        s.cartelle.cartelle.remove(i);
        if s.cartelle.scelta > i {
            s.cartelle.scelta -= 1;
        }
        s.cartelle.salva(s.config.as_deref());
    });
    if app.get_cartella_scelta() > i as i32 {
        app.set_cartella_scelta(app.get_cartella_scelta() - 1);
    }
    mostra_cartelle(app);
    crate::archivio::aggiorna(app);
}

/// Whether `foto` is among those of the folder shown.
pub fn mostrata(foto: &Path) -> bool {
    con(|s| s.voci.iter().any(|v| v.percorso == foto)) == Some(true)
}

/// The thumbnails that could not be made are asked for again.
pub fn riprova(app: &MainWindow) {
    con(|s| {
        let mancano: Vec<usize> = s
            .caricate
            .iter()
            .copied()
            .filter(|&i| {
                s.riga_di
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|r| s.modello.row_data(r))
                    .is_some_and(|m| !m.pronta)
            })
            .collect();
        let in_coda: HashSet<usize> = s
            .coda
            .richieste
            .lock()
            .map(|c| c.iter().map(|r| r.indice).collect())
            .unwrap_or_default();
        for i in mancano {
            if !in_coda.contains(&i) {
                s.caricate.remove(&i);
            }
        }
    });
    app.invoke_richiedi_visibili();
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
    crate::archivio::aggiorna(app);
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
    crate::archivio::aggiorna(app);
}

/// The folders of the library, and the one shown.
pub fn cartelle() -> (Vec<PathBuf>, usize) {
    con(|s| (s.cartelle.cartelle.clone(), s.cartelle.scelta)).unwrap_or_default()
}

/// The photos in the grid, in its order.
pub fn in_griglia() -> Vec<PathBuf> {
    con(|s| {
        s.righe
            .iter()
            .filter_map(|&i| s.voci.get(i).map(|v| v.percorso.clone()))
            .collect()
    })
    .unwrap_or_default()
}

/// Where the index and the other caches are kept.
pub fn config() -> Option<PathBuf> {
    con(|s| s.config.clone()).flatten()
}

/// Shows `foto`, found by a search, in place of a folder's.
pub fn mostra_trovate(app: &MainWindow, foto: Vec<PathBuf>) {
    crate::volti::altro(app);
    let Some(generazione) = con(|s| {
        s.generazione += 1;
        s.generazione
    }) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let voci = voci_di(foto.into_iter().filter(|p| p.is_file()).collect());
        let _ = weak.upgrade_in_event_loop(move |app| {
            let ok = con(|s| {
                if s.generazione != generazione {
                    return false;
                }
                let aperta = s
                    .aperta
                    .and_then(|i| s.voci.get(i))
                    .map(|v| v.percorso.clone());
                s.aperta = aperta.and_then(|p| voci.iter().position(|v| v.percorso == p));
                s.selezionata = None;
                s.scelte.clear();
                s.ancora = None;
                s.voci = voci;
                s.ricostruisci(HashMap::new());
                true
            });
            if ok == Some(true) {
                crate::sorveglia::guarda(None, false, Vec::new());
                app.set_cartella_scelta(-1);
                app.set_indice_selezionato(-1);
                app.set_indice_aperto(con(|s| s.riga(s.aperta)).unwrap_or(-1));
                app.set_stato_libreria(StatoLibreria::Pronta);
                crate::selezione::mostra(&app);
                mostra_valutazione(&app);
                app.invoke_richiedi_visibili();
            }
        });
    });
}

/// The photos of `foto`, each RAW with its JPEG when they are one.
fn voci_di(foto: Vec<PathBuf>) -> Vec<Voce> {
    let gruppi = if ABBINA.load(Ordering::Relaxed) {
        file::accoppia(foto)
    } else {
        foto.into_iter()
            .map(|foto| Gruppo {
                foto,
                gemella: None,
            })
            .collect()
    };
    gruppi.into_iter().map(voce).collect()
}

/// When the `.kroma` file of `foto` was written.
fn salvata(foto: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(sidecar::percorso(foto))
        .and_then(|m| m.modified())
        .ok()
}

/// A photo with what is saved about it.
fn voce(g: Gruppo) -> Voce {
    let p = g.foto;
    Voce {
        gemella: g.gemella,
        quando: salvata(&p),
        nome: kroma_motore::copie::mostrato(&p),
        file: segni::leggi(&p).ok().flatten(),
        percorso: p,
    }
}

/// The photos in `cartella`, in the order of their paths; with those in the folders inside it
/// when `sotto`.
pub fn elenca(cartella: &Path, sotto: bool) -> Vec<PathBuf> {
    let mut foto: Vec<PathBuf> = if sotto {
        kroma_motore::scheda::dentro(cartella, e_foto)
    } else {
        std::fs::read_dir(cartella)
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| e_foto(p) && p.is_file())
                    .collect()
            })
            .unwrap_or_default()
    };
    foto.sort();
    foto
}

/// The name of a photo's file.
pub fn nome_file(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The photos of `cartella`, the folder shown, are now `foto`: the grid takes in the new ones and
/// lets the others go; what is open, selected and shown stays.
pub fn aggiorna(app: &MainWindow, cartella: &Path, foto: Vec<PathBuf>) {
    let qui = con(|s| s.cartelle.cartelle.get(s.cartelle.scelta).cloned()).flatten();
    if app.get_cartella_scelta() < 0 || qui.as_deref() != Some(cartella) {
        return;
    }
    let sotto = con(|s| s.cartelle.sotto) == Some(true);
    crate::sorveglia::guarda(Some(cartella.to_path_buf()), sotto, foto.clone());
    let gruppi = if ABBINA.load(Ordering::Relaxed) {
        file::accoppia(foto)
    } else {
        foto.into_iter()
            .map(|foto| Gruppo {
                foto,
                gemella: None,
            })
            .collect()
    };
    con(|s| {
        let dove: HashMap<PathBuf, usize> = s
            .voci
            .iter()
            .enumerate()
            .map(|(i, v)| (v.percorso.clone(), i))
            .collect();
        let mut pronte = s.pronte();
        let mut nuovo = vec![None; s.voci.len()];
        let mut voci = Vec::with_capacity(gruppi.len());
        for g in gruppi {
            let n = voci.len();
            match dove.get(&g.foto) {
                Some(&i) => {
                    nuovo[i] = Some(n);
                    voci.push(Voce {
                        gemella: g.gemella,
                        ..s.voci[i].clone()
                    });
                }
                None => voci.push(voce(g)),
            }
        }
        // Thumbnails on their way carry the old places.
        s.generazione += 1;
        let di = |i: Option<usize>| i.and_then(|i| nuovo.get(i).copied().flatten());
        pronte = pronte
            .into_iter()
            .filter_map(|(i, m)| Some((nuovo[i]?, m)))
            .collect();
        s.aperta = di(s.aperta);
        s.selezionata = di(s.selezionata);
        s.scelte = s.scelte.iter().filter_map(|&i| nuovo[i]).collect();
        s.ancora = di(s.ancora);
        s.voci = voci;
        s.ricostruisci(pronte);
    });
    app.set_stato_libreria(if con(|s| s.voci.is_empty()) == Some(true) {
        StatoLibreria::Vuota
    } else {
        StatoLibreria::Pronta
    });
    app.set_indice_aperto(con(|s| s.riga(s.aperta)).unwrap_or(-1));
    selezione_cambiata(app);
    app.invoke_richiedi_visibili();
    crate::archivio::aggiorna(app);
}

/// `nuove` were just made in the folder shown: they come in at once, the first one selected.
pub fn entrano(app: &MainWindow, nuove: &[PathBuf]) {
    let Some(cartella) = (app.get_cartella_scelta() >= 0)
        .then(|| con(|s| s.cartelle.cartelle.get(s.cartelle.scelta).cloned()).flatten())
        .flatten()
    else {
        rileggi(app, nuove.first().cloned());
        return;
    };
    let sotto = con(|s| s.cartelle.sotto) == Some(true);
    aggiorna(app, &cartella, elenca(&cartella, sotto));
    if app.get_in_libreria() {
        con(|s| {
            let v: BTreeSet<usize> = (0..s.voci.len())
                .filter(|&i| nuove.contains(&s.voci[i].percorso))
                .collect();
            let prima = v.first().copied();
            s.scegli(v, prima);
        });
        selezione_cambiata(app);
    }
}

/// What is saved about a photo of the grid; of the open one, what is being edited.
pub fn file_di(foto: &Path) -> Option<Sidecar> {
    let p = sidecar::percorso(foto);
    let aperta = crate::sviluppo::STATO.with_borrow(|st| {
        let m = st.modifiche.as_ref()?;
        (m.percorso == p).then(|| m.file.clone())
    });
    aperta.or_else(|| con(|s| s.voci.iter().find(|v| v.percorso == foto)?.file.clone()).flatten())
}

/// Changes what is saved about some photos of the grid, each in its way; the open one keeps the
/// change at its next save.
pub fn cambia_file<F: Fn(&mut Sidecar)>(
    app: &MainWindow,
    cambi: impl IntoIterator<Item = (PathBuf, F)>,
) {
    let mut da_scrivere = Vec::new();
    for (foto, f) in cambi {
        let mut s = file_di(&foto)
            .unwrap_or_else(|| Sidecar::nuovo(kroma_motore::DevelopSettings::default()));
        f(&mut s);
        let p = sidecar::percorso(&foto);
        let bloccata = crate::sviluppo::STATO.with_borrow_mut(|st| match &mut st.modifiche {
            Some(m) if m.percorso == p => {
                m.file = s.clone();
                m.sola_lettura
            }
            _ => false,
        });
        con(|st| {
            if let Some(i) = st.voci.iter().position(|v| v.percorso == foto) {
                st.voci[i].file = Some(s.clone());
                st.rinfresca_segni(i);
            }
        });
        if !bloccata {
            da_scrivere.push((p, s));
        }
    }
    crate::modifiche::scrivi_molti(da_scrivere);
    let _ = app;
}

/// Opens or closes the pile of the photo at row `riga`.
pub fn apri_pila(app: &MainWindow, riga: i32) {
    con(|s| {
        let i = usize::try_from(riga)
            .ok()
            .and_then(|r| s.righe.get(r).copied())?;
        let p = s.pila(i)?;
        if !s.aperte.remove(&p) {
            s.aperte.insert(p);
        }
        // What is no longer seen is not selected.
        let cima = s
            .pile
            .iter()
            .find(|(k, v)| v.2 && s.pila(**k) == s.pila(i))
            .map(|(k, _)| *k);
        if s.selezionata.is_some_and(|x| s.pila(x) == s.pila(i)) {
            s.scegli(cima.into_iter().collect(), cima);
        }
        Some(())
    });
    filtra(app, |_| ());
    selezione_cambiata(app);
}

/// The photos selected, with all those of their piles.
fn con_le_pile() -> Vec<PathBuf> {
    con(|s| {
        let pile: HashSet<Pila> = s.scelte.iter().filter_map(|&i| s.pila(i)).collect();
        (0..s.voci.len())
            .filter(|&i| s.scelte.contains(&i) || s.pila(i).is_some_and(|p| pile.contains(&p)))
            .map(|i| s.voci[i].percorso.clone())
            .collect()
    })
    .unwrap_or_default()
}

/// Puts the photos selected in one pile, under the active one, or takes their piles apart.
pub fn in_pila(app: &MainWindow, si: bool) {
    let tutte = con_le_pile();
    let cima = if si {
        attiva().map(|p| nome_file(&p)).unwrap_or_default()
    } else {
        String::new()
    };
    cambia_file(
        app,
        tutte.into_iter().map(|p| {
            let cima = cima.clone();
            (p, move |f: &mut Sidecar| f.pila.clone_from(&cima))
        }),
    );
    if si {
        let (prima, scelta) = con(|s| (s.selezionata, s.scelte.clone())).unwrap_or_default();
        filtra(app, |_| ());
        // The closed pile is one photo: the one on top.
        if scelta.len() > 1 {
            con(|s| s.scegli(prima.into_iter().collect(), prima));
        }
    } else {
        filtra(app, |_| ());
    }
    selezione_cambiata(app);
}

/// Puts the active photo on top of its pile.
pub fn in_cima(app: &MainWindow) {
    let Some(foto) = attiva() else { return };
    let cima = nome_file(&foto);
    let aperta = con(|s| {
        let i = s.selezionata?;
        let p = s.pila(i)?;
        s.aperte.remove(&p).then_some(p.0)
    })
    .flatten();
    con(|s| s.scelte = s.selezionata.into_iter().collect());
    let tutte = con_le_pile();
    let c = cima.clone();
    cambia_file(
        app,
        tutte.into_iter().map(|p| {
            let cima = c.clone();
            (p, move |f: &mut Sidecar| f.pila.clone_from(&cima))
        }),
    );
    if let Some(dir) = aperta {
        con(|s| s.aperte.insert((dir, cima)));
    }
    filtra(app, |_| ());
    selezione_cambiata(app);
}

/// The photos of the folder in no pile.
pub fn fuori_dalle_pile() -> Vec<PathBuf> {
    con(|s| {
        (0..s.voci.len())
            .filter(|&i| s.pila(i).is_none())
            .map(|i| s.voci[i].percorso.clone())
            .collect()
    })
    .unwrap_or_default()
}

/// Shows folder `i`: its photos are listed (and their `.kroma` files read) on a worker.
pub fn scegli(app: &MainWindow, i: usize) {
    scegli_con(app, i, None);
}

/// [`scegli`], then selects `foto` there.
fn scegli_con(app: &MainWindow, i: usize, foto: Option<PathBuf>) {
    let Some(Some((cartella, generazione))) = con(|s| {
        s.generazione += 1;
        s.voci.clear();
        s.caricate.clear();
        s.modello.set_vec(Vec::new());
        s.coda.richieste.lock().map(|mut c| c.clear()).ok();
        s.aperta = None;
        s.selezionata = None;
        s.scelte.clear();
        s.ancora = None;
        s.righe.clear();
        s.riga_di.clear();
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
    crate::volti::altro(app);
    app.set_cartella_scelta(i as i32);
    app.global::<crate::ui::Archivio>().set_ricerca("".into());
    selezione_cambiata(app);
    app.set_stato_libreria(StatoLibreria::Lettura);
    let weak = app.as_weak();
    let di_nuovo = foto;
    let sotto = con(|s| s.cartelle.sotto) == Some(true);
    std::thread::spawn(move || {
        let foto = elenca(&cartella, sotto);
        let note = foto.clone();
        let voci = voci_di(foto);
        let illeggibile = std::fs::read_dir(&cartella).is_err();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            let vuota = voci.is_empty();
            let righe = con(|s| {
                if s.generazione != generazione {
                    return false;
                }
                s.voci = voci;
                s.ricostruisci(HashMap::new());
                let i = di_nuovo.and_then(|f| s.voci.iter().position(|v| v.percorso == f));
                if let Some(i) = i {
                    s.scegli(BTreeSet::from([i]), Some(i));
                }
                true
            });
            if righe == Some(true) {
                crate::sorveglia::guarda(Some(cartella), sotto, note);
                selezione_cambiata(&app);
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
        pila: 0,
        pila_aperta: false,
        pila_cima: false,
        copia: kroma_motore::copie::e_copia(&v.percorso),
        lontana: crate::lontano::ridotta(&v.percorso),
        conflitto: v.file.as_ref().is_some_and(|f| f.conflitto.is_some()),
        scelta: false,
        gemella: v
            .gemella
            .as_ref()
            .and_then(|g| g.extension())
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default()
            .into(),
    }
}

/// The grid shows rows `da..a` (thumbnail indices): make those thumbnails (and the next
/// screen's), drop the ones far away.
pub fn visibili(da: usize, a: usize) {
    con(|s| {
        let n = s.righe.len();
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
            .filter(|&i| {
                s.riga_di
                    .get(i)
                    .copied()
                    .flatten()
                    .is_none_or(|r| r < lontano_da || r >= lontano_a)
            })
            .collect();
        for i in via {
            s.caricate.remove(&i);
            if let Some(Some(r)) = s.riga_di.get(i).copied()
                && let Some(mut m) = s.modello.row_data(r)
            {
                m.immagine = slint::Image::default();
                m.pronta = false;
                s.modello.set_row_data(r, m);
            }
        }
        // Visible rows first, then the screen after and before.
        let ordine = (da..a.min(n))
            .chain(a.min(n)..vicino_a)
            .chain((vicino_da..da).rev());
        let mut nuove = Vec::new();
        for r in ordine {
            let i = s.righe[r];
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
        let Some(mut img) = miniatura(&r, cache) else {
            continue;
        };
        kroma_motore::schermo::adatta(&mut img);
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
                if let Some(Some(r)) = s.riga_di.get(indice).copied()
                    && let Some(mut m) = s.modello.row_data(r)
                {
                    m.immagine = slint::Image::from_rgba8(buf);
                    m.pronta = true;
                    s.modello.set_row_data(r, m);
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
    if let Some(img) = crate::lontano::miniatura(&r.percorso, r.impostazioni.as_ref(), LATO) {
        let img = img?;
        if let Some(f) = &file_cache {
            scrivi_png(f, &img);
        }
        return Some(img);
    }
    let bytes = kroma_motore::copie::byte(&r.percorso).ok()?;
    let img = match modificata {
        None => kroma_motore::miniature::rapida(&bytes, LATO).map_or_else(
            || kroma_motore::miniature::sviluppata(bytes, &Default::default(), LATO).ok(),
            Some,
        ),
        Some(s) => kroma_motore::miniature::di(&r.percorso, bytes, s, LATO).ok(),
    }?;
    // With something missing that the computer knows, it is asked again the next time.
    let intera = !modificata.is_some_and(|s| crate::lontano::da_cercare(&r.percorso, s))
        || !crate::lontano::collegata(&r.percorso);
    if let Some(f) = file_cache.filter(|_| intera) {
        scrivi_png(&f, &img);
    }
    Some(img)
}

/// A small picture of `foto` as it is saved, from the cache or made now. Slow: on a worker.
pub fn piccola(foto: &Path, cache: Option<&Path>) -> Option<kroma_motore::Rgba8> {
    let impostazioni = sidecar::leggi(&sidecar::percorso(foto))
        .ok()
        .flatten()
        .map(|s| s.impostazioni);
    let r = Richiesta {
        indice: 0,
        percorso: foto.to_path_buf(),
        impostazioni,
        generazione: 0,
    };
    miniatura(&r, cache)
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
    let data = buf.as_chunks::<4>().0.to_vec();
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
            v.quando = salvata(&v.percorso);
            s.rinfresca(i);
        }
    });
}

/// Opens grid row `riga` in the develop view.
pub fn apri(app: &MainWindow, riga: usize) {
    rinfresca_aperta(app);
    let percorso = con(|s| {
        let i = *s.righe.get(riga)?;
        let prima = s.riga(s.aperta);
        s.aperta = Some(i);
        // Opening one of the selected photos keeps the others selected.
        let nuove = if s.scelte.contains(&i) {
            s.scelte.clone()
        } else {
            BTreeSet::from([i])
        };
        s.scegli(nuove, Some(i));
        // The next one the same way is the likeliest to be asked for; a phone has room for that.
        let verso = if prima > riga as i32 { -1 } else { 1 };
        let quante = if cfg!(target_os = "android") { 1 } else { 2 };
        let vicine = [verso, -verso]
            .into_iter()
            .take(quante)
            .filter_map(|v| {
                let r = usize::try_from(riga as i32 + v).ok()?;
                Some(s.voci[*s.righe.get(r)?].percorso.clone())
            })
            .collect::<Vec<_>>();
        Some((s.voci[i].percorso.clone(), vicine))
    })
    .flatten();
    let Some((percorso, vicine)) = percorso else {
        return;
    };
    app.set_indice_aperto(riga as i32);
    app.set_indice_selezionato(riga as i32);
    app.set_in_libreria(false);
    // Its thumbnail is there while the photo is read and developed.
    let m = con(|s| s.modello.row_data(riga)).flatten();
    if let Some(m) = m.filter(|m| m.pronta && m.immagine.size().height > 0) {
        app.set_attesa(m.immagine);
        app.set_volo_pronto(false);
        app.set_volo_attivo(true);
    }
    crate::selezione::mostra(app);
    mostra_valutazione(app);
    let weak = app.as_weak();
    std::thread::spawn(move || crate::window::carica(percorso, weak));
    crate::in_anticipo::prepara(vicine);
}

/// How a press selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    /// This one alone.
    Sola,
    /// This one too, or no longer.
    Aggiungi,
    /// All those from the last one pressed to this.
    Fino,
}

/// Shows the selection just made.
fn selezione_cambiata(app: &MainWindow) {
    app.set_indice_selezionato(con(|s| s.riga(s.selezionata)).unwrap_or(-1));
    crate::selezione::mostra(app);
    mostra_valutazione(app);
}

/// Selects grid row `riga`.
pub fn seleziona(app: &MainWindow, riga: usize, modo: Modo) {
    con(|s| {
        let i = *s.righe.get(riga)?;
        let mut nuove = s.scelte.clone();
        let mut attiva = Some(i);
        match modo {
            Modo::Sola => {
                nuove = BTreeSet::from([i]);
                s.ancora = Some(i);
            }
            Modo::Aggiungi => {
                s.ancora = Some(i);
                if nuove.remove(&i) {
                    attiva = s
                        .selezionata
                        .filter(|a| nuove.contains(a))
                        .or_else(|| nuove.first().copied());
                } else {
                    nuove.insert(i);
                }
            }
            Modo::Fino => {
                let da = s
                    .ancora
                    .and_then(|a| s.riga_di.get(a).copied().flatten())
                    .unwrap_or(riga);
                nuove = s.righe[da.min(riga)..=da.max(riga)]
                    .iter()
                    .copied()
                    .collect();
            }
        }
        s.scegli(nuove, attiva);
        Some(())
    });
    selezione_cambiata(app);
}

/// Selects every photo the grid shows, or none.
pub fn seleziona_tutte(app: &MainWindow, si: bool) {
    con(|s| {
        if si {
            let attiva = s.selezionata.or_else(|| s.righe.first().copied());
            s.scegli(s.righe.iter().copied().collect(), attiva);
        } else {
            s.ancora = None;
            s.scegli(BTreeSet::new(), None);
        }
    });
    selezione_cambiata(app);
}

/// Selects the photos `foto` of the grid, and no other.
pub fn scegli_queste(app: &MainWindow, foto: &[PathBuf]) {
    con(|s| {
        let quali: BTreeSet<usize> = (0..s.voci.len())
            .filter(|&i| foto.contains(&s.voci[i].percorso))
            .collect();
        let attiva = quali.first().copied();
        s.ancora = attiva;
        s.scegli(quali, attiva);
    });
    selezione_cambiata(app);
}

/// The selected photos, in the grid's order.
pub fn scelte() -> Vec<PathBuf> {
    con(|s| {
        s.scelte
            .iter()
            .filter_map(|&i| Some(s.voci.get(i)?.percorso.clone()))
            .collect()
    })
    .unwrap_or_default()
}

/// The photo whose data the grid shows.
pub fn attiva() -> Option<PathBuf> {
    con(|s| Some(s.voci.get(s.selezionata?)?.percorso.clone())).flatten()
}

/// The photo open in the develop view.
pub fn aperta() -> Option<PathBuf> {
    con(|s| Some(s.voci.get(s.aperta?)?.percorso.clone())).flatten()
}

/// Moves the selection by `passo` rows (arrows in the grid); `estendi` keeps those passed.
pub fn muovi_selezione(app: &MainWindow, passo: i32, estendi: bool) {
    let r = con(|s| {
        let n = s.righe.len() as i32;
        (n > 0).then(|| match s.riga(s.selezionata) {
            attuale if attuale < 0 => 0,
            attuale => (attuale + passo).clamp(0, n - 1),
        })
    })
    .flatten();
    if let Some(r) = r {
        seleziona(
            app,
            r as usize,
            if estendi { Modo::Fino } else { Modo::Sola },
        );
    }
}

/// Opens the selected photo (Enter in the grid).
pub fn apri_selezionata(app: &MainWindow) {
    let r = con(|s| s.riga(s.selezionata)).unwrap_or(-1);
    if r >= 0 {
        apri(app, r as usize);
    }
}

/// The photos to export from the grid: the selected ones when they are more than one, else all;
/// with `selezione` the selected ones, however many.
pub fn da_esportare(solo_scelte: bool, selezione: bool) -> Vec<PathBuf> {
    let sel = scelte();
    let mut v = percorsi(solo_scelte);
    if sel.len() > 1 || (selezione && !sel.is_empty()) {
        v.retain(|p| sel.contains(p));
    }
    v
}

/// The photos the grid shows (filter applied), or only the picked ones among them.
pub fn percorsi(solo_scelte: bool) -> Vec<PathBuf> {
    con(|s| {
        s.righe
            .iter()
            .map(|&i| &s.voci[i])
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

/// Opens the next (`passo` 1) or previous (−1) photo of the grid.
pub fn vicina(app: &MainWindow, passo: i32) {
    let r = con(|s| {
        let n = s.righe.len() as i32;
        let a = s.riga(s.aperta) + passo;
        (0..n).contains(&a).then_some(a as usize)
    })
    .flatten();
    if let Some(r) = r {
        apri(app, r);
    }
}

/// Back to the grid: the photo just edited gets a fresh thumbnail and marks.
pub fn torna(app: &MainWindow) {
    rinfresca_aperta(app);
    app.set_in_libreria(true);
    crate::selezione::mostra(app);
    mostra_valutazione(app);
    app.invoke_richiedi_visibili();
}

/// Changes the grid's filter.
pub fn filtra(app: &MainWindow, f: impl FnOnce(&mut Filtro)) {
    let (righe, filtro) = con(|s| {
        f(&mut s.filtro);
        let pronte = s.pronte();
        s.ricostruisci(pronte);
        (s.riga(s.selezionata), s.filtro.clone())
    })
    .unwrap_or((-1, Filtro::default()));
    app.set_indice_selezionato(righe);
    app.set_indice_aperto(con(|s| s.riga(s.aperta)).unwrap_or(-1));
    app.set_filtro_stelle(i32::from(filtro.stelle));
    app.set_filtro_scelte(filtro.scelte);
    app.set_filtro_nascondi(filtro.nascondi_scartate);
    app.set_filtro_modificate(filtro.modificate);
    app.set_filtro_etichetta(filtro.etichetta.as_str().into());
    app.invoke_richiedi_visibili();
}

/// Shows how the grid is ordered.
fn mostra_ordine(app: &MainWindow) {
    let (o, inverso) = con(|s| (s.cartelle.ordine, s.cartelle.inverso)).unwrap_or_default();
    let i = Ordine::TUTTI.iter().position(|x| *x == o).unwrap_or(0);
    app.set_ordine(i as i32);
    app.set_ordine_inverso(inverso);
    app.set_sottocartelle(con(|s| s.cartelle.sotto) == Some(true));
}

/// Orders the grid by the `i`-th of [`Ordine::TUTTI`]; the one it has already turns it around.
pub fn ordina(app: &MainWindow, i: i32) {
    con(|s| {
        let nuovo = Ordine::TUTTI
            .get(usize::try_from(i).unwrap_or(0))
            .copied()
            .unwrap_or_default();
        if nuovo == s.cartelle.ordine {
            s.cartelle.inverso = !s.cartelle.inverso;
        } else {
            s.cartelle.ordine = nuovo;
            // The newest and the best first.
            s.cartelle.inverso = matches!(nuovo, Ordine::Modifica | Ordine::Stelle);
        }
        s.cartelle.salva(s.config.as_deref());
    });
    mostra_ordine(app);
    filtra(app, |_| ());
}

/// Shows the photos of the folders inside the one shown too, or no longer.
pub fn sottocartelle(app: &MainWindow, si: bool) {
    con(|s| {
        s.cartelle.sotto = si;
        s.cartelle.salva(s.config.as_deref());
    });
    app.set_sottocartelle(si);
    let i = app.get_cartella_scelta();
    if i >= 0 {
        scegli_con(app, i as usize, attiva());
    }
}

/// The index learnt something new: an order that depends on it is made again.
pub fn indice_cambiato(app: &MainWindow) {
    let dipende = con(|s| {
        matches!(
            s.cartelle.ordine,
            Ordine::Scatto | Ordine::Fotocamera | Ordine::Obiettivo
        )
    });
    if dipende == Some(true) {
        filtra(app, |_| ());
    }
}

/// The photos a file command is about: the open one in the develop view, else the selected.
pub fn da_trattare(app: &MainWindow) -> Vec<Gruppo> {
    let in_libreria = app.get_in_libreria();
    let fuori = crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
    con(|s| {
        let gruppo = |i: usize| {
            let v = s.voci.get(i)?;
            Some(Gruppo {
                foto: v.percorso.clone(),
                gemella: v.gemella.clone(),
            })
        };
        if in_libreria {
            return s.scelte.iter().filter_map(|&i| gruppo(i)).collect();
        }
        match s.aperta {
            Some(i) => gruppo(i).into_iter().collect(),
            // Opened from outside the library.
            None => fuori
                .into_iter()
                .map(|foto| Gruppo {
                    foto,
                    gemella: None,
                })
                .collect(),
        }
    })
    .unwrap_or_default()
}

/// The photos `via` are about to go: the develop view, if it shows one of them, goes on to the
/// next, or back to the grid.
pub fn lascia(app: &MainWindow, via: &[Gruppo]) {
    let r = con(|s| {
        let a = s.riga(s.aperta);
        let va = |r: usize| !via.iter().any(|g| g.foto == s.voci[s.righe[r]].percorso);
        let a = usize::try_from(a).ok()?;
        (a + 1..s.righe.len()).chain((0..a).rev()).find(|&r| va(r))
    })
    .flatten();
    let aperta =
        crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
    if !via.iter().any(|g| Some(&g.foto) == aperta.as_ref()) {
        return;
    }
    if app.get_in_libreria() {
        con(|s| s.aperta = None);
        app.set_indice_aperto(-1);
        crate::sviluppo::chiudi(app);
    } else if let Some(r) = r {
        apri(app, r);
    } else {
        torna(app);
        con(|s| s.aperta = None);
        app.set_indice_aperto(-1);
        crate::sviluppo::chiudi(app);
    }
}

/// The photos `via` are no longer in the folder: the others stay where they are.
pub fn togli(app: &MainWindow, via: &[PathBuf]) {
    let via: HashSet<&PathBuf> = via.iter().collect();
    let telefono = app.global::<crate::ui::Tema>().get_android();
    con(|s| {
        let riga = s.riga(s.selezionata).max(0) as usize;
        let mut pronte = s.pronte();
        let mut nuovo = vec![None; s.voci.len()];
        let mut n = 0;
        for (i, v) in s.voci.iter().enumerate() {
            if !via.contains(&v.percorso) {
                nuovo[i] = Some(n);
                n += 1;
            }
        }
        if n == s.voci.len() {
            return;
        }
        // Thumbnails on their way carry the old places.
        s.generazione += 1;
        let di = |i: Option<usize>| i.and_then(|i| nuovo[i]);
        pronte = pronte
            .into_iter()
            .filter_map(|(i, m)| Some((nuovo[i]?, m)))
            .collect();
        s.aperta = di(s.aperta);
        s.selezionata = di(s.selezionata);
        s.scelte = s.scelte.iter().filter_map(|&i| nuovo[i]).collect();
        s.ancora = None;
        s.voci.retain(|v| !via.contains(&v.percorso));
        s.ricostruisci(pronte);
        // On a phone a selected photo opens the bar of what is done to it: none, there.
        if s.selezionata.is_none() && !s.righe.is_empty() && !telefono {
            let i = s.righe[riga.min(s.righe.len() - 1)];
            s.scegli(BTreeSet::from([i]), Some(i));
        }
    });
    if con(|s| s.voci.is_empty()) == Some(true) && app.get_cartella_scelta() >= 0 {
        app.set_stato_libreria(StatoLibreria::Vuota);
    }
    app.set_indice_aperto(con(|s| s.riga(s.aperta)).unwrap_or(-1));
    selezione_cambiata(app);
    app.invoke_richiedi_visibili();
}

/// Files went to new places: the folder shown is read again if they came into it, and the index
/// follows.
pub fn arrivate(app: &MainWindow, mosse: &[Mossa]) {
    let qui = (app.get_cartella_scelta() >= 0)
        .then(|| con(|s| s.cartelle.cartelle.get(s.cartelle.scelta).cloned()).flatten())
        .flatten();
    if mosse
        .iter()
        .any(|m| m.a.parent().is_some() && m.a.parent() == qui.as_deref())
    {
        rileggi(app, None);
    } else {
        crate::archivio::aggiorna(app);
    }
}

/// Reads the folder shown (or makes the search) again, with `foto` selected, or the same one.
pub fn rileggi(app: &MainWindow, foto: Option<PathBuf>) {
    let ricerca = app.global::<crate::ui::Archivio>().get_ricerca();
    if app.get_cartella_scelta() < 0 && !ricerca.trim().is_empty() {
        crate::archivio::ripeti(app);
    } else if app.get_in_libreria() {
        let (i, ora) = con(|s| {
            let ora = s.selezionata.map(|i| s.voci[i].percorso.clone());
            (s.cartelle.scelta, ora)
        })
        .unwrap_or_default();
        scegli_con(app, i, foto.or(ora));
    }
    crate::archivio::aggiorna(app);
}

/// What a rating key, button or chip changes.
#[derive(Clone, Debug)]
pub enum Segno {
    /// Stars 0–5.
    Stelle(u8),
    /// Picked, rejected or neither.
    Bandiera(Bandiera),
    /// A colour label (the same label again removes it).
    Etichetta(String),
    /// Keywords to add, separated by commas.
    Parole(String),
    /// The keyword at this place, to take away.
    TogliParola(usize),
    /// The title.
    Titolo(String),
    /// The caption.
    Didascalia(String),
}

/// The photos a mark goes to: the open one in the develop view, with the others selected when
/// they are edited together; in the grid the selected ones. The first is the one shown.
fn bersagli(s: &Stato, in_sviluppo: bool) -> Vec<usize> {
    if let Some(i) = s.sola {
        return vec![i];
    }
    let prima = if in_sviluppo { s.aperta } else { s.selezionata };
    let mut v: Vec<usize> = prima.into_iter().collect();
    if !in_sviluppo || crate::selezione::insieme() {
        v.extend(s.scelte.iter().copied().filter(|i| Some(*i) != prima));
    }
    v
}

/// Makes the change `segno` in the marks of `f`. A label and a keyword follow `prima`, the photo
/// shown: what it had goes from all.
fn marca(f: &mut Sidecar, segno: &Segno, togli_etichetta: bool, parola: Option<&str>) {
    match segno {
        Segno::Stelle(n) => f.valutazione = (*n).min(5),
        Segno::Bandiera(b) => f.bandiera = *b,
        Segno::Etichetta(e) => {
            f.etichetta = if togli_etichetta {
                String::new()
            } else {
                e.clone()
            };
        }
        Segno::Parole(t) => {
            let tutte: Vec<&str> = f
                .parole
                .iter()
                .map(String::as_str)
                .chain(t.split([',', ';']))
                .collect();
            f.parole = segni::pulite(tutte.into_iter());
        }
        Segno::Titolo(t) => t.trim().clone_into(&mut f.titolo),
        Segno::Didascalia(t) => t.trim().clone_into(&mut f.didascalia),
        Segno::TogliParola(_) => {
            if let Some(p) = parola {
                f.parole.retain(|x| x != p);
            }
        }
    }
}

/// Gives a mark to one photo of the grid, whichever are selected.
pub fn segna_una(app: &MainWindow, foto: &Path, segno: Segno) {
    let c_e = con(|s| {
        s.sola = s.voci.iter().position(|v| v.percorso == foto);
        s.sola.is_some()
    });
    if c_e == Some(true) {
        segna(app, segno);
        con(|s| s.sola = None);
    }
}

/// The stars and the flag (1 picked, -1 rejected) of a photo of the grid.
pub fn segni_di(foto: &Path) -> Option<(i32, i32)> {
    con(|s| {
        let v = s.voci.iter().find(|v| v.percorso == foto)?;
        let m = miniatura_vuota(v);
        Some((m.valutazione, m.bandiera))
    })
    .flatten()
}

/// The thumbnail of a photo of the grid, if it is there already.
pub fn miniatura_di(foto: &Path) -> Option<slint::Image> {
    con(|s| {
        let i = s.voci.iter().position(|v| v.percorso == foto)?;
        let m = s.modello.row_data((*s.riga_di.get(i)?)?)?;
        m.pronta.then_some(m.immagine)
    })
    .flatten()
}

/// Rates the photos of [`bersagli`]: their `.kroma` files are written on a worker, the grid and
/// the rating bar follow.
pub fn segna(app: &MainWindow, segno: Segno) {
    let in_sviluppo = !app.get_in_libreria();
    let vuoto = || Sidecar::nuovo(kroma_motore::DevelopSettings::default());
    // The open photo's saved state changes too: its next save keeps the rating.
    let aperta = crate::sviluppo::STATO.with_borrow(|st| {
        let m = st.modifiche.as_ref()?;
        Some((m.percorso.clone(), m.file.clone(), m.sola_lettura))
    });
    let parola = match &segno {
        Segno::TogliParola(i) => parole_mostrate(app).get(*i).map(|(p, _)| p.clone()),
        _ => None,
    };
    let cambiate: Vec<(PathBuf, Sidecar)> = con(|s| {
        let chi = bersagli(s, in_sviluppo);
        let attuale = |s: &Stato, i: usize| {
            let v = &s.voci[i];
            let p = sidecar::percorso(&v.percorso);
            let f = match &aperta {
                Some((a, f, _)) if *a == p => f.clone(),
                _ => v.file.clone().unwrap_or_else(vuoto),
            };
            (p, f)
        };
        let togli = match (&segno, chi.first()) {
            (Segno::Etichetta(e), Some(&i)) => attuale(s, i).1.etichetta == *e,
            _ => false,
        };
        let mut fuori = Vec::with_capacity(chi.len());
        for i in chi {
            let (p, mut f) = attuale(s, i);
            marca(&mut f, &segno, togli, parola.as_deref());
            s.voci[i].file = Some(f.clone());
            s.rinfresca_segni(i);
            fuori.push((p, f));
        }
        fuori
    })
    .unwrap_or_default();
    // A photo opened from outside the library is in none of its folders.
    let mut da_scrivere = cambiate;
    if let Some((p, mut f, sola_lettura)) = aperta {
        let qui = da_scrivere.iter().position(|(x, _)| *x == p);
        if in_sviluppo && qui.is_none() {
            let togli = matches!(&segno, Segno::Etichetta(e) if f.etichetta == *e);
            marca(&mut f, &segno, togli, parola.as_deref());
            da_scrivere.push((p.clone(), f));
        }
        if let Some((_, f)) = da_scrivere.iter().find(|(x, _)| *x == p) {
            crate::sviluppo::STATO.with_borrow_mut(|st| {
                if let Some(m) = st.modifiche.as_mut() {
                    m.file = f.clone();
                }
            });
        }
        if sola_lettura {
            da_scrivere.retain(|(x, _)| *x != p);
        }
    }
    let marchio = matches!(
        segno,
        Segno::Stelle(_) | Segno::Bandiera(_) | Segno::Etichetta(_)
    );
    if !marchio {
        crate::archivio::segna(app, &da_scrivere);
    }
    if da_scrivere.len() == 1 {
        for (p, f) in da_scrivere {
            crate::modifiche::scrivi(app, p, f);
        }
    } else {
        crate::modifiche::scrivi_molti(da_scrivere);
    }
    crate::aptica::vibra(crate::ui::TipoAptico::Scatto);
    mostra_valutazione(app);
    if in_sviluppo && app.get_avanza() && !crate::selezione::insieme() && marchio {
        vicina(app, 1);
    }
}

/// The keywords of the photos marked together, and whether each one has it.
fn parole_mostrate(app: &MainWindow) -> Vec<(String, bool)> {
    let in_sviluppo = !app.get_in_libreria();
    let mut tutte: Vec<(String, usize)> = Vec::new();
    let quante = con(|s| {
        let chi = bersagli(s, in_sviluppo);
        for &i in &chi {
            for p in s.voci[i].file.iter().flat_map(|f| &f.parole) {
                match tutte.iter_mut().find(|(x, _)| x == p) {
                    Some((_, n)) => *n += 1,
                    None => tutte.push((p.clone(), 1)),
                }
            }
        }
        chi.len()
    })
    .unwrap_or(0);
    if quante == 0 && in_sviluppo {
        return crate::sviluppo::STATO.with_borrow(|st| {
            st.modifiche
                .iter()
                .flat_map(|m| m.file.parole.iter().map(|p| (p.clone(), true)))
                .collect()
        });
    }
    tutte.into_iter().map(|(p, n)| (p, n == quante)).collect()
}

/// Shows the open (or selected) photo's marks in the rating bar.
pub fn mostra_valutazione(app: &MainWindow) {
    let in_sviluppo = !app.get_in_libreria();
    let (foto, file) = if in_sviluppo {
        crate::sviluppo::STATO.with_borrow(|st| {
            (
                st.foto.as_ref().map(|f| f.percorso.clone()),
                st.modifiche.as_ref().map(|m| m.file.clone()),
            )
        })
    } else {
        con(|s| {
            let v = s.voci.get(s.selezionata?)?;
            Some((Some(v.percorso.clone()), v.file.clone()))
        })
        .flatten()
        .unwrap_or_default()
    };
    crate::archivio::mostra_scheda(app, foto.as_deref(), &parole_mostrate(app));
    crate::archivio::mostra_testi(app, file.as_ref());
    let (stelle, bandiera, etichetta) = file.map_or((0, 0, String::new()), |f| {
        (
            i32::from(f.valutazione),
            match f.bandiera {
                Bandiera::Nessuna => 0,
                Bandiera::Scelta => 1,
                Bandiera::Scartata => -1,
            },
            f.etichetta,
        )
    });
    app.set_val_stelle(stelle);
    app.set_val_bandiera(bandiera);
    app.set_val_etichetta(etichetta.into());
}

/// Photos of the folder whose `.kroma` files changed outside the develop view. The one open
/// takes its new settings.
pub fn cambiate(app: &MainWindow, file: Vec<(PathBuf, Sidecar)>) {
    let aperta =
        crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
    if let Some((_, f)) = file.iter().find(|(p, _)| Some(p) == aperta.as_ref()) {
        crate::modifiche::riprendi(app, f);
    }
    con(|s| {
        for (p, f) in file {
            if let Some(i) = s.voci.iter().position(|v| v.percorso == p) {
                s.voci[i].file = Some(f);
                s.voci[i].quando = Some(std::time::SystemTime::now());
                s.rinfresca(i);
            }
        }
    });
    app.invoke_richiedi_visibili();
}
