//! The computer's side: it answers the paired devices about the folders of its library, and
//! nothing else on its disk.

use crate::canale::{Canale, Chiavi, Errore, Portiere, rispondi};
use crate::protocollo::{
    ATTESA, CartellaPc, Domanda, FotoPc, Ordine, PEZZO, Pulizia, Risposta, Sviluppa, Tenuta,
    VERSIONE, ascolta, impronta,
};
use kroma_motore::intelligenti::{self, Vista};
use kroma_motore::pulito::{self, Avanzamento, Metodo};
use kroma_motore::ricerca::{self, Ricerca, Trovato};
use kroma_motore::sidecar::{self, Sidecar};
use kroma_motore::{
    DevelopSettings, Foto, Rgba8, StageCache, cancella, copie, esporta, ridotta, risorse, segni,
};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A file this long is worth reducing even when it is not a RAW.
const GRANDE: u64 = 40 << 20;
/// What a reduced photo weighs, more or less.
const PESO_RIDOTTA: u64 = 3 << 20;
/// Room for the reduced photos kept here.
const SPAZIO: u64 = 3 << 30;
/// How long an answer waits for what was started on the side.
const TURNO: Duration = Duration::from_millis(700);
/// Enough stack for the deepest network, whatever the system gives by default.
const PILA: usize = 16 << 20;
/// Files a decoder does not make a RAW of.
const COMUNI: [&str; 14] = [
    "jpg", "jpeg", "jpe", "png", "tif", "tiff", "webp", "heic", "heif", "avif", "jxl", "psd",
    "bmp", "gif",
];

/// What the app does for the other devices.
pub trait Casa: Portiere + Send + Sync {
    /// The folders of the library.
    fn cartelle(&self) -> Vec<PathBuf>;
    /// Whether a file is a photo, by its name.
    fn e_foto(&self, p: &Path) -> bool;
    /// A small picture of a photo as it is edited.
    fn miniatura(&self, foto: &Path) -> Option<Rgba8>;
    /// Writes a photo's edits if those it has now have the print `su`; `false` when they do not.
    fn scrivi(&self, foto: &Path, su: Option<&str>, file: Sidecar) -> Result<bool, String>;
    /// A device says what it keeps; the answer is what it should stop keeping.
    fn tiene(&self, chi: &[u8; 32], cosa: Vec<Tenuta>) -> Vec<String>;
    /// A device opened a line, or closed one.
    fn collegato(&self, chi: &[u8; 32], nome: &str, si: bool);
}

/// Writes a photo's edits on the disk if those there have the print `su`: what [`Casa::scrivi`]
/// does when no window has the photo open.
pub fn scrivi_su(foto: &Path, su: Option<&str>, file: &Sidecar) -> Result<bool, String> {
    let ora = segni::leggi(foto).map_err(|e| e.to_string())?;
    if ora.as_ref().map(impronta).as_deref() != su {
        return Ok(false);
    }
    let mut file = file.clone();
    file.xmp = ora.and_then(|o| o.xmp);
    sidecar::scrivi(&sidecar::percorso(foto), &file).map_err(|e| e.to_string())?;
    Ok(true)
}

/// What a folder is asked for by.
#[must_use]
pub fn id_cartella(p: &Path) -> String {
    crate::id_di(p.to_string_lossy().as_bytes())
}

/// `foto` in the folder `da`, as it is said on the line.
#[must_use]
pub fn posto(da: &Path, foto: &Path) -> Option<String> {
    let v: Option<Vec<&str>> = foto
        .strip_prefix(da)
        .ok()?
        .components()
        .map(|c| match c {
            Component::Normal(n) => n.to_str(),
            _ => None,
        })
        .collect();
    v.filter(|v| !v.is_empty()).map(|v| v.join("/"))
}

/// The folder what is exported goes to, beside the photos.
pub const ESPORTATE: &str = "Kroma export";

/// Whether `foto` in the folder `da` is one of its photos: not something made from them.
#[must_use]
pub(crate) fn viaggia(da: &Path, foto: &Path) -> bool {
    let sotto = foto.parent().and_then(|p| p.strip_prefix(da).ok());
    !sotto.is_some_and(|s| s.components().any(|c| c.as_os_str() == ESPORTATE))
}

/// The file `posto` says inside `da`; `None` when it is not a plain name in it.
#[must_use]
pub fn dentro(da: &Path, posto: &str) -> Option<PathBuf> {
    let mut p = da.to_path_buf();
    for n in posto.split('/') {
        let brutto = n.is_empty()
            || n.starts_with('.')
            || n.contains(['\\', '\0'])
            || (cfg!(windows) && n.contains(':'));
        if brutto || Path::new(n).components().count() != 1 {
            return None;
        }
        p.push(n);
    }
    Some(p)
}

/// Seconds since 1970 of a file's last change.
pub(crate) fn secondi(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// A file's length and last change, to know whether it is the same.
type Aspetto = Option<(u64, SystemTime)>;

fn aspetto(p: &Path) -> Aspetto {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// What was read of a photo's edits: how its files looked, their print, the camera profile.
type Letta = ([Aspetto; 2], Option<String>, String);

/// What a job does, on its own thread.
type Da = Box<dyn FnOnce(&Servizio, &Compito) -> Result<Fatta, String> + Send>;

struct Servizio {
    casa: Arc<dyn Casa>,
    /// Where the reduced photos and the exports are made.
    dir: PathBuf,
    lette: Mutex<HashMap<PathBuf, Letta>>,
    /// Photos being opened now, for another device.
    occupati: Mutex<u32>,
    libero: Condvar,
    giro: AtomicU32,
    /// The photo the networks looked at last.
    guardata: Mutex<Option<Guardata>>,
    /// What is being cleaned for each device.
    pulizie: Mutex<HashMap<[u8; 32], Pulendo>>,
    scarico: Mutex<Option<Scarico>>,
}

/// A photo the networks look at, ready for more questions.
struct Guardata {
    posto: PathBuf,
    aspetto: Aspetto,
    profilo: String,
    foto: Arc<Foto>,
    /// With its [`intelligenti::segno`].
    vista: Option<(u64, Arc<Vista>)>,
}

/// A photo being cleaned for a device.
struct Pulendo {
    foto: PathBuf,
    metodo: Metodo,
    a: Arc<Avanzamento>,
    esito: Arc<Mutex<Option<Result<(), pulito::Errore>>>>,
}

/// A network being downloaded for a device.
struct Scarico {
    metodo: Metodo,
    ferma: Arc<AtomicBool>,
    /// The bits of a part of 1.
    quanto: Arc<AtomicU32>,
    /// 0 going, 1 done, 2 failed.
    stato: Arc<AtomicU8>,
}

/// What a line has under way.
#[derive(Default)]
struct Linea {
    in_mano: Option<InMano>,
    esportata: Option<PathBuf>,
    compito: Option<Arc<Compito>>,
}

/// Something done on the side for a line, which asks now and then how it goes.
#[derive(Default)]
struct Compito {
    esito: Mutex<Option<Result<Fatta, String>>>,
    pronto: Condvar,
    basta: AtomicBool,
    /// The cleaning of the photo.
    pulizia: Avanzamento,
    /// The rest, as the bits of a part of 1.
    parte: AtomicU32,
}

/// What came of it.
enum Fatta {
    /// A file, to be read in pieces.
    File(PathBuf),
    Detta(Risposta, Vec<u8>),
}

impl Compito {
    fn quanto(&self) -> f32 {
        let (p, r) = (
            self.pulizia.quanto(),
            f32::from_bits(self.parte.load(Ordering::Relaxed)),
        );
        if p > 0.0 { p * 0.8 + r * 0.2 } else { r }
    }

    fn smetti(&self) {
        self.basta.store(true, Ordering::SeqCst);
        self.pulizia.ferma();
        if let Some(Ok(Fatta::File(f))) = blocca(&self.esito).take() {
            let _ = std::fs::remove_file(f);
        }
    }

    fn finito(&self, r: Result<Fatta, String>) {
        let mut e = blocca(&self.esito);
        if self.basta.load(Ordering::SeqCst) {
            if let Ok(Fatta::File(f)) = r {
                let _ = std::fs::remove_file(f);
            }
            return;
        }
        *e = Some(r);
        self.pronto.notify_all();
    }
}

fn blocca<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The service, until it is dropped.
pub struct Acceso {
    basta: Arc<AtomicBool>,
    /// The port it answers on.
    pub porta: u16,
}

impl Drop for Acceso {
    fn drop(&mut self) {
        self.basta.store(true, Ordering::SeqCst);
    }
}

/// Starts answering, with `dir` for the files made on the way.
pub fn accendi(casa: Arc<dyn Casa>, chiavi: Chiavi, dir: PathBuf) -> std::io::Result<Acceso> {
    std::fs::create_dir_all(&dir)?;
    let prima = crate::cerca::porta();
    // The usual port, or any other when another Kroma has it.
    let l = TcpListener::bind((Ipv4Addr::UNSPECIFIED, prima))
        .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))?;
    l.set_nonblocking(true)?;
    let porta = l.local_addr()?.port();
    let basta = Arc::new(AtomicBool::new(false));
    let s = Arc::new(Servizio {
        casa: casa.clone(),
        dir,
        lette: Mutex::default(),
        occupati: Mutex::new(0),
        libero: Condvar::new(),
        giro: AtomicU32::new(0),
        guardata: Mutex::default(),
        pulizie: Mutex::default(),
        scarico: Mutex::default(),
    });
    let id = crate::id_di(&chiavi.pubblica);
    let b = basta.clone();
    std::thread::Builder::new()
        .name("kroma-chiamate".into())
        .spawn(move || {
            // Another Kroma on this computer may answer the calls already: it is found by its
            // address then.
            if let Ok(u) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, prima)) {
                let nome = || Some(casa.nome());
                crate::cerca::rispondi(&u, &id, porta, &nome, &|| b.load(Ordering::SeqCst));
            }
        })?;
    let b = basta.clone();
    std::thread::Builder::new()
        .name("kroma-casa".into())
        .spawn(move || {
            s.sfoltisci();
            let aperte = Arc::new(AtomicU32::new(0));
            while !b.load(Ordering::SeqCst) {
                let Ok((linea, _)) = l.accept() else {
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                };
                // Nobody fills the computer with calls.
                if aperte.load(Ordering::SeqCst) > 48 || linea.set_nonblocking(false).is_err() {
                    continue;
                }
                aperte.fetch_add(1, Ordering::SeqCst);
                let (s, chiavi, aperte, b) = (s.clone(), chiavi.clone(), aperte.clone(), b.clone());
                let _ = std::thread::Builder::new()
                    .name("kroma-linea".into())
                    .stack_size(PILA)
                    .spawn(move || {
                        if let Ok(Some(c)) = rispondi(linea, &chiavi, &*s.casa) {
                            s.servi(c, &b);
                        }
                        aperte.fetch_sub(1, Ordering::SeqCst);
                    });
            }
        })?;
    Ok(Acceso { basta, porta })
}

/// The photo a line is developing.
struct InMano {
    posto: PathBuf,
    /// The camera profile it was opened with, and how much of it was cleaned.
    letta: (String, u8),
    foto: Arc<Foto>,
    cache: StageCache,
    /// At full resolution, for a zoomed view.
    piena: Option<(Arc<Foto>, StageCache)>,
}

impl Servizio {
    fn servi(self: &Arc<Self>, mut c: Canale, basta: &AtomicBool) {
        let chi = c.chiave;
        let mut nome = None;
        let mut linea = Linea::default();
        let r = ascolta(&mut c, &mut |d, corpo| {
            if basta.load(Ordering::SeqCst) || !self.casa.conosce(&chi) {
                return Err("closed".into());
            }
            if let Domanda::Ciao { nome: n, versione } = &d {
                if *versione != VERSIONE {
                    return Err(format!("version {VERSIONE}"));
                }
                if nome.is_none() {
                    self.casa.collegato(&chi, n, true);
                }
                nome = Some(n.clone());
            }
            self.rispondi(&chi, d, corpo, &mut linea)
        });
        if let Err(Errore::Protocollo(e)) = r {
            eprintln!("kroma: a device said something unexpected: {e}");
        }
        if let Some(p) = linea.esportata {
            let _ = std::fs::remove_file(p);
        }
        if let Some(c) = linea.compito {
            c.smetti();
        }
        if let Some(n) = nome {
            self.casa.collegato(&chi, &n, false);
        }
    }

    fn radice(&self, id: &str) -> Result<PathBuf, String> {
        let r = self
            .casa
            .cartelle()
            .into_iter()
            .find(|c| id_cartella(c) == id)
            .ok_or("no such folder")?;
        // A drive that is not there is not an empty folder.
        std::fs::read_dir(&r).map_err(|e| e.to_string())?;
        Ok(r)
    }

    /// A photo of the library: nothing else can be asked for, whatever the name says.
    fn foto(&self, cartella: &str, posto: &str) -> Result<PathBuf, String> {
        let r = self.radice(cartella)?;
        let p = dentro(&r, posto).ok_or("not a name")?;
        let vera = p.canonicalize().map_err(|e| e.to_string())?;
        let casa = r.canonicalize().map_err(|e| e.to_string())?;
        if !vera.starts_with(casa) || !self.casa.e_foto(&p) {
            return Err("not a photo".into());
        }
        Ok(p)
    }

    /// The photo's print and camera profile, read again only when its files change.
    fn letta(&self, foto: &Path) -> (Option<String>, String) {
        let xmp = segni::xmp_di(foto).and_then(|x| aspetto(&x));
        let ora = [aspetto(&sidecar::percorso(foto)), xmp];
        if ora == [None, None] {
            return (None, String::new());
        }
        let blocca = || self.lette.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((a, i, p)) = blocca().get(foto)
            && *a == ora
        {
            return (i.clone(), p.clone());
        }
        let s = segni::leggi(foto).ok().flatten();
        let profilo = s
            .as_ref()
            .map(|s| kroma_motore::profilo_di(&s.impostazioni).to_owned())
            .unwrap_or_default();
        let i = s.as_ref().map(impronta);
        blocca().insert(foto.to_path_buf(), (ora, i.clone(), profilo.clone()));
        (i, profilo)
    }

    fn elenco(&self, r: &Path) -> Vec<FotoPc> {
        kroma_motore::scheda::dentro(r, |p| viaggia(r, p) && self.casa.e_foto(p))
            .iter()
            .filter_map(|p| {
                let m = std::fs::metadata(p).ok()?;
                let (impronta, profilo) = self.letta(p);
                Some(FotoPc {
                    posto: posto(r, p)?,
                    byte: m.len(),
                    quando: secondi(&m),
                    riducibile: riducibile(p, m.len()),
                    impronta,
                    profilo,
                })
            })
            .collect()
    }

    fn rispondi(
        self: &Arc<Self>,
        chi: &[u8; 32],
        d: Domanda,
        corpo: Vec<u8>,
        linea: &mut Linea,
    ) -> Result<(Risposta, Vec<u8>), String> {
        let solo = |r: Risposta| Ok((r, Vec::new()));
        match d {
            Domanda::Ciao { .. } => solo(Risposta::Ciao {
                nome: self.casa.nome(),
                versione: VERSIONE,
            }),
            Domanda::Cartelle => solo(Risposta::Cartelle(
                self.casa
                    .cartelle()
                    .iter()
                    .filter(|c| c.is_dir())
                    .map(|c| self.cartella(c))
                    .collect(),
            )),
            Domanda::Elenco { cartella } => {
                let r = self.radice(&cartella)?;
                // The sign first: what changes while the photos are listed is told again.
                let segno = segno(std::slice::from_ref(&r));
                solo(Risposta::Elenco {
                    foto: self.elenco(&r),
                    segno,
                })
            }
            Domanda::Attendi { cartelle, segno: s } => {
                let r: Vec<PathBuf> = cartelle
                    .iter()
                    .filter_map(|c| self.radice(c).ok())
                    .collect();
                let da = Instant::now();
                loop {
                    let ora = segno(&r);
                    if ora != s || da.elapsed() > ATTESA {
                        return solo(Risposta::Segno(ora));
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            Domanda::Modifiche { cartella, foto } => {
                let p = self.foto(&cartella, &foto)?;
                solo(modifiche(&p, false)?)
            }
            Domanda::Scrivi {
                cartella,
                foto,
                su,
                file,
            } => {
                let p = self.foto(&cartella, &foto)?;
                let nuova = impronta(&file);
                if self.casa.scrivi(&p, su.as_deref(), *file)? {
                    solo(Risposta::Modifiche {
                        scritte: true,
                        impronta: Some(nuova),
                        file: None,
                    })
                } else {
                    solo(modifiche(&p, false)?)
                }
            }
            Domanda::Leggi {
                cartella,
                foto,
                lato,
                da,
            } => {
                let p = self.foto(&cartella, &foto)?;
                let m = std::fs::metadata(&p).map_err(|e| e.to_string())?;
                let lato = lato.filter(|_| riducibile(&p, m.len()));
                let profilo = self.letta(&p).1;
                let versione = versione(m.len(), secondi(&m), lato, &profilo);
                let f = match lato {
                    Some(lato) => self.ridotta(&p, lato, &versione)?,
                    None => p,
                };
                pezzo(&f, da, versione)
            }
            Domanda::Porta {
                cartella,
                foto,
                da,
                lungo,
                quando,
            } => {
                let r = self.radice(&cartella)?;
                let p = dentro(&r, &foto).ok_or("not a name")?;
                if !self.casa.e_foto(&p) && !copie::e_copia(&p) {
                    return Err("not a photo".into());
                }
                if p.exists() {
                    return Err("already there".into());
                }
                let d = p.parent().ok_or("no folder")?;
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                let vera = d.canonicalize().map_err(|e| e.to_string())?;
                if !vera.starts_with(r.canonicalize().map_err(|e| e.to_string())?) {
                    return Err("not in the folder".into());
                }
                aggiungi(&p, da, lungo, quando, &corpo)?;
                solo(Risposta::Fatto(Vec::new()))
            }
            Domanda::Miniatura { cartella, foto } => {
                let p = self.foto(&cartella, &foto)?;
                let i = self.casa.miniatura(&p).ok_or("no picture")?;
                let b = kroma_motore::trasmetti::piccola(&i)?;
                Ok((
                    Risposta::Pezzo {
                        lungo: b.len() as u64,
                        versione: String::new(),
                    },
                    b,
                ))
            }
            Domanda::Sviluppa(s) => self.sviluppa(&s, &mut linea.in_mano),
            Domanda::Esporta {
                cartella,
                foto,
                impostazioni,
                opzioni,
            } => {
                let p = self.foto(&cartella, &foto)?;
                let c = Compito::default();
                let f = self.esporta(&p, &impostazioni, &opzioni, &c)?;
                linea.pronta(Fatta::File(f))
            }
            Domanda::Esportata { da } => pezzo(
                linea.esportata.as_ref().ok_or("nothing exported")?,
                da,
                String::new(),
            ),
            Domanda::Risorsa { nome } => {
                let f = risorse::file(&nome).ok_or("not here")?;
                let b = std::fs::read(f).map_err(|e| e.to_string())?;
                Ok((
                    Risposta::Pezzo {
                        lungo: b.len() as u64,
                        versione: String::new(),
                    },
                    b,
                ))
            }
            Domanda::PortaRisorsa { nome } => {
                if risorse::file(&nome).is_none() {
                    risorse::ricevi(&nome, &corpo)?;
                }
                solo(Risposta::Fatto(Vec::new()))
            }
            Domanda::Toppe { cartella, foto } => {
                let p = self.foto(&cartella, &foto)?;
                let s = segni::leggi(&p).map_err(|e| e.to_string())?;
                let t = s.map_or_else(Vec::new, |s| cancella::toppe(&p, &s.impostazioni));
                let n = t.iter().map(|b| b.len() as u32).collect();
                Ok((Risposta::Pezzi(n), t.concat()))
            }
            Domanda::Tengo(v) => solo(Risposta::Fatto(self.casa.tiene(chi, v))),
            Domanda::Cerca {
                cartella,
                foto,
                impostazioni,
                cosa,
            } => {
                let p = self.foto(&cartella, &foto)?;
                linea.pronta(self.cerca(&p, &impostazioni, &cosa)?)
            }
            Domanda::Unisci { .. } => Err("it is started on the side".into()),
            Domanda::Comincia(d) => {
                if let Some(c) = linea.compito.take() {
                    c.smetti();
                }
                let c = Arc::new(Compito::default());
                let fa: Da = match *d {
                    Domanda::Cerca {
                        cartella,
                        foto,
                        impostazioni,
                        cosa,
                    } => {
                        let p = self.foto(&cartella, &foto)?;
                        Box::new(move |s, _| s.cerca(&p, &impostazioni, &cosa))
                    }
                    Domanda::Esporta {
                        cartella,
                        foto,
                        impostazioni,
                        opzioni,
                    } => {
                        let p = self.foto(&cartella, &foto)?;
                        Box::new(move |s, c| {
                            s.esporta(&p, &impostazioni, &opzioni, c).map(Fatta::File)
                        })
                    }
                    Domanda::Unisci {
                        cartella,
                        foto,
                        tipo,
                    } => {
                        let da = self.radice(&cartella)?;
                        let foto = foto
                            .iter()
                            .map(|f| self.foto(&cartella, f))
                            .collect::<Result<Vec<_>, _>>()?;
                        Box::new(move |s, c| {
                            let _posto = s.posto();
                            let p = kroma_motore::unioni::unisci(&foto, tipo, |q| {
                                c.parte.store(q.to_bits(), Ordering::Relaxed);
                                !c.basta.load(Ordering::SeqCst)
                            })?;
                            let nome = posto(&da, &p).ok_or("outside the folder")?;
                            Ok(Fatta::Detta(Risposta::Fatto(vec![nome]), Vec::new()))
                        })
                    }
                    _ => return Err("not something to start".into()),
                };
                let (io, suo) = (self.clone(), c.clone());
                std::thread::Builder::new()
                    .name("kroma-compito".into())
                    .stack_size(PILA)
                    .spawn(move || {
                        // A photo that brings its thread down is an answer too.
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            fa(&io, &suo)
                        }));
                        suo.finito(r.unwrap_or_else(|_| Err("it failed".into())));
                    })
                    .map_err(|e| e.to_string())?;
                linea.compito = Some(c);
                linea.a_che_punto()
            }
            Domanda::Continua => linea.a_che_punto(),
            Domanda::Smetti => {
                if let Some(c) = linea.compito.take() {
                    c.smetti();
                }
                solo(Risposta::Fatto(Vec::new()))
            }
            Domanda::Pulisci {
                cartella,
                foto,
                impostazioni,
                guardata,
                ordine,
            } => {
                let p = self.foto(&cartella, &foto)?;
                solo(Risposta::Pulizia(self.pulisci(
                    chi,
                    &p,
                    &impostazioni,
                    guardata,
                    ordine,
                )?))
            }
        }
    }

    /// Exports `p` into a file of its own.
    fn esporta(
        &self,
        p: &Path,
        s: &DevelopSettings,
        o: &esporta::Opzioni,
        c: &Compito,
    ) -> Result<PathBuf, String> {
        // It may take minutes: others open their photos meanwhile.
        if o.formato != esporta::Formato::Dng {
            pulito::assicura_con(p, s, &c.pulizia).map_err(|e| e.to_string())?;
        }
        let _posto = self.posto();
        let f = esporta::prepara(p, s, o, &c.pulizia)?;
        let n = self.giro.fetch_add(1, Ordering::SeqCst);
        let dest = self
            .dir
            .join(format!("esportata-{}-{n}", std::process::id()));
        let segni = segni::leggi(p).ok().flatten();
        let va = |q: f32| {
            c.parte.store(q.to_bits(), Ordering::Relaxed);
            !c.basta.load(Ordering::SeqCst)
        };
        esporta::esporta_con(&f, s, segni.as_ref(), o, &dest, &va).inspect_err(|_| {
            let _ = std::fs::remove_file(&dest);
        })?;
        Ok(dest)
    }

    /// Lets the networks look at `p`.
    fn cerca(&self, p: &Path, s: &DevelopSettings, r: &Ricerca) -> Result<Fatta, String> {
        let apri = |lato: usize| {
            let _posto = self.posto();
            kroma_motore::carica_per(p, lato, s)
                .map(Arc::new)
                .map_err(|e| e.to_string())
        };
        let foto = if *r == Ricerca::Toppe {
            // The fillings are for the whole photo.
            apri(usize::MAX)?
        } else {
            let (ora, profilo) = (aspetto(p), kroma_motore::profilo_di(s));
            let gia = blocca(&self.guardata)
                .as_ref()
                .filter(|g| g.posto == p && g.aspetto == ora && g.profilo == profilo)
                .map(|g| g.foto.clone());
            match gia {
                Some(f) => f,
                None => {
                    let foto = apri(3600)?;
                    *blocca(&self.guardata) = Some(Guardata {
                        posto: p.to_path_buf(),
                        aspetto: ora,
                        profilo: profilo.to_owned(),
                        foto: foto.clone(),
                        vista: None,
                    });
                    foto
                }
            }
        };
        let occhio = || {
            let giro = intelligenti::segno(&foto, s);
            let gia = blocca(&self.guardata)
                .as_ref()
                .filter(|g| Arc::ptr_eq(&g.foto, &foto))
                .and_then(|g| g.vista.clone())
                .filter(|v| v.0 == giro);
            if let Some((_, v)) = gia {
                return v;
            }
            let v = Arc::new(intelligenti::vista(&foto, s));
            if let Some(g) = blocca(&self.guardata)
                .as_mut()
                .filter(|g| Arc::ptr_eq(&g.foto, &foto))
            {
                g.vista = Some((giro, v.clone()));
            }
            v
        };
        Ok(match ricerca::cerca(&foto, s, r, &occhio)? {
            Trovato::Toppe(v) => Fatta::Detta(
                Risposta::Pezzi(v.iter().map(|b| b.len() as u32).collect()),
                v.concat(),
            ),
            t => Fatta::Detta(Risposta::Trovato(Box::new(t)), Vec::new()),
        })
    }

    /// Cleans `p` for the device `chi`, or does what `ordine` says; how it is going.
    fn pulisci(
        &self,
        chi: &[u8; 32],
        p: &Path,
        s: &DevelopSettings,
        guardata: (f64, f64),
        ordine: Ordine,
    ) -> Result<Pulizia, String> {
        let voluta = pulito::quanto(s) > 0.0 && ordine != Ordine::Ferma;
        let pronta = voluta && pulito::pronta(p, s);
        let metodo = pulito::per(p, s);
        let colori = metodo == Metodo::Foto;
        // The one asked for, even while the filter stands in for it.
        let sua = if colori { metodo } else { Metodo::Rete };
        let (rete, mega) = pulito::rete(sua);
        let mut r = Pulizia {
            colori,
            rete,
            mega,
            pronta,
            ..Pulizia::default()
        };
        {
            let mut sc = blocca(&self.scarico);
            let va = |x: &Scarico| x.stato.load(Ordering::SeqCst) == 0;
            match ordine {
                Ordine::FermaScarico => {
                    if let Some(x) = sc.take() {
                        x.ferma.store(true, Ordering::SeqCst);
                    }
                }
                Ordine::Scarica if !rete && !sc.as_ref().is_some_and(va) => {
                    *sc = Some(scarica(sua)?);
                }
                _ => {}
            }
            if let Some(x) = sc.as_ref().filter(|x| x.metodo == sua && !rete) {
                r.scarico = va(x).then(|| f32::from_bits(x.quanto.load(Ordering::Relaxed)));
                r.scarico_fallito = x.stato.load(Ordering::SeqCst) == 2;
            }
        }
        let mut v = blocca(&self.pulizie);
        if let Some(l) = v.get(chi) {
            use pulito::Errore::Fermata;
            // Finished, but for other settings; or for something else.
            let altra = matches!(*blocca(&l.esito), Some(Ok(()) | Err(Fermata)));
            let via = match ordine {
                // Said late of a photo that was closed: the one open now goes on.
                Ordine::Ferma => l.foto == p,
                _ => altra || pronta || !voluta || l.foto != p || l.metodo != metodo,
            };
            if via {
                l.a.ferma();
                v.remove(chi);
            }
        }
        if voluta && !pronta && (rete || !colori) && !v.contains_key(chi) {
            v.insert(*chi, comincia_a_pulire(p, s, metodo, guardata)?);
        }
        if let Some(l) = v.get(chi) {
            match &*blocca(&l.esito) {
                None => {
                    (r.lavora, r.quanto, r.parte) = (true, l.a.quanto(), l.a.parte());
                    r.manca = l.a.manca().map(|t| t.as_secs() as u32);
                }
                Some(Ok(()) | Err(pulito::Errore::Fermata)) => {}
                Some(Err(pulito::Errore::NonAdatta)) => r.guasto = 1,
                Some(Err(pulito::Errore::SenzaScheda)) => r.guasto = 3,
                Some(Err(pulito::Errore::Altro(_))) => r.guasto = 2,
            }
        }
        Ok(r)
    }

    fn cartella(&self, c: &Path) -> CartellaPc {
        let mut t = CartellaPc {
            id: id_cartella(c),
            nome: c
                .file_name()
                .map_or_else(|| c.display().to_string(), |n| n.to_string_lossy().into()),
            foto: 0,
            byte: 0,
            ridotti: 0,
        };
        for p in kroma_motore::scheda::dentro(c, |p| viaggia(c, p) && self.casa.e_foto(p)) {
            let n = std::fs::metadata(&p).map_or(0, |m| m.len());
            t.foto += 1;
            t.byte += n;
            t.ridotti += if riducibile(&p, n) {
                n.min(PESO_RIDOTTA)
            } else {
                n
            };
        }
        t
    }

    /// A turn to open a photo: two at a time, each takes hundreds of megabytes.
    fn posto(&self) -> impl Drop + '_ {
        struct Posto<'a>(&'a Servizio);
        impl Drop for Posto<'_> {
            fn drop(&mut self) {
                *self
                    .0
                    .occupati
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) -= 1;
                self.0.libero.notify_one();
            }
        }
        let mut n = self.occupati.lock().unwrap_or_else(PoisonError::into_inner);
        while *n >= 2 {
            n = self.libero.wait(n).unwrap_or_else(PoisonError::into_inner);
        }
        *n += 1;
        Posto(self)
    }

    /// The reduced photo of `foto`, made the first time it is asked for.
    fn ridotta(&self, foto: &Path, lato: u32, versione: &str) -> Result<PathBuf, String> {
        let nome = crate::id_di(format!("{}\n{versione}", foto.display()).as_bytes());
        let f = self.dir.join(format!("{nome}.ridotta"));
        if f.is_file() {
            return Ok(f);
        }
        let _posto = self.posto();
        if f.is_file() {
            return Ok(f);
        }
        let lato = lato.clamp(512, 4096) as usize;
        let s = segni::leggi(foto)
            .ok()
            .flatten()
            .map(|s| s.impostazioni)
            .unwrap_or_default();
        let bytes = copie::byte(foto).map_err(|e| e.to_string())?;
        let letta = kroma_motore::carica_per(foto, lato, &s).map_err(|e| e.to_string())?;
        let r = ridotta::crea(&letta, &bytes, lato)?;
        let prova = f.with_extension(format!("{}", self.giro.fetch_add(1, Ordering::SeqCst)));
        std::fs::write(&prova, r)
            .and_then(|()| std::fs::rename(&prova, &f))
            .map_err(|e| e.to_string())?;
        Ok(f)
    }

    /// The oldest files made here go when they take too much room.
    fn sfoltisci(&self) {
        let mut v: Vec<_> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                let finita = e.path().extension().is_some_and(|x| x == "ridotta");
                // Left by an export or a photo cut short.
                let quando = if finita {
                    m.modified().ok()?
                } else {
                    UNIX_EPOCH
                };
                Some((quando, m.len(), e.path()))
            })
            .collect();
        v.sort();
        let mut tutto: u64 = v.iter().map(|x| x.1).sum();
        for (quando, n, p) in v {
            if tutto <= SPAZIO && quando != UNIX_EPOCH {
                break;
            }
            if std::fs::remove_file(p).is_ok() {
                tutto -= n;
            }
        }
    }

    fn sviluppa(
        &self,
        s: &Sviluppa,
        in_mano: &mut Option<InMano>,
    ) -> Result<(Risposta, Vec<u8>), String> {
        let p = self.foto(&s.cartella, &s.foto)?;
        let i = &s.impostazioni;
        let voluta = || {
            (
                kroma_motore::profilo_di(i).to_owned(),
                pulito::a_che_punto(&p, i),
            )
        };
        let apri = |lato: usize| {
            let _posto = self.posto();
            let f = kroma_motore::carica_per(&p, lato, i).map_err(|e| e.to_string())?;
            Ok::<_, String>(Arc::new(f))
        };
        let voluta = voluta();
        if in_mano
            .as_ref()
            .is_none_or(|m| m.posto != p || m.letta != voluta)
        {
            *in_mano = None;
            *in_mano = Some(InMano {
                foto: apri(3600)?,
                posto: p.clone(),
                letta: voluta,
                cache: StageCache::default(),
                piena: None,
            });
        }
        let m = in_mano.as_mut().ok_or("no photo")?;
        // Asked for closer than the picture at hand can show.
        let vicino = s.finestra.is_some_and(|((w, h), _)| {
            let q = &m.foto.sorgente;
            w.max(h) as usize > q.width.max(q.height)
        });
        if vicino && m.piena.is_none() && m.foto.info.native_long.is_some() {
            m.piena = Some((apri(usize::MAX)?, StageCache::default()));
        }
        let (foto, cache) = match &m.piena {
            Some((f, c)) if vicino => (f, c),
            _ => (&m.foto, &m.cache),
        };
        if !cancella::pronta(&foto.percorso, i) {
            // Made on the whole photo: an export uses them too.
            self.cerca(&p, i, &Ricerca::Toppe)?;
        }
        kroma_motore::cielo::assicura(foto, i);
        let limite = |v: u32| v.clamp(16, 8192);
        let misura = (limite(s.misura.0), limite(s.misura.1));
        let finestra = s.finestra.map(|(tutto, f)| {
            // Never more than a screen, whatever is asked.
            (tutto, (f.0, f.1, f.2.clamp(1, 8192), f.3.clamp(1, 8192)))
        });
        let (img, hdr) =
            kroma_motore::sviluppa_in_memoria(foto, i, misura, finestra, s.sopra, s.hdr, cache);
        let (b, base, stop) = kroma_motore::trasmetti::scrivi(&img, hdr.as_ref(), s.svelta)?;
        Ok((Risposta::Sviluppata { base, stop }, b))
    }
}

impl Linea {
    /// Keeps the file of an export, and answers.
    fn pronta(&mut self, f: Fatta) -> Result<(Risposta, Vec<u8>), String> {
        match f {
            Fatta::Detta(r, b) => Ok((r, b)),
            Fatta::File(f) => {
                if let Some(v) = self.esportata.replace(f.clone()) {
                    let _ = std::fs::remove_file(v);
                }
                pezzo(&f, 0, String::new())
            }
        }
    }

    /// What was started, if it ends in a moment; else how it goes.
    fn a_che_punto(&mut self) -> Result<(Risposta, Vec<u8>), String> {
        let c = self.compito.clone().ok_or("nothing was started")?;
        let (mut e, _) = c
            .pronto
            .wait_timeout_while(blocca(&c.esito), TURNO, |e| e.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        let Some(r) = e.take() else {
            let quanto = c.quanto();
            return Ok((Risposta::Lavora { quanto }, Vec::new()));
        };
        drop(e);
        self.compito = None;
        self.pronta(r?)
    }
}

fn scarica(metodo: Metodo) -> Result<Scarico, String> {
    let s = Scarico {
        metodo,
        ferma: Arc::default(),
        quanto: Arc::default(),
        stato: Arc::default(),
    };
    let (ferma, quanto, stato) = (s.ferma.clone(), s.quanto.clone(), s.stato.clone());
    std::thread::Builder::new()
        .name("kroma-scarico".into())
        .spawn(move || {
            let mut avanza = |q: f32| quanto.store(q.to_bits(), Ordering::Relaxed);
            let r = pulito::scarica_rete(metodo, &ferma, &mut avanza);
            if let Err(e) = &r {
                eprintln!("kroma: cannot download the network: {e}");
            }
            stato.store(if r.is_ok() { 1 } else { 2 }, Ordering::SeqCst);
        })
        .map_err(|e| e.to_string())?;
    Ok(s)
}

fn comincia_a_pulire(
    p: &Path,
    s: &DevelopSettings,
    metodo: Metodo,
    (x, y): (f64, f64),
) -> Result<Pulendo, String> {
    let l = Pulendo {
        foto: p.to_path_buf(),
        metodo,
        a: Arc::new(Avanzamento::da(x, y)),
        esito: Arc::default(),
    };
    let (p, s, a, esito) = (p.to_path_buf(), s.clone(), l.a.clone(), l.esito.clone());
    std::thread::Builder::new()
        .name("kroma-pulizia".into())
        .stack_size(PILA)
        .spawn(move || {
            let r =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pulito::fai(&p, &s, &a)))
                    .unwrap_or_else(|_| Err(pulito::Errore::Altro("it failed".into())));
            if let Err(e) = &r {
                eprintln!("kroma: {} is not cleaned: {e}", p.display());
            }
            *blocca(&esito) = Some(r);
        })
        .map_err(|e| e.to_string())?;
    Ok(l)
}

fn riducibile(p: &Path, byte: u64) -> bool {
    if copie::e_copia(p) {
        return false;
    }
    let comune = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| COMUNI.iter().any(|c| c.eq_ignore_ascii_case(e)));
    // A RAW smaller than a reduced photo stays as it is.
    byte > if comune { GRANDE } else { PESO_RIDOTTA }
}

/// Names a version of a photo's file: another one has to be read again.
#[must_use]
pub(crate) fn versione(byte: u64, quando: u64, lato: Option<u32>, profilo: &str) -> String {
    match lato {
        Some(l) => format!("{byte}-{quando}-{l}-{profilo}"),
        None => format!("{byte}-{quando}"),
    }
}

/// Changes when something in the folders does: files that come, go or are written anew.
fn segno(cartelle: &[PathBuf]) -> String {
    use sha2::Digest;
    let mut d = sha2::Sha256::new();
    let mut da_vedere: Vec<(PathBuf, u32)> = cartelle.iter().map(|c| (c.clone(), 0)).collect();
    da_vedere.reverse();
    while let Some((c, livello)) = da_vedere.pop() {
        d.update(c.to_string_lossy().as_bytes());
        if let Some((_, t)) = aspetto(&c) {
            let n = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            d.update(n.to_le_bytes());
        }
        if livello >= 16 {
            continue;
        }
        let mut v: Vec<PathBuf> = std::fs::read_dir(&c)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && !e.file_name().to_string_lossy().starts_with('.')
            })
            .map(|e| e.path())
            .collect();
        v.sort();
        da_vedere.extend(v.into_iter().map(|p| (p, livello + 1)));
    }
    crate::esadecimale(&d.finalize()[..12])
}

fn modifiche(p: &Path, scritte: bool) -> Result<Risposta, String> {
    let file = segni::leggi(p).map_err(|e| e.to_string())?;
    Ok(Risposta::Modifiche {
        scritte,
        impronta: file.as_ref().map(impronta),
        file: file.map(Box::new),
    })
}

fn pezzo(f: &Path, da: u64, versione: String) -> Result<(Risposta, Vec<u8>), String> {
    let legge = || {
        let mut f = std::fs::File::open(f)?;
        let lungo = f.metadata()?.len();
        f.seek(SeekFrom::Start(da))?;
        let mut b = Vec::with_capacity(PEZZO.min(lungo.saturating_sub(da)) as usize);
        f.take(PEZZO).read_to_end(&mut b)?;
        Ok::<_, std::io::Error>((lungo, b))
    };
    let (lungo, b) = legge().map_err(|e| e.to_string())?;
    Ok((Risposta::Pezzo { lungo, versione }, b))
}

/// Where a file that is arriving stays until it is whole.
pub(crate) fn parte(p: &Path) -> PathBuf {
    let n = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    p.with_file_name(format!(".kroma-parte-{n}"))
}

/// Adds a piece to a file that is arriving; with the last one it takes its place.
pub(crate) fn aggiungi(p: &Path, da: u64, lungo: u64, quando: u64, b: &[u8]) -> Result<(), String> {
    let t = parte(p);
    let scrive = || {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&t)?;
        f.set_len(da)?;
        f.seek(SeekFrom::Start(da))?;
        f.write_all(b)?;
        if da + b.len() as u64 >= lungo {
            let q = UNIX_EPOCH + Duration::from_secs(quando);
            // Some cards keep no other time than their own.
            let _ = f.set_modified(q);
            f.sync_all()?;
            drop(f);
            std::fs::rename(&t, p)?;
        }
        Ok::<_, std::io::Error>(())
    };
    scrive().map_err(|e| e.to_string())
}
