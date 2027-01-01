//! The computers this device is paired with. For each one a thread keeps its folders in step:
//! at once when something changes on either side, and again whenever the computer comes back.
//!
//! A folder opened from the computer has only names here: its photos are fetched the first time
//! they are read, small, and the picture on the screen is developed by the computer from the
//! original while the small one answers the fingers.

use crate::dispositivi::{self, apri, cambia, leggi};
use crate::ui::{Dispositivi, MainWindow};
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::sidecar::Sidecar;
use kroma_motore::unioni::Unione;
use kroma_motore::{DevelopSettings, Finestra, HdrInMemoria, Rgba8, Sopra, copie};
use kroma_rete::canale::{self, Errore};
use kroma_rete::copia::{Collegata, Copia, Modo, Pc, Qui};
use kroma_rete::protocollo::{CartellaPc, Ordine, Pulizia, Sviluppa, Tenuta};
use kroma_rete::{casa, cerca, da_esadecimale};
use slint::ComponentHandle;
use std::collections::{HashMap, HashSet};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

type Esito<T> = Result<T, Errore>;

/// How long after the last change made here it is sent.
const QUIETE: Duration = Duration::from_millis(800);
/// Between two rounds when nothing says there is something new.
const RONDA: Duration = Duration::from_secs(60);

/// How a folder is going.
#[derive(Clone, Debug, Default)]
pub struct StatoCartella {
    pub lavora: bool,
    pub fatte: u32,
    pub tutte: u32,
    /// Bytes a second, while photos come.
    pub al_secondo: u64,
    /// Photos with edits the computer has not got.
    pub mandare: u32,
    /// Photos gone from the computer and kept here.
    pub orfane: u32,
    pub errore: Option<String>,
}

/// How a computer is.
#[derive(Clone, Debug, Default)]
pub struct StatoPc {
    pub collegato: bool,
    /// It does not know this device any more.
    pub rifiutato: bool,
    /// Its folders.
    pub cartelle: Vec<CartellaPc>,
    /// Those kept here, by their name on the line.
    pub di: HashMap<String, StatoCartella>,
}

struct Motore {
    id: String,
    chiave: [u8; 32],
    /// When to look again, sooner than the next round.
    sveglia: Mutex<Option<Instant>>,
    segnale: Condvar,
    basta: AtomicBool,
    /// Lines open and doing nothing.
    libere: Mutex<Vec<Pc>>,
    /// When it was last looked for in vain.
    guasto: Mutex<Option<Instant>>,
    stato: Mutex<StatoPc>,
}

static MOTORI: Mutex<Vec<Arc<Motore>>> = Mutex::new(Vec::new());
/// The folders kept here, for the questions asked often.
static LOCALI: RwLock<Vec<Collegata>> = RwLock::new(Vec::new());
/// Photos edited here since their folder's last round began.
static CAMBIATE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn motore(id: &str) -> Option<Arc<Motore>> {
    apri(&MOTORI).iter().find(|m| m.id == id).cloned()
}

/// Starts a thread for each computer that has none.
pub fn avvia() {
    aggiorna_locali();
    copie::fornitore(prendi);
    let tutti: Vec<(String, [u8; 32])> = leggi(|m| {
        m.computer
            .iter()
            .filter_map(|c| Some((c.id(), da_esadecimale(&c.chiave)?)))
            .collect()
    });
    let mut motori = apri(&MOTORI);
    for (id, chiave) in tutti {
        if motori.iter().any(|m| m.id == id) {
            continue;
        }
        let m = Arc::new(Motore {
            id,
            chiave,
            sveglia: Mutex::new(None),
            segnale: Condvar::new(),
            basta: AtomicBool::new(false),
            libere: Mutex::default(),
            guasto: Mutex::new(None),
            stato: Mutex::default(),
        });
        motori.push(m.clone());
        let _ = std::thread::Builder::new()
            .name("kroma-computer".into())
            .spawn(move || m.vivi());
    }
}

/// The computer `id` is not this device's any more.
pub fn lascia(id: &str) {
    apri(&MOTORI).retain(|m| {
        if m.id == id {
            m.basta.store(true, Ordering::SeqCst);
            m.segnale.notify_all();
        }
        m.id != id
    });
}

fn aggiorna_locali() {
    let v = leggi(|m| m.cartelle.iter().map(|c| c.c.clone()).collect());
    *LOCALI.write().unwrap_or_else(PoisonError::into_inner) = v;
}

/// The folders kept here changed: the threads look at them again now.
pub fn rileggi() {
    aggiorna_locali();
    sveglia_tutti();
}

/// Every computer is looked at now.
pub fn sveglia_tutti() {
    for m in apri(&MOTORI).iter() {
        *apri(&m.guasto) = None;
        m.sveglia(Duration::ZERO);
    }
}

/// How the computer `id` is.
pub fn stato(id: &str) -> StatoPc {
    motore(id).map_or_else(StatoPc::default, |m| apri(&m.stato).clone())
}

/// The folders to show of the computer `id`: its own, or while it is away those kept here.
pub fn cartelle_di(id: &str, s: &StatoPc) -> Vec<CartellaPc> {
    let mut v = s.cartelle.clone();
    leggi(|m| {
        for c in m.cartelle.iter().filter(|c| c.c.pc == id) {
            if !v.iter().any(|x| x.id == c.c.cartella) {
                let st = s.di.get(&c.c.cartella).cloned().unwrap_or_default();
                v.push(CartellaPc {
                    id: c.c.cartella.clone(),
                    nome: c.c.nome.clone(),
                    foto: st.tutte,
                    byte: 0,
                    ridotti: 0,
                });
            }
        }
    });
    v
}

/// The name of a computer's folder.
pub fn nome_di(id: &str, cartella: &str) -> String {
    stato(id)
        .cartelle
        .into_iter()
        .find(|c| c.id == cartella)
        .map_or_else(|| "Kroma".into(), |c| c.nome)
}

/// The folder kept here that has `p`, and the photo's place in it.
fn dove(p: &Path) -> Option<(Collegata, String)> {
    let l = LOCALI.read().unwrap_or_else(PoisonError::into_inner);
    let c = l.iter().find(|c| p.starts_with(&c.locale))?;
    Some((c.clone(), casa::posto(&c.locale, p)?))
}

/// Whether `p` is in a folder opened from the computer.
pub fn al_volo(p: &Path) -> bool {
    dove(p).is_some_and(|(c, _)| c.modo == Modo::AlVolo)
}

/// Whether the photo here is less than the one on the computer.
pub fn ridotta(p: &Path) -> bool {
    dove(p).is_some_and(|(c, _)| {
        c.modo == Modo::AlVolo
            || c.modo == Modo::Ridotti && kroma_motore::ridotta::e_file_ridotto(&copie::vero(p))
    })
}

/// Whether `p` is another device's folder, or something in it.
pub fn collegata(p: &Path) -> bool {
    let l = LOCALI.read().unwrap_or_else(PoisonError::into_inner);
    l.iter().any(|c| p.starts_with(&c.locale))
}

fn collegato(c: &Collegata) -> bool {
    motore(&c.pc).is_some_and(|m| apri(&m.stato).collegato)
}

/// Who takes the noise out of a photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chi {
    Qui,
    Computer,
    /// The computer, which is away.
    Assente,
}

/// Who takes the noise out of `p` as `s` asks: the computer, when it is there or has more of the
/// photo than this device.
pub fn chi_pulisce(p: &Path, s: &DevelopSettings) -> Chi {
    let Some((c, _)) = dove(&copie::vero(p)) else {
        return Chi::Qui;
    };
    match (ridotta(p), collegato(&c)) {
        (true, false) => Chi::Assente,
        (false, false) => Chi::Qui,
        (false, true) if kroma_motore::pulito::pronta(p, s) => Chi::Qui,
        (_, true) => Chi::Computer,
    }
}

/// Whether the picture of `p` with `s` is asked of the computer: what is here is less.
pub fn sviluppa_lui(p: &Path, s: &DevelopSettings) -> bool {
    al_volo(p) || kroma_motore::pulito::quanto(s) > 0.0 && chi_pulisce(p, s) == Chi::Computer
}

/// Asks the computer that has `p` something about it, when it is there.
fn su<R>(p: &Path, f: &mut dyn FnMut(&mut Pc, &Collegata, &str) -> Esito<R>) -> Option<Esito<R>> {
    let (c, posto) = dove(&copie::vero(p)).filter(|(c, _)| collegato(c))?;
    let m = motore(&c.pc)?;
    Some(m.con(&mut |pc| f(pc, &c, &posto)))
}

/// Lets the computer's networks look at `p`; `None` when this device has to.
pub fn cerca(p: &Path, s: &DevelopSettings, r: &Ricerca) -> Option<Trovato> {
    match su(p, &mut |pc, c, posto| {
        pc.cerca(&c.cartella, posto, s, r, &|_| true)
    })? {
        Ok(t) => Some(t),
        Err(e) => {
            avviso!("the computer did not look at the photo: {e}");
            None
        }
    }
}

/// The picture of `p` with `s` within `lato`, from the computer, when what is here is less than
/// that. Slow: on a worker.
pub fn sviluppata(p: &Path, s: &DevelopSettings, lato: u32) -> Option<Rgba8> {
    if !ridotta(p) {
        return None;
    }
    su(p, &mut |pc, c, posto| {
        pc.sviluppa(Sviluppa {
            cartella: c.cartella.clone(),
            foto: posto.to_owned(),
            impostazioni: s.clone(),
            misura: (lato, lato),
            finestra: None,
            sopra: Sopra::default(),
            hdr: false,
            svelta: false,
        })
    })?
    .inspect_err(|e| avviso!("the computer did not develop the photo: {e}"))
    .ok()
    .map(|(i, _)| i)
}

/// Lets the computer make one of `foto`, whose originals it has: where the new photo will be
/// here, once it has come. `None` when it is for this device.
pub fn unisci(
    foto: &[PathBuf],
    tipo: Unione,
    va: &dyn Fn(f32) -> bool,
) -> Option<Result<PathBuf, String>> {
    let prima = foto.first().filter(|_| foto.iter().any(|p| ridotta(p)))?;
    let (c, _) = dove(&copie::vero(prima))?;
    let posti = foto
        .iter()
        .map(|p| {
            let (altra, posto) = dove(&copie::vero(p))?;
            (altra.cartella == c.cartella && altra.pc == c.pc).then_some(posto)
        })
        .collect::<Option<Vec<_>>>()?;
    let r = su(prima, &mut |pc, c, _| {
        pc.unisci(&c.cartella, posti.clone(), tipo, va)
    })?;
    match r {
        Ok(posto) => {
            sveglia_tutti();
            Some(Ok(c.locale.join(posto)))
        }
        // An older Kroma there: of what is here, then.
        Err(Errore::Protocollo(e)) if e.starts_with("unknown variant") => None,
        Err(e) => Some(Err(e.to_string())),
    }
}

/// Lets the computer clean `p`, or does what `ordine` says: how it is going. An error says
/// whether the computer's Kroma is too old for it; else it is away.
pub fn pulisci(
    p: &Path,
    s: &DevelopSettings,
    guardata: (f64, f64),
    ordine: Ordine,
) -> Result<Pulizia, bool> {
    su(p, &mut |pc, c, posto| {
        pc.pulisci(&c.cartella, posto, s, guardata, ordine)
    })
    .ok_or(false)?
    .map_err(|e| {
        avviso!("the computer does not clean the photo: {e}");
        matches!(&e, Errore::Protocollo(e) if e.starts_with("unknown variant"))
    })
}

/// The edits of `kroma` were just saved here: the computer hears of them soon.
pub fn cambiata(kroma: &Path) {
    let foto = kroma.with_extension("");
    let Some((c, _)) = dove(&foto) else { return };
    apri(&CAMBIATE).get_or_insert_default().insert(foto);
    if let Some(m) = motore(&c.pc) {
        *apri(&m.sveglia) = Some(Instant::now() + QUIETE);
        m.segnale.notify_all();
    }
}

impl Motore {
    fn sveglia(&self, tra: Duration) {
        let quando = Instant::now() + tra;
        let mut s = apri(&self.sveglia);
        if s.is_none_or(|q| q > quando) {
            *s = Some(quando);
        }
        drop(s);
        self.segnale.notify_all();
    }

    /// Waits for a wake-up, or `al_massimo`.
    fn attendi(&self, al_massimo: Duration) {
        let fine = Instant::now() + al_massimo;
        let mut s = apri(&self.sveglia);
        loop {
            let ora = Instant::now();
            let fino = s.map_or(fine, |q| q.min(fine));
            if fino <= ora || self.basta.load(Ordering::SeqCst) {
                *s = None;
                return;
            }
            s = self
                .segnale
                .wait_timeout(s, fino - ora)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Opens a line: where the computer was the last time, else where it is found.
    fn collega(&self) -> Esito<Pc> {
        let k = dispositivi::chiavi().ok_or(Errore::Rifiutato)?;
        let noti = leggi(|m| {
            m.computer
                .iter()
                .find(|c| c.id() == self.id)
                .map(|c| c.indirizzi.clone())
        })
        .ok_or(Errore::Rifiutato)?;
        let mio = dispositivi::nome();
        let mut errore = Errore::Annullato;
        for a in noti.iter().take(4) {
            match canale::collega(*a, k, &self.chiave).and_then(|c| Pc::nuovo(c, &mio)) {
                Ok(pc) => return Ok(self.trovato(pc, *a)),
                Err(e) => errore = e,
            }
        }
        let v = cerca::chiama(Duration::from_millis(1800), &|t| {
            t.iter().any(|t| t.id == self.id)
        });
        if let Some(t) = v.into_iter().find(|t| t.id == self.id) {
            match canale::collega(t.indirizzo, k, &self.chiave).and_then(|c| Pc::nuovo(c, &mio)) {
                Ok(pc) => return Ok(self.trovato(pc, t.indirizzo)),
                Err(e) => errore = e,
            }
        } else if matches!(errore, Errore::Rifiutato) {
            // Another computer has its address now: it is only away.
            errore = Errore::Io(std::io::ErrorKind::HostUnreachable.into());
        }
        Err(errore)
    }

    fn trovato(&self, pc: Pc, a: std::net::SocketAddr) -> Pc {
        *apri(&self.guasto) = None;
        let nuovo = leggi(|m| {
            m.computer.iter().any(|c| {
                c.id() == self.id && (c.nome != pc.nome || c.indirizzi.first() != Some(&a))
            })
        });
        if nuovo {
            cambia(|m| {
                if let Some(c) = m.computer.iter_mut().find(|c| c.id() == self.id) {
                    c.nome.clone_from(&pc.nome);
                    c.indirizzi.retain(|x| *x != a);
                    c.indirizzi.insert(0, a);
                    c.indirizzi.truncate(4);
                }
            });
        }
        pc
    }

    /// Asks something on a line that is free, or a new one.
    fn con<R>(&self, f: &mut dyn FnMut(&mut Pc) -> Esito<R>) -> Esito<R> {
        // A line kept may have been cut meanwhile.
        while let Some(mut pc) = { apri(&self.libere).pop() } {
            match f(&mut pc) {
                Err(Errore::Io(_) | Errore::Rifiutato) => {}
                r => {
                    self.rendi(pc);
                    return r;
                }
            }
        }
        if apri(&self.guasto).is_some_and(|g| g.elapsed() < Duration::from_secs(4)) {
            return Err(Errore::Io(std::io::ErrorKind::NotConnected.into()));
        }
        let mut pc = self.collega().inspect_err(|_| {
            *apri(&self.guasto) = Some(Instant::now());
        })?;
        let r = f(&mut pc);
        if !matches!(r, Err(Errore::Io(_) | Errore::Rifiutato)) {
            self.rendi(pc);
        }
        r
    }

    fn rendi(&self, pc: Pc) {
        let mut l = apri(&self.libere);
        if l.len() < 4 {
            l.push(pc);
        }
    }

    /// The thread's life.
    fn vivi(self: Arc<Self>) {
        let mut pausa = 5;
        while !self.basta.load(Ordering::SeqCst) {
            match self.collega() {
                Ok(pc) => {
                    pausa = 5;
                    self.presente(true);
                    let e = self.lavora(pc).err();
                    if let Some(e) = &e {
                        avviso!("the line with the computer closed: {e}");
                    }
                    apri(&self.libere).clear();
                    if self.basta.load(Ordering::SeqCst) {
                        return;
                    }
                    apri(&self.stato).rifiutato = matches!(e, Some(Errore::Rifiutato));
                    self.presente(false);
                    self.attendi(Duration::from_secs(1));
                }
                Err(e) => {
                    *apri(&self.guasto) = Some(Instant::now());
                    let r = matches!(e, Errore::Rifiutato);
                    let prima = std::mem::replace(&mut apri(&self.stato).rifiutato, r);
                    if prima != r {
                        dispositivi::cambiato();
                    }
                    self.conta();
                    // Whoever looks at the page is waiting for it.
                    let quanto = if dispositivi::pagina_aperta() {
                        2
                    } else {
                        pausa
                    };
                    self.attendi(Duration::from_secs(quanto));
                    pausa = (pausa * 2).min(12);
                }
            }
        }
    }

    /// How many edits wait for the computer, while it is away.
    fn conta(&self) {
        let Some(stati) = dispositivi::dir().map(|d| d.join("collegate")) else {
            return;
        };
        let mie: Vec<Collegata> = leggi(|m| {
            m.cartelle
                .iter()
                .filter(|c| c.c.pc == self.id)
                .map(|c| c.c.clone())
                .collect()
        });
        for c in mie {
            let n = Copia::apri(c.clone(), &stati).da_mandare();
            let ora = apri(&self.stato).di.get(&c.cartella).map(|s| s.mandare);
            if ora.unwrap_or(0) != n {
                self.segna(&c.cartella, |s| s.mandare = n);
            }
        }
    }

    fn presente(&self, si: bool) {
        {
            let mut s = apri(&self.stato);
            s.collegato = si;
            if si {
                s.rifiutato = false;
            }
            for c in s.di.values_mut() {
                c.lavora = false;
                c.al_secondo = 0;
            }
        }
        dispositivi::cambiato();
        dispositivi::sulla_finestra(move |app| {
            // What could not be asked for while it was away.
            if si {
                crate::libreria::riprova(&app);
            }
            let aperta =
                crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
            if aperta.is_some_and(|p| collegata(&p)) {
                crate::pulito::riprova(&app);
                if si {
                    crate::sviluppo::rifai();
                }
                app.window().request_redraw();
            }
        });
    }

    /// Rounds over the folders, for as long as the line holds.
    fn lavora(self: &Arc<Self>, mut pc: Pc) -> Esito<()> {
        let mut guardia: Option<TcpStream> = None;
        let r = self.giri(&mut pc, &mut guardia);
        if let Some(g) = guardia {
            let _ = g.shutdown(std::net::Shutdown::Both);
        }
        r
    }

    fn giri(self: &Arc<Self>, pc: &mut Pc, guardia: &mut Option<TcpStream>) -> Esito<()> {
        let stati = dispositivi::dir()
            .ok_or(Errore::Rifiutato)?
            .join("collegate");
        while !self.basta.load(Ordering::SeqCst) {
            let elenco = pc.cartelle()?;
            {
                let mut s = apri(&self.stato);
                s.cartelle = elenco;
            }
            dispositivi::cambiato();
            let mie: Vec<_> = leggi(|m| {
                m.cartelle
                    .iter()
                    .filter(|c| c.c.pc == self.id)
                    .cloned()
                    .collect()
            });
            let ids: Vec<String> = mie.iter().map(|c| c.c.cartella.clone()).collect();
            // From before the round: what changes during it is seen after it.
            let segno = if ids.is_empty() {
                String::new()
            } else {
                pc.attendi(ids.clone(), String::new())?
            };
            for c in &mie {
                if c.finire {
                    self.termina(pc, c, &stati)?;
                } else {
                    self.un_giro(pc, &c.c, &stati)?;
                }
                if self.basta.load(Ordering::SeqCst) {
                    return Ok(());
                }
            }
            if self.dice_cosa_tiene(pc)? {
                continue;
            }
            if let Some(g) = guardia.take() {
                let _ = g.shutdown(std::net::Shutdown::Both);
            }
            if !ids.is_empty() {
                *guardia = self.guarda(ids, segno);
            }
            self.attendi(RONDA);
        }
        Ok(())
    }

    /// Listens on a line of its own until the computer has something new.
    fn guarda(self: &Arc<Self>, ids: Vec<String>, segno: String) -> Option<TcpStream> {
        let mut pc = self.collega().ok()?;
        let gancio = pc.canale().gancio().ok();
        let io = self.clone();
        let _ = std::thread::Builder::new()
            .name("kroma-ascolto".into())
            .spawn(move || {
                while let Ok(s) = pc.attendi(ids.clone(), segno.clone()) {
                    if s != segno {
                        io.sveglia(Duration::ZERO);
                        return;
                    }
                }
            });
        gancio
    }

    /// Tells what is kept here; whether something of it is to end.
    fn dice_cosa_tiene(&self, pc: &mut Pc) -> Esito<bool> {
        let tenute = {
            let s = apri(&self.stato);
            leggi(|m| {
                m.cartelle
                    .iter()
                    .filter(|c| c.c.pc == self.id && c.c.modo != Modo::AlVolo)
                    .map(|c| {
                        let st = s.di.get(&c.c.cartella).cloned().unwrap_or_default();
                        Tenuta {
                            cartella: c.c.cartella.clone(),
                            ridotti: c.c.modo == Modo::Ridotti,
                            fatte: st.fatte,
                            tutte: st.tutte,
                        }
                    })
                    .collect::<Vec<_>>()
            })
        };
        let via = pc.tengo(tenute)?;
        let da_finire = leggi(|m| {
            m.cartelle
                .iter()
                .any(|c| c.c.pc == self.id && !c.finire && via.contains(&c.c.cartella))
        });
        if da_finire {
            cambia(|m| {
                for c in &mut m.cartelle {
                    if c.c.pc == self.id && via.contains(&c.c.cartella) {
                        (c.finire, c.poi) = (true, None);
                    }
                }
            });
        }
        Ok(da_finire)
    }

    fn segna(&self, cartella: &str, f: impl FnOnce(&mut StatoCartella)) {
        f(apri(&self.stato).di.entry(cartella.to_owned()).or_default());
        dispositivi::cambiato();
    }

    fn un_giro(&self, pc: &mut Pc, c: &Collegata, stati: &Path) -> Esito<()> {
        let prima = {
            let mut tutte = apri(&CAMBIATE);
            let v = tutte.get_or_insert_default();
            let prima: Vec<PathBuf> = v
                .iter()
                .filter(|p| p.starts_with(&c.locale))
                .cloned()
                .collect();
            prima
        };
        self.segna(&c.cartella, |s| s.lavora = true);
        let mut copia = Copia::apri(c.clone(), stati);
        let qui = Banco::nuovo(self, &c.cartella, Some(c.clone()));
        let r = copia.giro(pc, &|| self.collega(), &qui);
        let mandare = copia.da_mandare();
        let (fatto, errore) = match r {
            Ok(f) => (f, None),
            Err(e) => {
                self.segna(&c.cartella, |s| {
                    s.lavora = false;
                    s.mandare = mandare;
                });
                return Err(e);
            }
        };
        if errore.is_none() && mandare == 0 && fatto.restano == 0 {
            let mut v = apri(&CAMBIATE);
            for p in prima {
                v.get_or_insert_default().remove(&p);
            }
        }
        self.segna(&c.cartella, |s| {
            *s = StatoCartella {
                fatte: fatto.fatte,
                tutte: fatto.tutte,
                mandare,
                orfane: fatto.orfane,
                errore: errore.or(fatto.errore),
                ..StatoCartella::default()
            };
        });
        if fatto.mosse || !fatto.cambiate.is_empty() {
            let c = c.locale.clone();
            dispositivi::sulla_finestra(move |app| {
                crate::archivio::aggiorna(&app);
                crate::libreria::riprova(&app);
                crate::sorveglia::guarda_ora(&c);
            });
        }
        if fatto.restano > 0 {
            // Edited again meanwhile: another look soon.
            self.sveglia(Duration::from_secs(3));
        }
        Ok(())
    }

    /// Ends a folder: when all of it is on the computer it goes from here.
    fn termina(&self, pc: &mut Pc, c: &dispositivi::Cartella, stati: &Path) -> Esito<()> {
        self.segna(&c.c.cartella, |s| s.lavora = true);
        crate::modifiche::attendi();
        let mut copia = Copia::apri(c.c.clone(), stati);
        let qui = Banco::nuovo(self, &c.c.cartella, None);
        match copia.finisci(pc, &qui) {
            Ok(restano) => {
                if restano > 0 {
                    avviso!("{restano} files were not the computer's: they stay");
                }
                finita(&c.c, restano > 0);
                apri(&self.stato).di.remove(&c.c.cartella);
                if let Some(modo) = c.poi {
                    let c = c.c.clone();
                    dispositivi::sulla_finestra(move |app| {
                        dispositivi::inizia(&app, &c.pc, &c.cartella, &c.nome, modo);
                    });
                }
                Ok(())
            }
            Err(Errore::Protocollo(e)) => {
                self.segna(&c.c.cartella, |s| {
                    s.lavora = false;
                    s.errore = Some(e);
                    s.mandare = copia.da_mandare();
                });
                self.sveglia(Duration::from_secs(10));
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

/// The folder `c` is kept no more: it leaves the library, unless there are files of the user's.
fn finita(c: &Collegata, resta: bool) {
    cambia(|m| {
        m.cartelle.retain(|x| x.c.chiave() != c.chiave());
        m.conflitti.retain(|p| !p.starts_with(&c.locale));
    });
    aggiorna_locali();
    if let Some(v) = apri(&CAMBIATE).as_mut() {
        v.retain(|p| !p.starts_with(&c.locale));
    }
    let locale = c.locale.clone();
    dispositivi::sulla_finestra(move |app| {
        dispositivi::lascia_aperta(&app, &locale);
        if resta {
            crate::libreria::cartelle_nuove(&app);
        } else {
            crate::libreria::rimuovi_questa(&app, &locale);
        }
        crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
        dispositivi::mostra(&app);
    });
}

/// Deletes the folder from here without the computer: the edits not sent are lost.
pub fn abbandona(app: &MainWindow, c: &Collegata) {
    let Some(stati) = dispositivi::dir().map(|d| d.join("collegate")) else {
        return;
    };
    dispositivi::lascia_aperta(app, &c.locale);
    let c = c.clone();
    std::thread::spawn(move || {
        crate::modifiche::attendi();
        let restano = Copia::apri(c.clone(), &stati).abbandona();
        finita(&c, restano > 0);
    });
}

/// What a round needs of the app.
struct Banco<'a> {
    m: &'a Motore,
    cartella: &'a str,
    /// The folder as it was when the round began: when it is another, the round stops.
    com_era: Option<Collegata>,
    byte: AtomicU64,
    da: Mutex<Instant>,
}

impl<'a> Banco<'a> {
    fn nuovo(m: &'a Motore, cartella: &'a str, com_era: Option<Collegata>) -> Self {
        Self {
            m,
            cartella,
            com_era,
            byte: AtomicU64::new(0),
            da: Mutex::new(Instant::now()),
        }
    }
}

impl Qui for Banco<'_> {
    fn e_foto(&self, p: &Path) -> bool {
        crate::libreria::e_foto(p)
    }

    fn nome(&self) -> String {
        dispositivi::nome()
    }

    fn scrivi(&self, foto: &Path, su: Option<&str>, file: Sidecar) -> Result<bool, String> {
        dispositivi::scrivi_qui(foto, su, file, false)
    }

    fn avanza(&self, fatte: u32, tutte: u32, byte: u64) {
        let gia = self.byte.fetch_add(byte, Ordering::Relaxed) + byte;
        let mut da = apri(&self.da);
        let passati = da.elapsed();
        let velocita = (passati > Duration::from_millis(900)).then(|| {
            self.byte.store(0, Ordering::Relaxed);
            *da = Instant::now();
            (gia as f64 / passati.as_secs_f64()) as u64
        });
        drop(da);
        self.m.segna(self.cartella, |s| {
            s.lavora = true;
            if tutte > 0 {
                (s.fatte, s.tutte) = (fatte, tutte);
            }
            if let Some(v) = velocita {
                s.al_secondo = v;
            }
        });
    }

    fn basta(&self) -> bool {
        if self.m.basta.load(Ordering::SeqCst) {
            return true;
        }
        self.com_era
            .as_ref()
            .is_some_and(|c| !leggi(|m| m.cartelle.iter().any(|x| x.c == *c && !x.finire)))
    }
}

/// Fetches a photo whose file here is empty.
fn prendi(p: &Path) -> std::io::Result<Vec<u8>> {
    /// Photos on their way.
    static IN_CORSO: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static ARRIVATA: Condvar = Condvar::new();
    let Some((c, posto)) = dove(p).filter(|(c, _)| c.modo == Modo::AlVolo) else {
        return Ok(Vec::new());
    };
    let mut v = apri(&IN_CORSO);
    while v.iter().any(|x| x == p) {
        v = ARRIVATA.wait(v).unwrap_or_else(PoisonError::into_inner);
    }
    let gia = std::fs::read(p)?;
    if !gia.is_empty() {
        return Ok(gia);
    }
    v.push(p.to_path_buf());
    drop(v);
    let r = motore(&c.pc)
        .ok_or(Errore::Rifiutato)
        .and_then(|m| m.con(&mut |pc| kroma_rete::copia::al_volo(&c, pc, &posto)));
    apri(&IN_CORSO).retain(|x| x != p);
    ARRIVATA.notify_all();
    r.map_err(|e| match e {
        Errore::Io(e) => e,
        e => std::io::Error::other(e.to_string()),
    })
}

/// Whether what `s` erased from `p`, or the sky it puts, is still to be worked out here.
pub fn da_cercare(p: &Path, s: &DevelopSettings) -> bool {
    !kroma_motore::cancella::pronta(p, s) || !kroma_motore::cielo::pronto(p, s)
}

/// The small picture of a photo of the computer's that is not here yet, or whose edits need what
/// only the computer has worked out. The outer `None`: it is to be made here, as any other.
pub fn miniatura(p: &Path, s: Option<&DevelopSettings>, lato: u32) -> Option<Option<Rgba8>> {
    let (c, posto) = dove(p)?;
    let vero = copie::vero(p);
    let qui = std::fs::metadata(&vero).map_or(0, |m| m.len()) > 0;
    if qui && !s.is_some_and(|s| da_cercare(p, s)) || !qui && c.modo != Modo::AlVolo {
        return None;
    }
    let Some(m) = motore(&c.pc) else {
        return if qui { None } else { Some(None) };
    };
    // Edits the computer has not got yet go with the question.
    let mie = apri(&CAMBIATE).as_ref().is_some_and(|v| v.contains(p));
    let r = match s.filter(|_| mie || qui) {
        Some(s) => {
            let posto = casa::posto(&c.locale, &vero)?;
            m.con(&mut |pc| {
                pc.sviluppa(Sviluppa {
                    cartella: c.cartella.clone(),
                    foto: posto.clone(),
                    impostazioni: s.clone(),
                    misura: (lato, lato),
                    finestra: None,
                    sopra: Sopra::default(),
                    hdr: false,
                    svelta: true,
                })
                .map(|r| r.0)
            })
        }
        None => m.con(&mut |pc| pc.miniatura(&c.cartella, &posto)),
    };
    match r {
        Err(_) if qui => None,
        r => Some(r.ok()),
    }
}

/// How a photo was exported.
pub enum Esportata {
    /// By the computer, from its original.
    Li,
    /// It is not one of a computer's, or its original is here.
    Qui,
    /// The computer is away.
    Assente,
}

/// Exports a photo on the computer that has its original, into the file `nome` gives.
pub fn esporta(
    p: &Path,
    s: &DevelopSettings,
    o: &kroma_motore::esporta::Opzioni,
    dest: &Path,
    avanza: &dyn Fn(f32) -> bool,
) -> Result<Esportata, String> {
    let vero = copie::vero(p);
    let sua =
        ridotta(p) || kroma_motore::pulito::quanto(s) > 0.0 && chi_pulisce(p, s) == Chi::Computer;
    let Some((c, posto)) = dove(&vero).filter(|_| sua) else {
        return Ok(Esportata::Qui);
    };
    let Some(m) = motore(&c.pc) else {
        return Ok(Esportata::Assente);
    };
    match m.con(&mut |pc| pc.esporta(&c.cartella, &posto, s, o, dest, avanza)) {
        Ok(()) => Ok(Esportata::Li),
        Err(Errore::Annullato) => Err("stopped".into()),
        Err(Errore::Protocollo(e)) => Err(e),
        Err(_) => Ok(Esportata::Assente),
    }
}

/// A picture asked of the computer.
pub struct Chiesta {
    pub foto: PathBuf,
    pub impostazioni: DevelopSettings,
    pub misura: (u32, u32),
    pub finestra: Option<Finestra>,
    pub sopra: Sopra,
    pub hdr: bool,
    /// It is for the loupe.
    pub lente: bool,
    /// What becomes of it.
    pub poi: Box<dyn FnOnce(Rgba8, Option<HdrInMemoria>, f64) + Send>,
}

/// The newest picture wanted: of the whole photo, of the part in view, and of the loupe.
static CHIESTE: Mutex<[Option<Chiesta>; 3]> = Mutex::new([None, None, None]);
static CHIESTA: Condvar = Condvar::new();

/// Tells the develop view where its picture comes from: 0 here, 1 being asked, 2 the computer,
/// 3 the computer is away.
pub fn vista(n: i32) {
    dispositivi::sulla_finestra(move |app| app.global::<Dispositivi>().set_vista(n));
}

/// Asks the computer for a picture: only the newest is made.
pub fn sviluppa(c: Chiesta) {
    static UNA: std::sync::Once = std::sync::Once::new();
    UNA.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("kroma-lontano".into())
            .spawn(sviluppatore);
    });
    let i = if c.lente {
        2
    } else {
        usize::from(c.finestra.is_some())
    };
    apri(&CHIESTE)[i] = Some(c);
    CHIESTA.notify_all();
}

/// While a control moves there is no point in asking: the picture made here is on the screen.
const POSA: Duration = Duration::from_millis(70);

fn sviluppatore() {
    // The computer keeps the photo open on this line.
    let mut linee: HashMap<String, Pc> = HashMap::new();
    loop {
        let mut v = apri(&CHIESTE);
        while v.iter().all(Option::is_none) {
            v = CHIESTA.wait(v).unwrap_or_else(PoisonError::into_inner);
        }
        // Until nothing new comes for a moment.
        loop {
            let (n, r) = CHIESTA
                .wait_timeout(v, POSA)
                .unwrap_or_else(PoisonError::into_inner);
            v = n;
            if r.timed_out() {
                break;
            }
        }
        let Some(q) = v[1].take().or_else(|| v[0].take()).or_else(|| v[2].take()) else {
            continue;
        };
        drop(v);
        let vero = copie::vero(&q.foto).into_owned();
        let Some((c, posto)) = dove(&vero) else {
            continue;
        };
        let Some(m) = motore(&c.pc) else { continue };
        vista(1);
        let inizio = Instant::now();
        let s = Sviluppa {
            cartella: c.cartella.clone(),
            foto: posto,
            impostazioni: q.impostazioni,
            misura: q.misura,
            finestra: q.finestra,
            sopra: q.sopra,
            hdr: q.hdr,
            svelta: false,
        };
        let mut esito = Err(Errore::Annullato);
        // A line kept from before may be cut: then a new one.
        for _ in 0..2 {
            let gia = linee.remove(&c.pc);
            let nuova = gia.is_none();
            let pc = match gia {
                Some(pc) => Ok(pc),
                None if apri(&m.guasto).is_some_and(|g| g.elapsed() < Duration::from_secs(4)) => {
                    Err(Errore::Io(std::io::ErrorKind::NotConnected.into()))
                }
                None => m.collega(),
            };
            esito = pc.and_then(|mut pc| {
                let r = pc.sviluppa(s.clone());
                if !matches!(r, Err(Errore::Io(_) | Errore::Rifiutato)) {
                    linee.insert(c.pc.clone(), pc);
                }
                r
            });
            if nuova || !matches!(esito, Err(Errore::Io(_))) {
                break;
            }
        }
        match esito {
            Ok((img, hdr)) => {
                (q.poi)(img, hdr, inizio.elapsed().as_secs_f64() * 1000.0);
                vista(2);
            }
            Err(e) => {
                avviso!("the computer did not develop the photo: {e}");
                vista(3);
            }
        }
    }
}
