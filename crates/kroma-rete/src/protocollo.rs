//! What is asked and answered on the line. The device that called asks, the computer answers,
//! one thing at a time; who needs two things at once opens two lines.

use crate::canale::{Canale, Errore};
use kroma_motore::esporta::Opzioni;
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::sidecar::Sidecar;
use kroma_motore::unioni::Unione;
use kroma_motore::{DevelopSettings, Finestra, Sopra};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Goes up when devices with different numbers cannot understand each other.
pub const VERSIONE: u32 = 1;
/// How long [`Domanda::Attendi`] waits for something to change.
pub const ATTESA: Duration = Duration::from_secs(25);
/// Files travel in pieces of this size, so they go on from where they were.
pub const PEZZO: u64 = 4 << 20;

/// A question.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Domanda {
    /// The first one: who calls, and what it speaks.
    Ciao {
        /// The device's name.
        nome: String,
        /// Its [`VERSIONE`].
        versione: u32,
    },
    /// The computer's folders.
    Cartelle,
    /// The photos of a folder, and of those inside it.
    Elenco {
        /// [`CartellaPc::id`].
        cartella: String,
    },
    /// Answers when something changed in the folders since `segno`, or after [`ATTESA`].
    Attendi {
        /// Which folders.
        cartelle: Vec<String>,
        /// The last [`Risposta::Segno`] heard.
        segno: String,
    },
    /// The edits of a photo.
    Modifiche {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
    },
    /// New edits of a photo, made on the ones with this print; else nothing is written.
    Scrivi {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// [`FotoPc::impronta`] they were made on.
        su: Option<String>,
        /// The edits.
        file: Box<Sidecar>,
    },
    /// A piece of a photo's file, from `da`.
    Leggi {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// Reduced to this long edge; `None` for the original.
        lato: Option<u32>,
        /// From which byte.
        da: u64,
    },
    /// A piece of a photo made on the other device; the bytes come with it.
    Porta {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// From which byte.
        da: u64,
        /// The whole file's length: with its last byte it is in place.
        lungo: u64,
        /// When the file was changed, in seconds since 1970.
        quando: u64,
    },
    /// A small picture of a photo as it is edited.
    Miniatura {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
    },
    /// The photo developed by the computer.
    Sviluppa(Box<Sviluppa>),
    /// The photo exported by the computer from its original; then [`Domanda::Esportata`].
    Esporta {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// With these settings.
        impostazioni: Box<DevelopSettings>,
        /// How.
        opzioni: Box<Opzioni>,
    },
    /// A piece of what was exported.
    Esportata {
        /// From which byte.
        da: u64,
    },
    /// A file an edit needs ([`kroma_motore::risorse`]).
    Risorsa {
        /// Its name.
        nome: String,
    },
    /// The same, from the other device; the bytes come with it.
    PortaRisorsa {
        /// Its name.
        nome: String,
    },
    /// What fills the things erased from a photo, one after the other.
    Toppe {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
    },
    /// What the device keeps in step, for the computer to show.
    Tengo(Vec<Tenuta>),
    /// Something the neural networks find on a photo.
    Cerca {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// With these settings.
        impostazioni: Box<DevelopSettings>,
        /// What.
        cosa: Ricerca,
    },
    /// Makes one photo of several of a folder, beside the first: its place is the answer.
    Unisci {
        /// Which folder.
        cartella: String,
        /// The photos' places in it.
        foto: Vec<String>,
        /// What they make.
        tipo: Unione,
    },
    /// Starts one of those above that take long, or [`Domanda::Esporta`], on the side: the answer is
    /// [`Risposta::Lavora`] until it is ready, however long it takes.
    Comincia(Box<Domanda>),
    /// How what was started is going, or its answer.
    Continua,
    /// What was started is not wanted any more.
    Smetti,
    /// The noise of a photo, taken out by the computer: how it is going.
    Pulisci {
        /// Which folder.
        cartella: String,
        /// The photo's place in it.
        foto: String,
        /// With these settings.
        impostazioni: Box<DevelopSettings>,
        /// What is being looked at, in parts of its sides: done first.
        guardata: (f64, f64),
        /// What to do.
        ordine: Ordine,
    },
}

/// What [`Domanda::Pulisci`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ordine {
    /// Clean it, if it is not already.
    Fai,
    /// Stop.
    Ferma,
    /// Download the network it needs.
    Scarica,
    /// Stop downloading.
    FermaScarico,
}

/// How cleaning a photo is going.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pulizia {
    /// The photo's colours are there already: only a network cleans it.
    pub colori: bool,
    /// The network it needs is on the computer, and how many MB it is.
    pub rete: bool,
    /// See `rete`.
    pub mega: u32,
    /// How much of the network was downloaded, while it is.
    pub scarico: Option<f32>,
    /// The download failed.
    pub scarico_fallito: bool,
    /// It is being cleaned: how much is done, and the seconds left.
    pub lavora: bool,
    /// See `lavora`.
    pub quanto: f32,
    /// See `lavora`.
    pub manca: Option<u32>,
    /// The part being looked at is clean.
    pub parte: bool,
    /// All of it is.
    pub pronta: bool,
    /// Why it cannot be: 1 not a photo it knows, 2 it failed, 3 no graphics card.
    pub guasto: u8,
}

/// A photo to develop.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sviluppa {
    /// Which folder.
    pub cartella: String,
    /// The photo's place in it.
    pub foto: String,
    /// With these settings.
    pub impostazioni: DevelopSettings,
    /// Fitted in this size.
    pub misura: (u32, u32),
    /// Only this part of it.
    pub finestra: Option<Finestra>,
    /// What is shown over it.
    pub sopra: Sopra,
    /// The HDR picture too.
    pub hdr: bool,
    /// A control is moving: quick rather than fine.
    pub svelta: bool,
}

/// A folder of the computer's library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartellaPc {
    /// What it is asked for by.
    pub id: String,
    /// Its name.
    pub nome: String,
    /// How many photos.
    pub foto: u32,
    /// How many bytes the originals take.
    pub byte: u64,
    /// How many reduced ones take, more or less.
    pub ridotti: u64,
}

/// A photo of a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FotoPc {
    /// Its place in the folder, with `/` on every system.
    pub posto: String,
    /// The length of its file.
    pub byte: u64,
    /// When the file was changed, in seconds since 1970.
    pub quando: u64,
    /// Whether it is worth reducing: a RAW, or a very large file.
    pub riducibile: bool,
    /// The print of its edits ([`impronta`]); none when it has none.
    pub impronta: Option<String>,
    /// The camera profile of the user's it is decoded with, which is in a reduced photo's pixels.
    pub profilo: String,
}

/// A folder another device keeps in step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tenuta {
    /// [`CartellaPc::id`].
    pub cartella: String,
    /// Reduced photos.
    pub ridotti: bool,
    /// How many photos are there.
    pub fatte: u32,
    /// Out of how many.
    pub tutte: u32,
}

/// An answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Risposta {
    /// To [`Domanda::Ciao`].
    Ciao {
        /// The computer's name.
        nome: String,
        /// Its [`VERSIONE`].
        versione: u32,
    },
    /// To [`Domanda::Cartelle`].
    Cartelle(Vec<CartellaPc>),
    /// To [`Domanda::Elenco`]: the photos, and the sign to wait from.
    Elenco {
        /// The photos.
        foto: Vec<FotoPc>,
        /// For [`Domanda::Attendi`].
        segno: String,
    },
    /// To [`Domanda::Attendi`].
    Segno(String),
    /// To [`Domanda::Modifiche`] and [`Domanda::Scrivi`]: the edits as they are now.
    Modifiche {
        /// Whether those asked for were written.
        scritte: bool,
        /// Their print.
        impronta: Option<String>,
        /// The edits; not sent when they are the ones just written.
        file: Option<Box<Sidecar>>,
    },
    /// The bytes that come with it are a piece of a file this long.
    Pezzo {
        /// The whole length.
        lungo: u64,
        /// Which version of it: another one is read again from the start.
        versione: String,
    },
    /// The bytes that come with it are a developed picture (JPEG).
    Sviluppata {
        /// How long the JPEG is: the HDR part follows ([`crate::casa`]).
        base: u32,
        /// The stops of the HDR part, when there is one.
        stop: Option<f32>,
    },
    /// The bytes that come with it are pieces of these lengths.
    Pezzi(Vec<u32>),
    /// To [`Domanda::Cerca`]; fillings come as [`Risposta::Pezzi`].
    Trovato(Box<Trovato>),
    /// What was started is not ready; how much of it is, when it can be told.
    Lavora {
        /// 0 to 1.
        quanto: f32,
    },
    /// To [`Domanda::Pulisci`].
    Pulizia(Pulizia),
    /// Done; the names are the folders the device should stop keeping.
    Fatto(Vec<String>),
    /// It could not, and why.
    Errore(String),
}

/// The print of a photo's edits: two devices with the same one have the same edits.
#[must_use]
pub fn impronta(s: &Sidecar) -> String {
    use sha2::Digest;
    let mut s = s.clone();
    s.xmp = None;
    let v = serde_json::to_value(&s)
        .and_then(|v| serde_json::to_vec(&v))
        .unwrap_or_default();
    crate::esadecimale(&sha2::Sha256::digest(v)[..12])
}

fn leggi<T: DeserializeOwned>(b: &[u8]) -> Result<T, Errore> {
    serde_json::from_slice(b).map_err(|e| Errore::Protocollo(e.to_string()))
}

fn scrivi<T: Serialize>(t: &T) -> Result<Vec<u8>, Errore> {
    serde_json::to_vec(t).map_err(|e| Errore::Protocollo(e.to_string()))
}

/// Asks, with some bytes, and hears the answer and its bytes.
pub fn chiedi_con(
    c: &mut Canale,
    d: &Domanda,
    corpo: &[u8],
) -> Result<(Risposta, Vec<u8>), Errore> {
    c.manda(&scrivi(d)?, corpo)?;
    let (t, b) = c.ricevi()?;
    match leggi(&t)? {
        Risposta::Errore(e) => Err(Errore::Protocollo(e)),
        r => Ok((r, b)),
    }
}

/// [`chiedi_con`] nothing else.
pub fn chiedi(c: &mut Canale, d: &Domanda) -> Result<(Risposta, Vec<u8>), Errore> {
    chiedi_con(c, d, &[])
}

/// What is answered to a question, with the bytes that go with it.
type Risponde = Result<(Risposta, Vec<u8>), String>;

/// Hears a question and answers what `f` says, until the other hangs up.
pub(crate) fn ascolta(
    c: &mut Canale,
    f: &mut dyn FnMut(Domanda, Vec<u8>) -> Risponde,
) -> Result<(), Errore> {
    loop {
        let (t, b) = c.ricevi()?;
        let (r, b) = match leggi::<Domanda>(&t) {
            Ok(d) => f(d, b).unwrap_or_else(|e| (Risposta::Errore(e), Vec::new())),
            // A newer device asks something this one does not know.
            Err(e) => (Risposta::Errore(e.to_string()), Vec::new()),
        };
        c.manda(&scrivi(&r)?, &b)?;
    }
}
