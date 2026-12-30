//! The other devices: the phones paired with this computer, which it answers, and the computers
//! this device is paired with, whose folders it keeps in step or opens from there
//! ([`crate::lontano`]).
//!
//! What is remembered is in `dispositivi.json`, beside the settings; this device's private key
//! is in a file of its own that only the user can read. Nothing is open on the network until a
//! device is paired or the page with the code is on the screen.

use crate::lontano;
use crate::ui::{
    CartellaDati, ComputerDati, ConflittoDati, Dispositivi, MainWindow, TelefonoDati, Tema,
    TenutaDati, TipoAptico, TrovatoDati,
};
use kroma_motore::Rgba8;
use kroma_motore::sidecar::Sidecar;
use kroma_rete::canale::{self, Altro, Chiavi, Errore, Portiere};
use kroma_rete::casa::{self, Acceso, Casa};
use kroma_rete::cerca::{self, Trovato};
use kroma_rete::codice::Invito;
use kroma_rete::copia::{Collegata, Modo};
use kroma_rete::protocollo::Tenuta;
use kroma_rete::{da_esadecimale, esadecimale, id_di};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A device paired with this computer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Telefono {
    chiave: String,
    nome: String,
    /// The folders it said it keeps.
    tiene: Vec<Tenuta>,
    /// When it was last here, in seconds since 1970.
    visto: u64,
    /// Folders it is asked to stop keeping.
    finire: Vec<String>,
}

/// A computer this device is paired with.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Computer {
    /// Its public key, in hexadecimal.
    pub chiave: String,
    /// Its name.
    pub nome: String,
    /// Where it was, the last place first.
    pub indirizzi: Vec<SocketAddr>,
}

impl Computer {
    /// [`id_di`] its key.
    pub fn id(&self) -> String {
        da_esadecimale(&self.chiave).map_or_else(String::new, |k| id_di(&k))
    }
}

/// A folder of a computer on this device, and what is to become of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cartella {
    #[serde(flatten)]
    pub c: Collegata,
    /// To be ended as soon as the computer is there.
    #[serde(default)]
    pub finire: bool,
    /// And begun again like this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poi: Option<Modo>,
}

/// All that is remembered.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Memoria {
    nome: String,
    visibile: bool,
    telefoni: Vec<Telefono>,
    /// The computers this device goes to.
    pub computer: Vec<Computer>,
    /// Their folders here.
    pub cartelle: Vec<Cartella>,
    /// Photos edited apart, waiting for the user.
    pub conflitti: Vec<PathBuf>,
}

impl Default for Memoria {
    fn default() -> Self {
        Self {
            nome: String::new(),
            visibile: true,
            telefoni: Vec::new(),
            computer: Vec::new(),
            cartelle: Vec::new(),
            conflitti: Vec::new(),
        }
    }
}

static MEMORIA: Mutex<Option<Memoria>> = Mutex::new(None);
static DIR: OnceLock<PathBuf> = OnceLock::new();
static CHIAVI: OnceLock<Chiavi> = OnceLock::new();
static APP: OnceLock<slint::Weak<MainWindow>> = OnceLock::new();
/// The folders of the library: what the other devices may ask for.
static CARTELLE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// The service, while it is on.
static CASA: Mutex<Option<Acceso>> = Mutex::new(None);
/// The page is on the screen: pairing is open.
static PAGINA: AtomicBool = AtomicBool::new(false);
/// The secret of the code on the screen, good for one pairing.
static SEGRETO: Mutex<Option<[u8; 32]>> = Mutex::new(None);
/// How many lines each device has open.
static LINEE: Mutex<Option<HashMap<[u8; 32], u32>>> = Mutex::new(None);
/// Who waits for the user to compare the digits.
static RISPOSTA: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);
/// The computers found on the network.
static TROVATI: Mutex<Vec<Trovato>> = Mutex::new(Vec::new());
/// Looking for them.
static CERCA: AtomicBool = AtomicBool::new(false);
/// Kroma runs as on a phone: it goes to a computer, and answers nobody.
static TELEFONO: AtomicBool = AtomicBool::new(false);

/// The value in a lock, whoever panicked with it.
pub fn apri<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Looks at what is remembered.
pub fn leggi<R>(f: impl FnOnce(&Memoria) -> R) -> R {
    f(apri(&MEMORIA).get_or_insert_default())
}

/// Changes what is remembered, and saves it.
pub fn cambia<R>(f: impl FnOnce(&mut Memoria) -> R) -> R {
    let mut m = apri(&MEMORIA);
    let m = m.get_or_insert_default();
    let r = f(m);
    if let Some(d) = DIR.get() {
        let (file, t) = (d.join("dispositivi.json"), d.join("dispositivi.tmp"));
        let scritto = std::fs::create_dir_all(d)
            .and_then(|()| std::fs::write(&t, serde_json::to_vec_pretty(m)?))
            .and_then(|()| std::fs::rename(&t, &file));
        if let Err(e) = scritto {
            avviso!("cannot save the devices: {e}");
        }
    }
    r
}

/// This device's keys, made the first time they are needed.
pub fn chiavi() -> Option<&'static Chiavi> {
    if let Some(k) = CHIAVI.get() {
        return Some(k);
    }
    let file = DIR.get()?.join("dispositivo.chiave");
    let k = std::fs::read(&file)
        .ok()
        .filter(|b| b.len() == 64)
        .and_then(|b| {
            Some(Chiavi {
                privata: b[..32].try_into().ok()?,
                pubblica: b[32..].try_into().ok()?,
            })
        });
    let k = match k {
        Some(k) => k,
        None => {
            let k = Chiavi::nuove()
                .inspect_err(|e| avviso!("cannot make this device's key: {e}"))
                .ok()?;
            if let Err(e) = scrivi_chiave(&file, &[k.privata, k.pubblica].concat()) {
                avviso!("cannot keep this device's key: {e}");
                return None;
            }
            k
        }
    };
    let _ = CHIAVI.set(k);
    CHIAVI.get()
}

/// Writes the key where only the user reads it.
fn scrivi_chiave(file: &Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(file)?.write_all(b)
}

/// What the system calls this device.
fn nome_di_sistema() -> String {
    #[cfg(target_os = "android")]
    let n = std::process::Command::new("getprop")
        .arg("ro.product.model")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(not(target_os = "android"))]
    let n = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| std::env::var("HOSTNAME").ok());
    pulito(&n.unwrap_or_default()).unwrap_or_else(|| "Kroma".into())
}

/// A name fit to be shown.
fn pulito(n: &str) -> Option<String> {
    let n: String = n.chars().filter(|c| !c.is_control()).take(40).collect();
    let n = n.trim();
    (!n.is_empty()).then(|| n.to_owned())
}

/// This device's name.
pub fn nome() -> String {
    let n = leggi(|m| m.nome.clone());
    if n.is_empty() { nome_di_sistema() } else { n }
}

/// Where this module and [`lontano`] keep their files.
pub fn dir() -> Option<PathBuf> {
    DIR.get().cloned()
}

/// Whether Kroma runs as on a phone.
pub fn telefono() -> bool {
    TELEFONO.load(Ordering::Relaxed)
}

/// Does `f` on the UI thread.
pub fn sulla_finestra(f: impl FnOnce(MainWindow) + Send + 'static) {
    if let Some(w) = APP.get() {
        let _ = w.upgrade_in_event_loop(f);
    }
}

/// Whether the user is looking at the page of the devices.
pub fn pagina_aperta() -> bool {
    PAGINA.load(Ordering::SeqCst)
}

/// Seconds since 1970.
fn ora() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Connects the page, and wakes up what was paired.
pub fn avvia(app: &MainWindow, config: Option<PathBuf>) {
    let _ = APP.set(app.as_weak());
    TELEFONO.store(app.global::<Tema>().get_android(), Ordering::Relaxed);
    if let Some(d) = config {
        let m = std::fs::read(d.join("dispositivi.json"))
            .ok()
            .and_then(|b| {
                serde_json::from_slice::<Memoria>(&b)
                    .inspect_err(|e| avviso!("ignoring unreadable devices: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        *apri(&MEMORIA) = Some(m);
        let _ = DIR.set(d);
    }
    collega_pagina(app);
    lontano::avvia();
    crate::conflitti::avvia(app);
    mostra(app);
    accendi();
}

fn collega_pagina(app: &MainWindow) {
    let g = app.global::<Dispositivi>();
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
    collega!(on_apri, |app| pagina(&app, true));
    collega!(on_chiudi, |app| pagina(&app, false));
    collega!(on_rinomina, |app, n| {
        cambia(|m| m.nome = pulito(&n).unwrap_or_default());
        nuovo_codice();
        mostra(&app);
    });
    collega!(on_visibile_cambiato, |app, v| {
        cambia(|m| m.visibile = v);
        accendi();
        mostra(&app);
    });
    collega!(on_uguali, |_app, si| rispondi(si));
    collega!(on_dimentica_telefono, |app, i| {
        cambia(|m| {
            if (i as usize) < m.telefoni.len() {
                m.telefoni.remove(i as usize);
            }
        });
        crate::aptica::vibra(TipoAptico::Conferma);
        accendi();
        mostra(&app);
    });
    collega!(on_finisci_telefono, |app, i, cartella| {
        cambia(|m| {
            if let Some(t) = m.telefoni.get_mut(i as usize)
                && !t.finire.iter().any(|c| *c == cartella.as_str())
            {
                t.finire.push(cartella.to_string());
            }
        });
        mostra(&app);
    });
    collega!(on_cerca, |app, si| cerca_computer(&app, si));
    collega!(on_associa, |app, i| {
        let t = apri(&TROVATI).get(i as usize).cloned();
        if let Some(t) = t {
            associa_trovato(&app, t);
        }
    });
    collega!(on_inquadra, |app, si| crate::inquadra::commuta(&app, si));
    collega!(on_dimentica_computer, |app, i| {
        let id = cambia(|m| {
            let i = i as usize;
            let id = m.computer.get(i)?.id();
            // Its folders end first.
            if m.cartelle.iter().any(|c| c.c.pc == id) {
                return None;
            }
            m.computer.remove(i);
            Some(id)
        });
        if let Some(id) = id {
            lontano::lascia(&id);
            crate::aptica::vibra(TipoAptico::Conferma);
        }
        mostra(&app);
    });
    collega!(on_tieni, |app, i, cartella, modo| {
        let modo = match modo {
            1 => Modo::Ridotti,
            2 => Modo::Originali,
            _ => Modo::AlVolo,
        };
        tieni(&app, i as usize, &cartella, modo);
    });
    collega!(on_finisci, |app, i, cartella| finisci(
        &app, i as usize, &cartella
    ));
    collega!(on_abbandona, |app, i, cartella| {
        if let Some(c) = trova(i as usize, &cartella) {
            lontano::abbandona(&app, &c.c);
        }
    });
    collega!(on_aggiorna, |_app| lontano::sveglia_tutti());
}

/// The page opened or closed.
fn pagina(app: &MainWindow, si: bool) {
    PAGINA.store(si, Ordering::SeqCst);
    let g = app.global::<Dispositivi>();
    g.set_aperta(si);
    g.set_errore(SharedString::new());
    if si {
        crate::aptica::vibra(TipoAptico::Scatto);
        lontano::sveglia_tutti();
        if telefono() || leggi(|m| m.computer.is_empty() && m.telefoni.is_empty()) {
            cerca_computer(app, telefono());
        }
    } else {
        *apri(&SEGRETO) = None;
        rispondi(false);
        CERCA.store(false, Ordering::SeqCst);
        crate::inquadra::commuta(app, false);
    }
    accendi();
    mostra(app);
}

/// Turns the service on or off, as things are now, then makes the code anew. On a worker.
fn accendi() {
    if telefono() {
        return;
    }
    static ORDINE: Mutex<()> = Mutex::new(());
    std::thread::spawn(|| {
        let _uno = apri(&ORDINE);
        let serve = PAGINA.load(Ordering::SeqCst) || leggi(|m| !m.telefoni.is_empty());
        let serve = serve && leggi(|m| m.visibile);
        let acceso = apri(&CASA).is_some();
        if serve && !acceso {
            let (Some(k), Some(d)) = (chiavi(), dir()) else {
                return;
            };
            match casa::accendi(Arc::new(Qui), k.clone(), d.join("ridotte")) {
                Ok(a) => *apri(&CASA) = Some(a),
                Err(e) => avviso!("cannot answer the other devices: {e}"),
            }
        } else if !serve && acceso {
            *apri(&CASA) = None;
            // Its port is free a moment later.
            std::thread::sleep(Duration::from_millis(400));
        }
        if PAGINA.load(Ordering::SeqCst) {
            nuovo_codice();
        }
    });
}

/// Makes a new code to pair with, and shows it.
fn nuovo_codice() {
    let porta = apri(&CASA).as_ref().map(|a| a.porta);
    let codice = porta.and_then(|porta| {
        let segreto = canale::casuali().ok()?;
        *apri(&SEGRETO) = Some(segreto);
        let i = Invito {
            chiave: chiavi()?.pubblica,
            segreto,
            indirizzi: cerca::miei()
                .into_iter()
                .map(|ip| SocketAddr::new(ip, porta))
                .collect(),
            nome: nome(),
        };
        (!i.indirizzi.is_empty()).then(|| kroma_rete::codice::disegna(&i.testo()))?
    });
    if codice.is_none() {
        *apri(&SEGRETO) = None;
    }
    let img = codice.map(|(n, v)| {
        // Each square is a pixel, with the white border readers want.
        let lato = n + 8;
        let mut b = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(lato as u32, lato as u32);
        for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
            let (x, y) = (i % lato, i / lato);
            let nero = (4..n + 4).contains(&x) && (4..n + 4).contains(&y) && v[(y - 4) * n + x - 4];
            let c = if nero { 0 } else { 255 };
            *p = slint::Rgba8Pixel::new(c, c, c, 255);
        }
        b
    });
    sulla_finestra(move |app| {
        let g = app.global::<Dispositivi>();
        g.set_codice_pronto(img.is_some());
        if let Some(b) = img {
            g.set_codice(slint::Image::from_rgba8(b));
        }
    });
}

/// Shows the digits and waits for the user to say whether they are the same.
fn confronta(altro: &Altro, numeri: &str) -> bool {
    let (tx, rx) = mpsc::channel();
    {
        let mut r = apri(&RISPOSTA);
        if r.is_some() {
            return false;
        }
        *r = Some(tx);
    }
    let (nome, n) = (altro.nome.clone(), numeri.to_owned());
    sulla_finestra(move |app| {
        let g = app.global::<Dispositivi>();
        g.set_numeri_di(nome.into());
        g.set_numeri(n.into());
        crate::aptica::vibra(TipoAptico::Conferma);
    });
    let si = rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false);
    *apri(&RISPOSTA) = None;
    sulla_finestra(|app| app.global::<Dispositivi>().set_numeri(SharedString::new()));
    si
}

fn rispondi(si: bool) {
    if let Some(tx) = apri(&RISPOSTA).as_ref() {
        let _ = tx.send(si);
    }
}

/// Looks for computers on the network until told otherwise, or the page is closed.
fn cerca_computer(app: &MainWindow, si: bool) {
    app.global::<Dispositivi>().set_cercando(si);
    if CERCA.swap(si, Ordering::SeqCst) || !si {
        return;
    }
    std::thread::spawn(|| {
        let mio = chiavi().map(|k| id_di(&k.pubblica));
        while CERCA.load(Ordering::SeqCst) && PAGINA.load(Ordering::SeqCst) {
            let mut v = cerca::chiama(Duration::from_millis(1500), &|_| {
                !CERCA.load(Ordering::SeqCst)
            });
            let noti: Vec<String> = leggi(|m| m.computer.iter().map(Computer::id).collect());
            v.retain(|t| Some(&t.id) != mio.as_ref() && !noti.contains(&t.id));
            let cambiati = {
                let mut t = apri(&TROVATI);
                let c = *t != v;
                *t = v;
                c
            };
            if cambiati {
                sulla_finestra(|app| mostra(&app));
            }
            std::thread::sleep(Duration::from_millis(700));
        }
        CERCA.store(false, Ordering::SeqCst);
        sulla_finestra(|app| app.global::<Dispositivi>().set_cercando(false));
    });
}

/// Pairs with a computer found on the network, by the digits.
fn associa_trovato(app: &MainWindow, t: Trovato) {
    let g = app.global::<Dispositivi>();
    if g.get_associando() {
        return;
    }
    g.set_associando(true);
    g.set_errore(SharedString::new());
    std::thread::spawn(move || {
        let esito = chiavi()
            .ok_or(Errore::Rifiutato)
            .and_then(|k| canale::associa_numeri(t.indirizzo, k, &nome(), &confronta));
        associato(esito, vec![t.indirizzo]);
    });
}

/// Pairs with the computer whose code was seen.
pub fn associa_codice(app: &MainWindow, i: Invito) {
    let g = app.global::<Dispositivi>();
    if g.get_associando() {
        return;
    }
    g.set_associando(true);
    g.set_errore(SharedString::new());
    std::thread::spawn(move || {
        let mut esito = Err(Errore::Rifiutato);
        let mut buoni = i.indirizzi.clone();
        if let Some(k) = chiavi() {
            for a in &i.indirizzi {
                esito = canale::associa_qr(*a, k, &nome(), &i.chiave, &i.segreto);
                if esito.is_ok() {
                    buoni.retain(|b| b != a);
                    buoni.insert(0, *a);
                    break;
                }
                // It answered, and said no: another address is the same computer.
                if !matches!(esito, Err(Errore::Io(_))) {
                    break;
                }
            }
        }
        associato(esito, buoni);
    });
}

/// How a pairing begun here ended.
fn associato(esito: Result<Altro, Errore>, indirizzi: Vec<SocketAddr>) {
    let errore = match &esito {
        Ok(_) => "",
        Err(Errore::Io(_)) => "rete",
        Err(Errore::Annullato) => "annullato",
        Err(_) => "rifiutato",
    };
    if let Err(e) = &esito {
        avviso!("pairing: {e}");
    }
    if let Ok(a) = esito {
        let chiave = esadecimale(&a.chiave);
        cambia(|m| {
            m.computer.retain(|c| c.chiave != chiave);
            m.computer.push(Computer {
                chiave,
                nome: pulito(&a.nome).unwrap_or_else(|| "Kroma".into()),
                indirizzi,
            });
        });
        apri(&TROVATI).clear();
        lontano::avvia();
    }
    sulla_finestra(move |app| {
        let g = app.global::<Dispositivi>();
        g.set_associando(false);
        g.set_errore(errore.into());
        crate::aptica::vibra(if errore.is_empty() {
            TipoAptico::Conferma
        } else {
            TipoAptico::Limite
        });
        mostra(&app);
    });
}

/// The folder `cartella` of the `i`-th computer, if it is here.
fn trova(i: usize, cartella: &str) -> Option<Cartella> {
    leggi(|m| {
        let id = m.computer.get(i)?.id();
        m.cartelle
            .iter()
            .find(|c| c.c.pc == id && c.c.cartella == cartella)
            .cloned()
    })
}

/// A name with nothing a file system minds.
fn nome_di_file(n: &str) -> String {
    let n: String = n
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let n = n.trim().trim_matches('.').trim();
    if n.is_empty() { "Kroma" } else { n }.to_owned()
}

/// The user's own folder.
pub fn casa() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(std::env::var_os)
        .map(PathBuf::from)
}

/// Where a folder goes on this device.
fn posto_nuovo(pc: &str, id: &str, cartella: &str, nome: &str, modo: Modo) -> Option<PathBuf> {
    if modo == Modo::AlVolo {
        let d = dir()?.join("alvolo").join(format!("{id}-{cartella}"));
        return Some(d.join(nome_di_file(nome)));
    }
    let base = if cfg!(target_os = "android") {
        // Among the photos when Kroma may write there, else among its own files.
        if kroma_android::ha_accesso() {
            kroma_android::radice().join("Kroma")
        } else {
            dir()?.join("copie")
        }
    } else {
        casa()?.join("Kroma")
    };
    let c = base.join(nome_di_file(pc));
    let nome = nome_di_file(nome);
    let libera = |p: &PathBuf| {
        let sua = leggi(|m| m.cartelle.iter().any(|c| c.c.locale == *p));
        !sua && std::fs::read_dir(p).map_or(true, |mut d| d.next().is_none())
    };
    (1..100)
        .map(|n| {
            c.join(if n == 1 {
                nome.clone()
            } else {
                format!("{nome} {n}")
            })
        })
        .find(libera)
}

/// The folder `cartella` of the `i`-th computer is wanted here, in this way.
fn tieni(app: &MainWindow, i: usize, cartella: &str, modo: Modo) {
    crate::aptica::vibra(TipoAptico::Conferma);
    if modo == Modo::AlVolo {
        guarda_dentro(app, i, cartella);
    }
    if let Some(c) = trova(i, cartella) {
        cambia(|m| {
            let Some(x) = m.cartelle.iter_mut().find(|x| x.c == c.c) else {
                return;
            };
            if (x.c.modo == Modo::AlVolo) == (modo == Modo::AlVolo) {
                // The same place: the photos are fetched again as they are wanted now.
                x.c.modo = modo;
                (x.finire, x.poi) = (false, None);
            } else {
                x.finire = true;
                x.poi = Some(modo);
            }
        });
        lontano::rileggi();
        mostra(app);
        return;
    }
    let Some(pc) = leggi(|m| m.computer.get(i).cloned()) else {
        return;
    };
    let nome = lontano::nome_di(&pc.id(), cartella);
    inizia(app, &pc.id(), cartella, &nome, modo);
}

/// Opening a folder of the computer goes to its photos, once it is sure that the tap was not the
/// first of two.
fn guarda_dentro(app: &MainWindow, i: usize, cartella: &str) {
    let (weak, cartella) = (app.as_weak(), cartella.to_owned());
    slint::Timer::single_shot(Duration::from_millis(480), move || {
        let Some(app) = weak.upgrade() else { return };
        if let Some(c) = trova(i, &cartella)
            && c.c.modo == Modo::AlVolo
            && !c.finire
        {
            crate::libreria::aggiungi(&app, c.c.locale);
            pagina(&app, false);
        }
    });
}

/// Begins to keep a folder.
pub fn inizia(app: &MainWindow, pc: &str, cartella: &str, nome: &str, modo: Modo) {
    let Some(suo) = leggi(|m| m.computer.iter().find(|c| c.id() == pc).cloned()) else {
        return;
    };
    let Some(locale) = posto_nuovo(&suo.nome, pc, cartella, nome, modo) else {
        return;
    };
    if let Err(e) = std::fs::create_dir_all(&locale) {
        avviso!("cannot make {}: {e}", locale.display());
        app.global::<Dispositivi>().set_errore("cartella".into());
        return;
    }
    // Reduced photos have the names of the RAWs: the phone's gallery would show them broken.
    if modo == Modo::Ridotti && cfg!(target_os = "android") {
        let _ = std::fs::write(locale.join(".nomedia"), []);
    }
    cambia(|m| {
        m.cartelle.push(Cartella {
            c: Collegata {
                pc: pc.to_owned(),
                cartella: cartella.to_owned(),
                nome: nome.to_owned(),
                locale: locale.clone(),
                modo,
            },
            finire: false,
            poi: None,
        });
    });
    lontano::rileggi();
    crate::libreria::aggiungi(app, locale);
    mostra(app);
}

/// The folder ends here: its edits go to the computer, then its copies go away.
fn finisci(app: &MainWindow, i: usize, cartella: &str) {
    let Some(c) = trova(i, cartella) else { return };
    cambia(|m| {
        if let Some(x) = m.cartelle.iter_mut().find(|x| x.c == c.c) {
            (x.finire, x.poi) = (true, None);
        }
    });
    lascia_aperta(app, &c.c.locale);
    lontano::rileggi();
    mostra(app);
}

/// Closes the open photo when it is in `dir`, which is about to go.
pub fn lascia_aperta(app: &MainWindow, dir: &Path) {
    let dentro = crate::sviluppo::STATO
        .with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso.starts_with(dir)));
    if dentro {
        crate::libreria::torna(app);
        crate::sviluppo::chiudi(app);
    }
}

/// The library's folders changed.
pub fn cartelle_cambiate(tutte: &[PathBuf]) {
    // A copy of another computer's folder is not given further.
    let mie: Vec<PathBuf> = leggi(|m| {
        tutte
            .iter()
            .filter(|c| !m.cartelle.iter().any(|x| x.c.locale == **c))
            .cloned()
            .collect()
    });
    *apri(&CARTELLE) = mie;
}

/// How a folder of the library is here: 0 this device's, 1 kept in step, 2 on the computer.
pub fn tipo_di(cartella: &Path) -> i32 {
    leggi(|m| {
        m.cartelle
            .iter()
            .find(|c| c.c.locale == cartella)
            .map_or(0, |c| 1 + i32::from(c.c.modo == Modo::AlVolo))
    })
}

/// Shows the page as things are now.
pub fn mostra(app: &MainWindow) {
    let g = app.global::<Dispositivi>();
    let sep = crate::pannello::separatore(app);
    let m = leggi(Clone::clone);
    g.set_nome(nome().into());
    g.set_visibile(m.visibile);
    let mie = apri(&CARTELLE).clone();
    let nomi: HashMap<String, String> = mie
        .iter()
        .map(|c| (casa::id_cartella(c), crate::libreria::nome_file(c)))
        .collect();
    let linee = apri(&LINEE).clone().unwrap_or_default();
    let adesso = ora();
    let telefoni: Vec<TelefonoDati> = m
        .telefoni
        .iter()
        .map(|t| {
            let qui =
                da_esadecimale(&t.chiave).is_some_and(|k| linee.get(&k).is_some_and(|n| *n > 0));
            let cartelle: Vec<TenutaDati> = t
                .tiene
                .iter()
                .map(|c| TenutaDati {
                    id: c.cartella.as_str().into(),
                    nome: nomi.get(&c.cartella).map_or("…", String::as_str).into(),
                    ridotti: c.ridotti,
                    fatte: c.fatte as i32,
                    tutte: c.tutte as i32,
                    finisce: t.finire.contains(&c.cartella),
                })
                .collect();
            TelefonoDati {
                nome: t.nome.as_str().into(),
                collegato: qui,
                minuti: if t.visto == 0 {
                    -1
                } else {
                    (adesso.saturating_sub(t.visto) / 60) as i32
                },
                cartelle: ModelRc::new(VecModel::from(cartelle)),
            }
        })
        .collect();
    g.set_telefoni(ModelRc::new(VecModel::from(telefoni)));
    let computer: Vec<ComputerDati> = m
        .computer
        .iter()
        .map(|c| {
            let id = c.id();
            let s = lontano::stato(&id);
            let cartelle: Vec<CartellaDati> = lontano::cartelle_di(&id, &s)
                .into_iter()
                .map(|x| riga_cartella(&m, &id, &x, &s, &sep))
                .collect();
            ComputerDati {
                nome: c.nome.as_str().into(),
                collegato: s.collegato,
                rifiutato: s.rifiutato,
                cartelle: ModelRc::new(VecModel::from(cartelle)),
            }
        })
        .collect();
    g.set_computer(ModelRc::new(VecModel::from(computer)));
    let trovati: Vec<TrovatoDati> = apri(&TROVATI)
        .iter()
        .map(|t| TrovatoDati {
            nome: t.nome.as_str().into(),
            indirizzo: t.indirizzo.ip().to_string().into(),
        })
        .collect();
    g.set_trovati(ModelRc::new(VecModel::from(trovati)));
    let conflitti: Vec<ConflittoDati> = m
        .conflitti
        .iter()
        .map(|p| ConflittoDati {
            nome: kroma_motore::copie::mostrato(p).into(),
            cartella: p
                .parent()
                .map(crate::libreria::nome_file)
                .unwrap_or_default()
                .into(),
        })
        .collect();
    g.set_conflitti(ModelRc::new(VecModel::from(conflitti)));
    app.window().request_redraw();
}

fn riga_cartella(
    m: &Memoria,
    pc: &str,
    x: &kroma_rete::protocollo::CartellaPc,
    s: &lontano::StatoPc,
    sep: &str,
) -> CartellaDati {
    let mia = m
        .cartelle
        .iter()
        .find(|c| c.c.pc == pc && c.c.cartella == x.id);
    let st = s.di.get(&x.id).cloned().unwrap_or_default();
    CartellaDati {
        id: x.id.as_str().into(),
        nome: x.nome.as_str().into(),
        foto: x.foto as i32,
        byte: peso(x.byte, sep).into(),
        ridotti: peso(x.ridotti, sep).into(),
        modo: mia.map_or(-1, |c| match c.c.modo {
            Modo::AlVolo => 0,
            Modo::Ridotti => 1,
            Modo::Originali => 2,
        }),
        stato: match mia {
            None => 0,
            Some(c) if c.finire => 4,
            Some(_) if !s.collegato => 2,
            Some(_) if st.errore.is_some() => 3,
            Some(_) if st.lavora => 1,
            Some(_) => 0,
        },
        fatte: st.fatte as i32,
        tutte: st.tutte as i32,
        velocita: if st.al_secondo > 0 {
            format!("{}/s", peso(st.al_secondo, sep)).into()
        } else {
            SharedString::new()
        },
        errore: st.errore.clone().unwrap_or_default().into(),
        da_mandare: st.mandare as i32,
        orfane: st.orfane as i32,
        dove: mia
            .filter(|c| c.c.modo != Modo::AlVolo)
            .map(|c| c.c.locale.display().to_string())
            .unwrap_or_default()
            .into(),
    }
}

/// "1,4 GB".
pub fn peso(b: u64, sep: &str) -> String {
    let (v, u) = match b as f64 {
        b if b >= 1e9 => (b / 1e9, "GB"),
        b if b >= 1e6 => (b / 1e6, "MB"),
        b => ((b / 1e3).ceil(), "kB"),
    };
    let cifre = usize::from(v < 10.0 && u != "kB");
    format!("{v:.cifre$} {u}").replace('.', sep)
}

/// Shows the page again soon, from any thread: no more than a few times a second.
pub fn cambiato() {
    static IN_ARRIVO: AtomicBool = AtomicBool::new(false);
    if IN_ARRIVO.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(220));
        IN_ARRIVO.store(false, Ordering::SeqCst);
        sulla_finestra(|app| mostra(&app));
    });
}

/// Writes the edits of `foto` that came from another device, if those it has have the print
/// `su`; the window follows. `xmp`: the marks in the photo's `.xmp` count too. On a worker.
///
/// While the photo is being edited it says `false`: the other device asks again.
pub fn scrivi_qui(foto: &Path, su: Option<&str>, file: Sidecar, xmp: bool) -> Result<bool, String> {
    crate::modifiche::attendi();
    let (tx, rx) = mpsc::channel();
    let (p, s, f) = (foto.to_path_buf(), su.map(str::to_owned), file.clone());
    sulla_finestra(move |app| {
        let _ = tx.send(sulla_foto(&app, &p, s.as_deref(), &f, xmp));
    });
    let r = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(Some(r)) => r,
        Ok(None) => {
            let r = crate::modifiche::scrivi_se(foto, su, &file, xmp);
            if matches!(r, Ok(true)) {
                let v = vec![(foto.to_path_buf(), file.clone())];
                sulla_finestra(move |app| crate::libreria::cambiate(&app, v));
            }
            r
        }
        Err(_) => return Err("the window does not answer".into()),
    };
    if matches!(r, Ok(true)) {
        crate::conflitti::nota(foto, file.conflitto.is_some());
    }
    r
}

/// [`scrivi_qui`] for a photo the window has: `None` when it does not.
fn sulla_foto(
    app: &MainWindow,
    foto: &Path,
    su: Option<&str>,
    file: &Sidecar,
    xmp: bool,
) -> Option<Result<bool, String>> {
    let kroma = kroma_motore::sidecar::percorso(foto);
    let aperta = crate::sviluppo::STATO.with_borrow(|s| {
        let m = s.modifiche.as_ref()?;
        (m.percorso == kroma).then_some(m.cambiato.is_some() || m.sola_lettura)
    });
    if aperta == Some(true) || crate::modifiche::in_volo() {
        return Some(Ok(false));
    }
    if aperta.is_none() && !crate::libreria::mostrata(foto) {
        return None;
    }
    let r = crate::modifiche::scrivi_se(foto, su, file, xmp);
    if matches!(r, Ok(true)) {
        crate::libreria::cambiate(app, vec![(foto.to_path_buf(), file.clone())]);
        crate::archivio::segna(app, &[(kroma, file.clone())]);
        crate::libreria::mostra_valutazione(app);
    }
    Some(r)
}

/// This computer, as the others find it.
struct Qui;

impl Portiere for Qui {
    fn nome(&self) -> String {
        nome()
    }

    fn conosce(&self, chiave: &[u8; 32]) -> bool {
        let k = esadecimale(chiave);
        leggi(|m| m.visibile && m.telefoni.iter().any(|t| t.chiave == k))
    }

    fn segreto(&self) -> Option<[u8; 32]> {
        *apri(&SEGRETO)
    }

    fn numeri(&self) -> bool {
        PAGINA.load(Ordering::SeqCst)
    }

    fn confronta(&self, altro: &Altro, numeri: &str) -> bool {
        confronta(altro, numeri)
    }

    fn associa(&self, altro: &Altro) {
        let chiave = esadecimale(&altro.chiave);
        cambia(|m| {
            m.telefoni.retain(|t| t.chiave != chiave);
            m.telefoni.push(Telefono {
                chiave,
                nome: pulito(&altro.nome).unwrap_or_else(|| "Kroma".into()),
                visto: ora(),
                ..Telefono::default()
            });
        });
        // The code was good once.
        *apri(&SEGRETO) = None;
        nuovo_codice();
        sulla_finestra(|app| {
            crate::aptica::vibra(TipoAptico::Conferma);
            app.global::<Dispositivi>().set_errore(SharedString::new());
            mostra(&app);
        });
    }
}

impl Casa for Qui {
    fn cartelle(&self) -> Vec<PathBuf> {
        apri(&CARTELLE).clone()
    }

    fn e_foto(&self, p: &Path) -> bool {
        crate::libreria::e_foto(p)
    }

    fn miniatura(&self, foto: &Path) -> Option<Rgba8> {
        crate::libreria::piccola(foto, dir().map(|d| d.join("miniature")).as_deref())
    }

    fn scrivi(&self, foto: &Path, su: Option<&str>, file: Sidecar) -> Result<bool, String> {
        scrivi_qui(foto, su, file, true)
    }

    fn tiene(&self, chi: &[u8; 32], cosa: Vec<Tenuta>) -> Vec<String> {
        let k = esadecimale(chi);
        let r = cambia(|m| {
            let t = m.telefoni.iter_mut().find(|t| t.chiave == k)?;
            t.finire.retain(|f| cosa.iter().any(|c| c.cartella == *f));
            t.tiene = cosa;
            t.visto = ora();
            Some(t.finire.clone())
        });
        cambiato();
        r.unwrap_or_default()
    }

    fn collegato(&self, chi: &[u8; 32], nome: &str, si: bool) {
        {
            let mut l = apri(&LINEE);
            let n = l.get_or_insert_default().entry(*chi).or_default();
            *n = if si { *n + 1 } else { n.saturating_sub(1) };
        }
        let k = esadecimale(chi);
        let nome = pulito(nome);
        let nuovo = leggi(|m| {
            m.telefoni.iter().any(|t| {
                t.chiave == k
                    && (nome.as_ref().is_some_and(|n| *n != t.nome) || ora() > t.visto + 60)
            })
        });
        if nuovo {
            cambia(|m| {
                if let Some(t) = m.telefoni.iter_mut().find(|t| t.chiave == k) {
                    t.visto = ora();
                    if let Some(n) = nome {
                        t.nome = n;
                    }
                }
            });
        }
        cambiato();
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn sizes_are_short() {
        assert_eq!(peso(1_449_000_000, ","), "1,4 GB");
        assert_eq!(peso(34_200_000_000, ","), "34 GB");
        assert_eq!(peso(3_000_000, "."), "3.0 MB");
        assert_eq!(peso(900, "."), "1 kB");
    }

    #[test]
    fn names_are_fit_for_a_folder() {
        assert_eq!(nome_di_file("Foto: 2026/07"), "Foto_ 2026_07");
        assert_eq!(nome_di_file(" .. "), "Kroma");
    }

    #[test]
    fn what_is_remembered_reads_back() {
        let m = Memoria {
            cartelle: vec![Cartella {
                c: Collegata {
                    pc: "a".into(),
                    cartella: "b".into(),
                    nome: "Mare".into(),
                    locale: "/x/Mare".into(),
                    modo: Modo::Ridotti,
                },
                finire: true,
                poi: Some(Modo::AlVolo),
            }],
            ..Memoria::default()
        };
        let t = serde_json::to_string(&m).expect("writes");
        let l: Memoria = serde_json::from_str(&t).expect("reads");
        assert!(l.visibile && l.cartelle[0].finire);
        assert_eq!(l.cartelle[0].c, m.cartelle[0].c);
        let vecchia: Memoria = serde_json::from_str("{}").expect("reads");
        assert!(vecchia.visibile);
    }
}
