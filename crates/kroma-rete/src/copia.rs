//! The other side: a folder of the computer kept in step on this device.
//!
//! The computer has the photos; here there are copies, whole or reduced, or only their names
//! with the photos fetched when one is opened ([`Modo::AlVolo`]). Edits made here, without the
//! computer too, go to it at the next round; those made there come here; made on both, they are
//! put together ([`kroma_motore::unione`]). For each photo this device remembers the edits the
//! two last agreed on: what differs from them was changed since.
//!
//! Nothing made here is ever lost for the computer's sake: a photo gone from it stays here while
//! it has edits the computer never got, and ending ([`Copia::finisci`]) deletes only what came
//! from it, after everything was sent.

use crate::canale::{Canale, Errore};
use crate::casa::{aggiungi, dentro, parte, posto, secondi, versione, viaggia};
pub use crate::protocollo::impronta;
use crate::protocollo::{
    CartellaPc, Domanda, FotoPc, Ordine, PEZZO, Pulizia, Risposta, Sviluppa, Tenuta, VERSIONE,
    chiedi, chiedi_con,
};
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::sidecar::{self, Sidecar};
use kroma_motore::{HdrInMemoria, Rgba8, cancella, copie, ridotta, risorse, unione};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

type Esito<T> = Result<T, Errore>;

/// Long edge of the photo fetched when one is opened to be edited on the computer: enough for
/// the tools that look at the photo, and to go on when the network does not.
pub const LATO_AL_VOLO: u32 = 1440;

/// The computer, on an open line.
pub struct Pc {
    c: Canale,
    /// Its name.
    pub nome: String,
}

fn inatteso<T>() -> Esito<T> {
    Err(Errore::Protocollo("unexpected answer".into()))
}

impl Pc {
    /// Says hello on a new line; `nome` is this device's.
    pub fn nuovo(mut c: Canale, nome: &str) -> Esito<Self> {
        let d = Domanda::Ciao {
            nome: nome.to_owned(),
            versione: VERSIONE,
        };
        match chiedi(&mut c, &d)?.0 {
            Risposta::Ciao { nome, versione } if versione == VERSIONE => Ok(Self { c, nome }),
            _ => inatteso(),
        }
    }

    /// The line itself.
    #[must_use]
    pub fn canale(&self) -> &Canale {
        &self.c
    }

    /// Its folders.
    pub fn cartelle(&mut self) -> Esito<Vec<CartellaPc>> {
        match chiedi(&mut self.c, &Domanda::Cartelle)?.0 {
            Risposta::Cartelle(v) => Ok(v),
            _ => inatteso(),
        }
    }

    /// Waits until something changes in `cartelle` since `segno`, or some seconds.
    pub fn attendi(&mut self, cartelle: Vec<String>, segno: String) -> Esito<String> {
        match chiedi(&mut self.c, &Domanda::Attendi { cartelle, segno })?.0 {
            Risposta::Segno(s) => Ok(s),
            _ => inatteso(),
        }
    }

    /// Says what this device keeps; the folders it should stop keeping.
    pub fn tengo(&mut self, v: Vec<Tenuta>) -> Esito<Vec<String>> {
        match chiedi(&mut self.c, &Domanda::Tengo(v))?.0 {
            Risposta::Fatto(v) => Ok(v),
            _ => inatteso(),
        }
    }

    /// A small picture of a photo.
    pub fn miniatura(&mut self, cartella: &str, foto: &str) -> Esito<Rgba8> {
        let d = Domanda::Miniatura {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
        };
        let b = chiedi(&mut self.c, &d)?.1;
        kroma_motore::trasmetti::leggi_jpeg(&b).map_err(Errore::Protocollo)
    }

    /// The photo developed there.
    pub fn sviluppa(&mut self, s: Sviluppa) -> Esito<(Rgba8, Option<HdrInMemoria>)> {
        self.risorse(&s.impostazioni, true)?;
        match chiedi(&mut self.c, &Domanda::Sviluppa(Box::new(s)))? {
            (Risposta::Sviluppata { base, stop }, b) => {
                kroma_motore::trasmetti::leggi(&b, base, stop).map_err(Errore::Protocollo)
            }
            _ => inatteso(),
        }
    }

    /// Asks for something that may take long: `va` is told how much is done, and stops it by
    /// answering `false`.
    fn a_parte(&mut self, d: Domanda, va: &dyn Fn(f32) -> bool) -> Esito<(Risposta, Vec<u8>)> {
        let mut d = Domanda::Comincia(Box::new(d));
        loop {
            match chiedi(&mut self.c, &d)? {
                (Risposta::Lavora { quanto }, _) => {
                    if !va(quanto) {
                        chiedi(&mut self.c, &Domanda::Smetti)?;
                        return Err(Errore::Annullato);
                    }
                }
                r => return Ok(r),
            }
            d = Domanda::Continua;
        }
    }

    /// Lets the computer's networks look at a photo.
    pub fn cerca(
        &mut self,
        cartella: &str,
        foto: &str,
        impostazioni: &kroma_motore::DevelopSettings,
        cosa: &Ricerca,
        va: &dyn Fn(f32) -> bool,
    ) -> Esito<Trovato> {
        self.risorse(impostazioni, true)?;
        let d = Domanda::Cerca {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
            impostazioni: Box::new(impostazioni.clone()),
            cosa: cosa.clone(),
        };
        match self.a_parte(d, va)? {
            (Risposta::Trovato(t), _) => Ok(*t),
            (Risposta::Pezzi(n), b) => Ok(Trovato::Toppe(dividi(n, &b)?)),
            _ => inatteso(),
        }
    }

    /// Lets the computer make one photo of several, from its originals: the new one's place.
    pub fn unisci(
        &mut self,
        cartella: &str,
        foto: Vec<String>,
        tipo: kroma_motore::unioni::Unione,
        va: &dyn Fn(f32) -> bool,
    ) -> Esito<String> {
        let d = Domanda::Unisci {
            cartella: cartella.to_owned(),
            foto,
            tipo,
        };
        match self.a_parte(d, va)? {
            (Risposta::Fatto(mut v), _) => v.pop().map_or_else(inatteso, Ok),
            _ => inatteso(),
        }
    }

    /// Lets the computer clean a photo's noise; how it is going.
    pub fn pulisci(
        &mut self,
        cartella: &str,
        foto: &str,
        impostazioni: &kroma_motore::DevelopSettings,
        guardata: (f64, f64),
        ordine: Ordine,
    ) -> Esito<Pulizia> {
        self.risorse(impostazioni, true)?;
        let d = Domanda::Pulisci {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
            impostazioni: Box::new(impostazioni.clone()),
            guardata,
            ordine,
        };
        match chiedi(&mut self.c, &d)?.0 {
            Risposta::Pulizia(p) => Ok(p),
            _ => inatteso(),
        }
    }

    /// Exports a photo there, from its original, into `dest` here.
    pub fn esporta(
        &mut self,
        cartella: &str,
        foto: &str,
        impostazioni: &kroma_motore::DevelopSettings,
        opzioni: &kroma_motore::esporta::Opzioni,
        dest: &Path,
        avanza: &dyn Fn(f32) -> bool,
    ) -> Esito<()> {
        self.risorse(impostazioni, true)?;
        let d = Domanda::Esporta {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
            impostazioni: Box::new(impostazioni.clone()),
            opzioni: Box::new(opzioni.clone()),
        };
        // Making it is the most of it.
        const FATTA: f32 = 0.9;
        let mut r = match self.a_parte(d.clone(), &|q| avanza(q * FATTA)) {
            // A computer with an older Kroma: it makes it while the line waits.
            Err(Errore::Protocollo(e)) if e.starts_with("unknown variant") => {
                chiedi(&mut self.c, &d)?
            }
            r => r?,
        };
        let mut da = 0;
        loop {
            let (Risposta::Pezzo { lungo, .. }, b) = r else {
                return inatteso();
            };
            aggiungi(dest, da, lungo, ora(), &b).map_err(Errore::Protocollo)?;
            da += b.len() as u64;
            if da >= lungo {
                return Ok(());
            }
            let arrivata = da as f32 / lungo as f32;
            if b.is_empty() || !avanza(FATTA + (1.0 - FATTA) * arrivata) {
                let _ = std::fs::remove_file(parte(dest));
                return Err(Errore::Annullato);
            }
            r = chiedi(&mut self.c, &Domanda::Esportata { da })?;
        }
    }

    /// Fetches a photo's file into `dest`, from where it was left. `None` when `basta`.
    #[expect(clippy::too_many_arguments, reason = "each is one plain thing")]
    fn prendi(
        &mut self,
        cartella: &str,
        f: &FotoPc,
        lato: Option<u32>,
        dest: &Path,
        versione: &str,
        gia: &dyn Fn(u64),
        basta: &dyn Fn() -> bool,
    ) -> Esito<Option<u64>> {
        // The piece there says of which version it is by its time.
        let t = parte(dest);
        let segno = dest.with_file_name(format!(
            "{}.v",
            t.file_name().unwrap_or_default().to_string_lossy()
        ));
        let stessa = std::fs::read_to_string(&segno).is_ok_and(|v| v == versione);
        let mut da = if stessa {
            std::fs::metadata(&t).map_or(0, |m| m.len())
        } else {
            std::fs::write(&segno, versione)?;
            0
        };
        loop {
            if basta() {
                return Ok(None);
            }
            let d = Domanda::Leggi {
                cartella: cartella.to_owned(),
                foto: f.posto.clone(),
                lato,
                da,
            };
            let (Risposta::Pezzo { lungo, versione: v }, b) = chiedi(&mut self.c, &d)? else {
                return inatteso();
            };
            if v != versione || da > lungo {
                let _ = std::fs::remove_file(&segno);
                return Err(Errore::Protocollo("the photo changed meanwhile".into()));
            }
            aggiungi(dest, da, lungo, f.quando, &b).map_err(Errore::Protocollo)?;
            da += b.len() as u64;
            gia(b.len() as u64);
            if da >= lungo {
                let _ = std::fs::remove_file(&segno);
                return Ok(Some(lungo));
            }
            if b.is_empty() {
                return inatteso();
            }
        }
    }

    /// The files `s` needs: sent to the computer (`porta`), or fetched.
    fn risorse(&mut self, s: &kroma_motore::DevelopSettings, porta: bool) -> Esito<()> {
        /// What this device sent already, for each computer.
        type Mandate = HashSet<(String, [u8; 32])>;
        static MANDATE: Mutex<Option<Mandate>> = Mutex::new(None);
        for nome in risorse::nominate(s) {
            let qui = risorse::file(&nome);
            if porta {
                let Some(f) = qui else { continue };
                let chi = (nome.clone(), self.c.chiave);
                let gia = |x: &HashSet<_>| x.contains(&chi);
                let blocca = || MANDATE.lock().unwrap_or_else(PoisonError::into_inner);
                if blocca().as_ref().is_some_and(gia) {
                    continue;
                }
                if std::fs::metadata(&f)?.len() <= risorse::PESO {
                    let b = std::fs::read(f)?;
                    chiedi_con(&mut self.c, &Domanda::PortaRisorsa { nome }, &b)?;
                }
                blocca().get_or_insert_default().insert(chi);
            } else if qui.is_none() {
                // The edit is right even while one of its pictures is missing.
                match chiedi(&mut self.c, &Domanda::Risorsa { nome: nome.clone() }) {
                    Ok((_, b)) => {
                        if let Err(e) = risorse::ricevi(&nome, &b) {
                            eprintln!("kroma: cannot keep {nome}: {e}");
                        }
                    }
                    Err(Errore::Protocollo(_)) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    fn modifiche(
        &mut self,
        cartella: &str,
        foto: &str,
    ) -> Esito<(Option<Sidecar>, Option<String>)> {
        let d = Domanda::Modifiche {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
        };
        match chiedi(&mut self.c, &d)?.0 {
            Risposta::Modifiche { impronta, file, .. } => Ok((file.map(|f| *f), impronta)),
            _ => inatteso(),
        }
    }

    /// Sends the edits `s`, made on those with the print `su`; `false` when there are others.
    fn scrivi(&mut self, cartella: &str, foto: &str, su: Option<&str>, s: &Sidecar) -> Esito<bool> {
        self.risorse(&s.impostazioni, true)?;
        let mut s = s.clone();
        s.xmp = None;
        let d = Domanda::Scrivi {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
            su: su.map(str::to_owned),
            file: Box::new(s),
        };
        match chiedi(&mut self.c, &d)?.0 {
            Risposta::Modifiche { scritte, .. } => Ok(scritte),
            _ => inatteso(),
        }
    }

    fn toppe(&mut self, cartella: &str, foto: &str) -> Esito<Vec<Vec<u8>>> {
        let d = Domanda::Toppe {
            cartella: cartella.to_owned(),
            foto: foto.to_owned(),
        };
        let (Risposta::Pezzi(n), b) = chiedi(&mut self.c, &d)? else {
            return inatteso();
        };
        dividi(n, &b)
    }
}

/// `b` in pieces of the lengths `n`.
fn dividi(n: Vec<u32>, b: &[u8]) -> Esito<Vec<Vec<u8>>> {
    let mut resto = b;
    n.into_iter()
        .map(|n| {
            let (a, r) = resto
                .split_at_checked(n as usize)
                .ok_or_else(|| Errore::Protocollo("cut".into()))?;
            resto = r;
            Ok(a.to_vec())
        })
        .collect()
}

fn ora() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How much of a folder is kept here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modo {
    /// The photos as they are.
    Originali,
    /// The RAWs reduced ([`kroma_motore::ridotta`]).
    #[default]
    Ridotti,
    /// Only the names: a photo is fetched when it is opened, and developed by the computer.
    AlVolo,
}

/// A folder of a computer, on this device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collegata {
    /// The computer ([`crate::id_di`] its key).
    pub pc: String,
    /// [`CartellaPc::id`].
    pub cartella: String,
    /// Its name.
    pub nome: String,
    /// Where it is here.
    pub locale: PathBuf,
    /// How much of it.
    pub modo: Modo,
}

impl Collegata {
    /// Names it among this device's files.
    #[must_use]
    pub fn chiave(&self) -> String {
        format!("{}-{}", self.pc, self.cartella)
    }
}

/// What is remembered of a photo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Voce {
    /// The version of the file here ([`versione`]); empty while there is none.
    versione: String,
    /// How long the file here is.
    qui: u64,
    /// The original's length and time, to follow it when it changes name.
    byte: u64,
    quando: u64,
    /// The print of the edits both agreed on.
    base: Option<String>,
    /// How the `.kroma` file here looked when they did: nanoseconds and length.
    visto: (u64, u64),
    /// The user took the photo away from this device only.
    tolta: bool,
}

/// What a round did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fatto {
    /// Photos here, and in all.
    pub fatte: u32,
    /// In all.
    pub tutte: u32,
    /// Photos whose edits came from the computer.
    pub cambiate: Vec<PathBuf>,
    /// Photos whose edits went to it.
    pub mandate: u32,
    /// Photos that came or went.
    pub mosse: bool,
    /// Edits still to agree on, or photos still to send or to fetch.
    pub restano: u32,
    /// Photos gone from the computer, kept because they have edits it never got.
    pub orfane: u32,
    /// The first thing that failed.
    pub errore: Option<String>,
    /// To wait from ([`Pc::attendi`]).
    pub segno: String,
}

/// What the app does while a round goes on.
pub trait Qui: Sync {
    /// Whether a file is a photo, by its name.
    fn e_foto(&self, p: &Path) -> bool;
    /// This device's name.
    fn nome(&self) -> String;
    /// Writes a photo's edits if those it has now have the print `su`.
    fn scrivi(&self, foto: &Path, su: Option<&str>, file: Sidecar) -> Result<bool, String>;
    /// So many photos of so many are here, and so many bytes came since the last time.
    fn avanza(&self, fatte: u32, tutte: u32, byte: u64);
    /// Whether to stop as soon as possible.
    fn basta(&self) -> bool;
}

/// A folder kept in step.
pub struct Copia {
    /// Which one.
    pub c: Collegata,
    dir: PathBuf,
    voci: BTreeMap<String, Voce>,
}

fn visto(foto: &Path) -> (u64, u64) {
    std::fs::metadata(sidecar::percorso(foto)).map_or((0, 0), |m| {
        let t = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        (t.map_or(0, |t| t.as_nanos() as u64), m.len())
    })
}

impl Copia {
    /// The folder `c`, with what is remembered of it in `stato`.
    #[must_use]
    pub fn apri(c: Collegata, stato: &Path) -> Self {
        let dir = stato.join(c.chiave());
        let voci = std::fs::read(dir.join("foto.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { c, dir, voci }
    }

    fn salva(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (f, t) = (self.dir.join("foto.json"), self.dir.join("foto.tmp"));
        std::fs::write(&t, serde_json::to_vec(&self.voci)?)?;
        std::fs::rename(t, f)
    }

    fn file_base(&self, posto: &str) -> PathBuf {
        let n = crate::id_di(posto.as_bytes());
        self.dir.join(format!("{n}.base"))
    }

    fn base(&self, posto: &str) -> Option<Sidecar> {
        sidecar::leggi(&self.file_base(posto)).ok().flatten()
    }

    /// From now on the two agree on `s`.
    fn daccordo(&mut self, posto: &str, foto: &Path, s: Option<&Sidecar>) -> Esito<()> {
        std::fs::create_dir_all(&self.dir)?;
        let f = self.file_base(posto);
        if let Some(s) = s {
            sidecar::scrivi(&f, s).map_err(|e| Errore::Protocollo(e.to_string()))?;
        } else {
            let _ = std::fs::remove_file(f);
        }
        let v = self.voci.entry(posto.to_owned()).or_default();
        v.base = s.map(impronta);
        v.visto = if s.is_some() { visto(foto) } else { (0, 0) };
        Ok(())
    }

    fn lato(&self) -> Option<u32> {
        match self.c.modo {
            Modo::Originali => None,
            Modo::Ridotti => Some(ridotta::LATO as u32),
            Modo::AlVolo => Some(LATO_AL_VOLO),
        }
    }

    /// The version of `f` this folder wants.
    fn voluta(&self, f: &FotoPc) -> String {
        let lato = self.lato().filter(|_| f.riducibile);
        versione(f.byte, f.quando, lato, &f.profilo)
    }

    /// Puts the folder and the computer in step. `linea` opens more lines, for the photos.
    pub fn giro(
        &mut self,
        pc: &mut Pc,
        linea: &(dyn Fn() -> Esito<Pc> + Sync),
        qui: &dyn Qui,
    ) -> Esito<Fatto> {
        let d = Domanda::Elenco {
            cartella: self.c.cartella.clone(),
        };
        let Risposta::Elenco { foto, segno } = chiedi(&mut pc.c, &d)?.0 else {
            return inatteso();
        };
        let mut fatto = Fatto {
            segno,
            tutte: foto.len() as u32,
            ..Fatto::default()
        };
        std::fs::create_dir_all(&self.c.locale)?;
        // What is not a plain name here has no place to go.
        let foto: Vec<(FotoPc, PathBuf)> = foto
            .into_iter()
            .filter_map(|f| Some((dentro(&self.c.locale, &f.posto)?, f)))
            .map(|(p, f)| (f, p))
            .collect();
        if foto.is_empty() && !self.voci.is_empty() {
            // A card pulled out leaves an empty folder: nobody deletes every photo so.
            fatto.errore = Some("empty".into());
            return Ok(fatto);
        }
        self.sparite(&foto, qui, &mut fatto)?;

        // Edits first: they are small, and what the user waits for.
        for (f, p) in &foto {
            if qui.basta() {
                break;
            }
            match self.modifiche(pc, f, p, qui, &mut fatto) {
                Ok(true) => {}
                Ok(false) => fatto.restano += 1,
                Err(e @ (Errore::Io(_) | Errore::Rifiutato)) => {
                    self.salva()?;
                    return Err(e);
                }
                Err(e) => {
                    fatto.restano += 1;
                    fatto.errore.get_or_insert(format!("{}: {e}", f.posto));
                }
            }
        }
        self.salva()?;
        self.pixel(&foto, linea, qui, &mut fatto)?;
        self.nuove(pc, &foto, qui, &mut fatto)?;
        self.salva()?;
        fatto.fatte = foto
            .iter()
            .filter(|(f, _)| {
                self.voci
                    .get(&f.posto)
                    .is_some_and(|v| v.tolta || v.versione == self.voluta(f))
            })
            .count() as u32;
        Ok(fatto)
    }

    /// Photos the computer does not have any more: moved there, or gone.
    fn sparite(
        &mut self,
        foto: &[(FotoPc, PathBuf)],
        qui: &dyn Qui,
        fatto: &mut Fatto,
    ) -> Esito<()> {
        let ci_sono: HashSet<&str> = foto.iter().map(|(f, _)| f.posto.as_str()).collect();
        let via: Vec<String> = self
            .voci
            .keys()
            .filter(|k| !ci_sono.contains(k.as_str()))
            .cloned()
            .collect();
        for vecchio in via {
            if qui.basta() {
                break;
            }
            let Some(p) = dentro(&self.c.locale, &vecchio) else {
                self.voci.remove(&vecchio);
                continue;
            };
            let v = self.voci.get(&vecchio).cloned().unwrap_or_default();
            // The same photo under another name, with nothing in its place here.
            let nuovo = foto.iter().find(|(f, d)| {
                v.byte > 0
                    && (f.byte, f.quando) == (v.byte, v.quando)
                    && !self.voci.contains_key(&f.posto)
                    && !d.exists()
            });
            fatto.mosse = true;
            if let Some((f, d)) = nuovo {
                if let Some(c) = d.parent() {
                    std::fs::create_dir_all(c)?;
                }
                if p.exists() {
                    std::fs::rename(&p, d)?;
                }
                let (a, b) = (sidecar::percorso(&p), sidecar::percorso(d));
                if a.exists() {
                    std::fs::rename(a, b)?;
                }
                let base = self.file_base(&vecchio);
                if base.exists() {
                    std::fs::rename(base, self.file_base(&f.posto))?;
                }
                self.voci.remove(&vecchio);
                self.voci.insert(f.posto.clone(), v);
                continue;
            }
            let ora = sidecar::leggi(&sidecar::percorso(&p)).ok().flatten();
            if ora.is_some() && ora.as_ref().map(impronta) != v.base {
                fatto.orfane += 1;
                continue;
            }
            via_da_qui(&p);
            let _ = std::fs::remove_file(self.file_base(&vecchio));
            self.voci.remove(&vecchio);
        }
        Ok(())
    }

    /// Puts one photo's edits in step: `false` when they changed again meanwhile.
    fn modifiche(
        &mut self,
        pc: &mut Pc,
        f: &FotoPc,
        p: &Path,
        qui: &dyn Qui,
        fatto: &mut Fatto,
    ) -> Esito<bool> {
        let v = self.voci.entry(f.posto.clone()).or_default();
        (v.byte, v.quando) = (f.byte, f.quando);
        if v.base == f.impronta && v.visto == visto(p) {
            return Ok(true);
        }
        if v.tolta {
            return Ok(true);
        }
        let base = v.base.clone();
        let no = |e: String| Errore::Protocollo(e);
        let mia = sidecar::leggi(&sidecar::percorso(p)).map_err(|e| no(e.to_string()))?;
        let mia_i = mia.as_ref().map(impronta);
        if mia_i == f.impronta {
            self.daccordo(&f.posto, p, mia.as_ref())?;
            return Ok(true);
        }
        let cartella = self.c.cartella.clone();
        if let Some(mia) = &mia
            && f.impronta == base
            && mia_i != base
        {
            // Only this device changed it.
            if pc.scrivi(&cartella, &f.posto, base.as_deref(), mia)? {
                self.daccordo(&f.posto, p, Some(mia))?;
                fatto.mandate += 1;
                return Ok(true);
            }
        }
        let (sua, sua_i) = pc.modifiche(&cartella, &f.posto)?;
        let Some(sua) = sua else {
            // The computer's were taken away; they stay here until edited again.
            if let Some(mia) = &mia
                && pc.scrivi(&cartella, &f.posto, None, mia)?
            {
                self.daccordo(&f.posto, p, Some(mia))?;
                return Ok(true);
            }
            return Ok(false);
        };
        pc.risorse(&sua.impostazioni, false)?;
        if !sua.impostazioni.erase.is_empty() {
            let t = pc.toppe(&cartella, &f.posto)?;
            cancella::metti_toppe(p, &sua.impostazioni, &t);
        }
        if let Some(c) = p.parent() {
            std::fs::create_dir_all(c)?;
        }
        let soltanto_sua = mia.is_none() || mia_i == base;
        let nuova = match &mia {
            Some(mia) if !soltanto_sua => {
                let vecchia = self.base(&f.posto);
                unione::unisci(vecchia.as_ref(), &sua, mia, [&pc.nome, &qui.nome()])
            }
            _ => sua.clone(),
        };
        // Here first, then there: whatever stops in between, the next round starts from what the
        // computer had, and finds this device's share still to send.
        if !qui.scrivi(p, mia_i.as_deref(), nuova.clone()).map_err(no)? {
            return Ok(false);
        }
        fatto.cambiate.push(p.to_path_buf());
        self.daccordo(&f.posto, p, Some(&sua))?;
        if soltanto_sua {
            return Ok(true);
        }
        // Not agreed until it is sent.
        self.voci.entry(f.posto.clone()).or_default().visto = (0, 0);
        if !pc.scrivi(&cartella, &f.posto, sua_i.as_deref(), &nuova)? {
            return Ok(false);
        }
        fatto.mandate += 1;
        self.daccordo(&f.posto, p, Some(&nuova))?;
        Ok(true)
    }

    /// Fetches the photos that are missing or changed, or gives their names a place.
    fn pixel(
        &mut self,
        foto: &[(FotoPc, PathBuf)],
        linea: &(dyn Fn() -> Esito<Pc> + Sync),
        qui: &dyn Qui,
        fatto: &mut Fatto,
    ) -> Esito<()> {
        let mut coda = VecDeque::new();
        let tutte = foto.len() as u32;
        for (f, p) in foto {
            let voluta = self.voluta(f);
            let v = self.voci.entry(f.posto.clone()).or_default();
            let lungo = std::fs::metadata(p).ok().map(|m| m.len());
            let vuota = self.c.modo == Modo::AlVolo || f.byte == 0;
            if v.tolta {
                continue;
            }
            if !v.versione.is_empty() && lungo.is_none() {
                // Deleted on this device: the computer keeps it, and it does not come back.
                v.tolta = true;
                continue;
            }
            if v.versione == voluta {
                continue;
            }
            // A file nobody here put: the user's own, with the same name by chance.
            if v.versione.is_empty() && lungo.is_some_and(|n| n > 0) && !ridotta::e_file_ridotto(p)
            {
                if lungo == Some(f.byte) && self.c.modo == Modo::Originali {
                    v.versione = voluta;
                    v.qui = f.byte;
                    continue;
                }
                std::fs::rename(p, accanto(p))?;
            }
            if vuota {
                if let Some(c) = p.parent() {
                    std::fs::create_dir_all(c)?;
                }
                std::fs::write(p, [])?;
                v.versione = voluta;
                v.qui = 0;
                fatto.mosse = true;
                continue;
            }
            coda.push_back((f, p, voluta));
        }
        let gia = tutte - coda.len() as u32;
        qui.avanza(gia, tutte, 0);
        if coda.is_empty() {
            return Ok(());
        }
        let insieme = coda.len().min(3);
        let coda = Mutex::new((coda, gia));
        let arrivate = Mutex::new(Vec::new());
        let guasti: Mutex<(u32, Option<Errore>, Option<String>)> = Mutex::default();
        let (lato, cartella) = (self.lato(), self.c.cartella.clone());
        std::thread::scope(|t| {
            for _ in 0..insieme {
                t.spawn(|| {
                    let mut pc = match linea() {
                        Ok(pc) => pc,
                        Err(e) => {
                            guasti.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(e);
                            return;
                        }
                    };
                    loop {
                        if qui.basta() {
                            return;
                        }
                        let Some((f, p, voluta)) = coda
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                            .pop_front()
                        else {
                            return;
                        };
                        let quante = || coda.lock().unwrap_or_else(PoisonError::into_inner).1;
                        let gia = |n| qui.avanza(quante(), tutte, n);
                        let lato = lato.filter(|_| f.riducibile);
                        let r = p
                            .parent()
                            .map_or(Ok(()), std::fs::create_dir_all)
                            .map_err(Errore::Io)
                            .and_then(|()| {
                                pc.prendi(&cartella, f, lato, p, &voluta, &gia, &|| qui.basta())
                            });
                        match r {
                            Ok(Some(n)) => {
                                arrivate
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner)
                                    .push((f.posto.clone(), voluta, n));
                                coda.lock().unwrap_or_else(PoisonError::into_inner).1 += 1;
                                gia(0);
                            }
                            Ok(None) => return,
                            Err(Errore::Protocollo(e)) => {
                                let mut g = guasti.lock().unwrap_or_else(PoisonError::into_inner);
                                g.0 += 1;
                                g.2.get_or_insert(format!("{}: {e}", f.posto));
                            }
                            Err(e) => {
                                guasti.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(e);
                                return;
                            }
                        }
                    }
                });
            }
        });
        for (posto, versione, n) in arrivate
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
        {
            let v = self.voci.entry(posto).or_default();
            v.versione = versione;
            v.qui = n;
            fatto.mosse = true;
        }
        self.salva()?;
        let (n, rotta, errore) = guasti.into_inner().unwrap_or_else(PoisonError::into_inner);
        fatto.restano += n + coda
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .len() as u32;
        if let Some(e) = errore {
            fatto.errore.get_or_insert(e);
        }
        rotta.map_or(Ok(()), Err)
    }

    /// Photos put in the folder on this device go to the computer.
    fn nuove(
        &mut self,
        pc: &mut Pc,
        foto: &[(FotoPc, PathBuf)],
        qui: &dyn Qui,
        fatto: &mut Fatto,
    ) -> Esito<()> {
        let sue: HashSet<&Path> = foto.iter().map(|(_, p)| p.as_path()).collect();
        // Copies after the photos they are of.
        let mut mie = kroma_motore::scheda::dentro(&self.c.locale, |p| {
            viaggia(&self.c.locale, p) && qui.e_foto(p)
        });
        mie.sort_by_key(|p| copie::e_copia(p));
        for p in mie {
            if qui.basta() {
                return Ok(());
            }
            let Some(posto) = posto(&self.c.locale, &p) else {
                continue;
            };
            if sue.contains(p.as_path()) || self.voci.contains_key(&posto) {
                continue;
            }
            // A reduced photo is of a photo of the computer's: it has nothing to learn from it.
            if ridotta::e_file_ridotto(&p) {
                continue;
            }
            match self.porta(pc, &posto, &p, qui) {
                Ok(true) => {
                    fatto.mandate += 1;
                    fatto.tutte += 1;
                }
                Ok(false) => fatto.restano += 1,
                Err(Errore::Protocollo(e)) => {
                    fatto.restano += 1;
                    fatto.errore.get_or_insert(format!("{posto}: {e}"));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn porta(&mut self, pc: &mut Pc, posto: &str, p: &Path, qui: &dyn Qui) -> Esito<bool> {
        use std::io::Read;
        let m = std::fs::metadata(p)?;
        // Still being copied: the next round finds it whole.
        if m.len() == 0 && !copie::e_copia(p) || ora().saturating_sub(secondi(&m)) < 2 {
            return Ok(false);
        }
        let mut f = std::fs::File::open(p)?;
        let mut da = 0;
        loop {
            if qui.basta() {
                return Ok(false);
            }
            let mut b = Vec::new();
            (&mut f).take(PEZZO).read_to_end(&mut b)?;
            let d = Domanda::Porta {
                cartella: self.c.cartella.clone(),
                foto: posto.to_owned(),
                da,
                lungo: m.len(),
                quando: secondi(&m),
            };
            chiedi_con(&mut pc.c, &d, &b)?;
            da += b.len() as u64;
            qui.avanza(0, 0, b.len() as u64);
            if da >= m.len() {
                break;
            }
            if b.is_empty() {
                return Ok(false);
            }
        }
        let s = sidecar::leggi(&sidecar::percorso(p)).ok().flatten();
        if let Some(s) = &s {
            pc.scrivi(&self.c.cartella, posto, None, s)?;
        }
        let v = self.voci.entry(posto.to_owned()).or_default();
        (v.byte, v.quando) = (m.len(), secondi(&m));
        // What it would be if it had come from there: a reduced one takes its place later.
        v.versione = versione(m.len(), secondi(&m), None, "");
        v.qui = m.len();
        self.daccordo(posto, p, s.as_ref())?;
        Ok(true)
    }

    /// Whether everything here is on the computer too, as the last round left it.
    fn in_pari(&self) -> bool {
        self.voci.iter().all(|(k, v)| {
            let Some(p) = dentro(&self.c.locale, k) else {
                return true;
            };
            visto(&p) == v.visto
                || sidecar::leggi(&sidecar::percorso(&p))
                    .is_ok_and(|s| s.is_none() || s.as_ref().map(impronta) == v.base)
        })
    }

    /// Ends it: sends what is left to send, then takes the copies away from this device. When
    /// anything could not be sent nothing is deleted. How many files of the user's own are left.
    pub fn finisci(&mut self, pc: &mut Pc, qui: &dyn Qui) -> Esito<u32> {
        // The photos still to fetch are not wanted any more.
        let modo = std::mem::replace(&mut self.c.modo, Modo::Originali);
        let mut esito = Err(Errore::Annullato);
        for _ in 0..3 {
            let r = self.ultimo(pc, qui);
            match r {
                Ok(f) if f.restano == 0 && f.orfane == 0 && self.in_pari() => {
                    esito = Ok(());
                    break;
                }
                Ok(f) => {
                    esito = Err(Errore::Protocollo(
                        f.errore.unwrap_or_else(|| "edits not sent".into()),
                    ));
                }
                Err(e) => {
                    esito = Err(e);
                    break;
                }
            }
        }
        self.c.modo = modo;
        esito?;
        Ok(self.cancella())
    }

    /// A round without fetching photos.
    fn ultimo(&mut self, pc: &mut Pc, qui: &dyn Qui) -> Esito<Fatto> {
        let d = Domanda::Elenco {
            cartella: self.c.cartella.clone(),
        };
        let Risposta::Elenco { foto, .. } = chiedi(&mut pc.c, &d)?.0 else {
            return inatteso();
        };
        let foto: Vec<(FotoPc, PathBuf)> = foto
            .into_iter()
            .filter_map(|f| Some((dentro(&self.c.locale, &f.posto)?, f)))
            .map(|(p, f)| (f, p))
            .collect();
        let mut fatto = Fatto::default();
        if foto.is_empty() && !self.voci.is_empty() {
            return Err(Errore::Protocollo("empty".into()));
        }
        self.sparite(&foto, qui, &mut fatto)?;
        for (f, p) in &foto {
            // Only what this device has edits of.
            if self.voci.contains_key(&f.posto)
                && sidecar::percorso(p).exists()
                && !self.modifiche(pc, f, p, qui, &mut fatto)?
            {
                fatto.restano += 1;
            }
        }
        self.nuove(pc, &foto, qui, &mut fatto)?;
        self.salva()?;
        Ok(fatto)
    }

    /// Takes away the copies: only the files that came from the computer or are on it.
    fn cancella(&mut self) -> u32 {
        let mut cartelle: Vec<PathBuf> = vec![self.c.locale.clone()];
        for (k, v) in &self.voci {
            let Some(p) = dentro(&self.c.locale, k) else {
                continue;
            };
            // Not the file that was there: someone put another in its place.
            let sua = std::fs::metadata(&p).map_or(true, |m| m.len() == v.qui || v.qui == 0);
            if sua {
                via_da_qui(&p);
            }
            let mut c = p.parent();
            while let Some(d) = c.filter(|d| d.starts_with(&self.c.locale)) {
                if !cartelle.iter().any(|x| x == d) {
                    cartelle.push(d.to_path_buf());
                }
                c = d.parent();
            }
        }
        self.voci.clear();
        let _ = std::fs::remove_dir_all(&self.dir);
        let restano = kroma_motore::scheda::dentro(&self.c.locale, |_| true).len() as u32;
        // The folders left empty, the innermost first.
        cartelle.sort_by_key(|c| std::cmp::Reverse(c.components().count()));
        for c in cartelle {
            let _ = std::fs::remove_file(c.join(".nomedia"));
            let _ = std::fs::remove_dir(c);
        }
        restano
    }

    /// Forgets the folder and deletes the copies without the computer: what was not sent is lost.
    pub fn abbandona(&mut self) -> u32 {
        self.cancella()
    }

    /// How many photos have edits the computer has not got yet.
    #[must_use]
    pub fn da_mandare(&self) -> u32 {
        self.voci
            .iter()
            .filter(|(k, v)| {
                dentro(&self.c.locale, k).is_some_and(|p| {
                    visto(&p) != v.visto
                        && sidecar::leggi(&sidecar::percorso(&p))
                            .ok()
                            .flatten()
                            .is_some_and(|s| Some(impronta(&s)) != v.base)
                })
            })
            .count() as u32
    }
}

/// Fetches the photo at `posto` when it is opened, for [`Modo::AlVolo`]: its bytes, which
/// from now on are its file.
pub fn al_volo(c: &Collegata, pc: &mut Pc, posto: &str) -> Esito<Vec<u8>> {
    let p = dentro(&c.locale, posto).ok_or(Errore::Rifiutato)?;
    let lato = Some(LATO_AL_VOLO);
    let (mut b, mut quando) = (Vec::new(), String::new());
    loop {
        let d = Domanda::Leggi {
            cartella: c.cartella.clone(),
            foto: posto.to_owned(),
            lato,
            da: b.len() as u64,
        };
        let (Risposta::Pezzo { lungo, versione }, nuovi) = chiedi(&mut pc.c, &d)? else {
            return inatteso();
        };
        if !quando.is_empty() && quando != versione {
            (b, quando) = (Vec::new(), String::new());
            continue;
        }
        quando = versione;
        if nuovi.is_empty() && (b.len() as u64) < lungo {
            return inatteso();
        }
        b.extend(nuovi);
        if b.len() as u64 >= lungo {
            break;
        }
    }
    let t = parte(&p);
    std::fs::write(&t, &b)?;
    std::fs::rename(t, &p)?;
    Ok(b)
}

/// Deletes a photo's copy with its edits, and what was left of a download.
fn via_da_qui(p: &Path) {
    let t = parte(p);
    let v = t.with_file_name(format!(
        "{}.v",
        t.file_name().unwrap_or_default().to_string_lossy()
    ));
    for f in [p.to_path_buf(), sidecar::percorso(p), t, v] {
        let _ = std::fs::remove_file(f);
    }
}

/// A free name beside `p`: "a-2.jpg".
fn accanto(p: &Path) -> PathBuf {
    let base = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let est = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| p.with_file_name(format!("{base}-{n}{est}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| p.to_path_buf())
}

#[cfg(test)]
mod prove;
