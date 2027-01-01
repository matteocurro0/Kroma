//! Where the neural networks run: on the phone's NPU, on an NVIDIA card's Tensor Cores, on any
//! other graphics card, or on the processor.
//!
//! Everything goes through ONNX Runtime, loaded from a library beside the app; what drives each
//! chip is a library of its own. Drivers are not to be trusted: the first time a network is
//! asked for, the processor answers and, meanwhile, the accelerator gets ready and does the same
//! work. Only one that gives the same answer, sooner, is used from then on; one that brings
//! the app down is remembered, and left alone.

use lightcraft_fetch::{FileSpec, download};
use ort::environment::Environment;
use ort::memory::DeviceType;
use ort::session::Session;
use ort::session::builder::{GraphOptimizationLevel, SessionBuilder};
use ort::value::TensorRef;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

/// What can run a network faster than the processor, from the best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Acceleratore {
    /// NVIDIA's RTX cards: CUDA and the Tensor Cores, through `TensorRT` for RTX.
    Nvidia,
    /// The NPU of Qualcomm's chips.
    Qualcomm,
    /// The NPU of the other phones, through Android.
    Nnapi,
    /// Any graphics card: Direct3D 12 on Windows, Vulkan elsewhere.
    Grafica,
}

impl Acceleratore {
    /// All of them, from the best.
    pub const TUTTI: [Self; 4] = [Self::Nvidia, Self::Qualcomm, Self::Nnapi, Self::Grafica];

    /// The name kept in files and in the log.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Nvidia => "nvidia",
            Self::Qualcomm => "qualcomm",
            Self::Nnapi => "nnapi",
            Self::Grafica => "gpu",
        }
    }

    /// The name its library goes by, which its options are looked for under.
    const fn registrato(self) -> &'static str {
        match self {
            Self::Nvidia => "NvTensorRTRTXExecutionProvider",
            Self::Qualcomm => "QNNExecutionProvider",
            Self::Nnapi => "NnapiExecutionProvider",
            Self::Grafica => "WebGpuExecutionProvider",
        }
    }

    /// The one called `id`.
    #[must_use]
    pub fn da(id: &str) -> Option<Self> {
        Self::TUTTI.into_iter().find(|a| a.id() == id)
    }
}

/// What the user wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scelta {
    /// The fastest that gives the right answers.
    #[default]
    Automatica,
    /// Never an accelerator.
    Processore,
    /// This one, or the processor.
    Solo(Acceleratore),
}

/// Where things are on this device.
#[derive(Clone, Debug, Default)]
pub struct Dove {
    /// Folders that may hold ONNX Runtime and the libraries that come with the app.
    pub librerie: Vec<PathBuf>,
    /// Where to keep what is learnt, what is downloaded and the networks made ready.
    pub cartella: Option<PathBuf>,
    /// The name of the chip, as Android tells it, `SM8650`, or Windows on ARM: `Snapdragon(R) X
    /// Elite - X1E80100 - Qualcomm(R) Oryon(TM) CPU`.
    pub chip: String,
}

static DOVE: OnceLock<Dove> = OnceLock::new();
static SCELTA: AtomicU8 = AtomicU8::new(0);
/// Goes up when what was chosen no longer counts.
static GIRO: AtomicUsize = AtomicUsize::new(0);

/// Tells where things are. Only the first call counts; without one, networks run on the processor.
pub fn prepara(dove: Dove) {
    let _ = DOVE.set(dove);
}

/// Tells the name of the graphics card, known only once there is a window: what was tried with
/// another is forgotten.
pub fn grafica(nome: &str) {
    if DOVE.get().is_none() {
        return;
    }
    let mut m = prendi(memoria());
    if m.grafica != nome {
        nome.clone_into(&mut m.grafica);
        m.prove.retain(|k, _| {
            !k.starts_with(Acceleratore::Nvidia.id()) && !k.starts_with(Acceleratore::Grafica.id())
        });
        salva(&m);
        drop(m);
        GIRO.fetch_add(1, Ordering::Relaxed);
    }
}

/// Changes what the networks run on, from the next time.
pub fn scegli(scelta: Scelta) {
    let n = match scelta {
        Scelta::Automatica => 0,
        Scelta::Processore => 1,
        Scelta::Solo(a) => 2 + a as u8,
    };
    if SCELTA.swap(n, Ordering::Relaxed) != n {
        GIRO.fetch_add(1, Ordering::Relaxed);
    }
}

fn scelta() -> Scelta {
    match SCELTA.load(Ordering::Relaxed) {
        0 => Scelta::Automatica,
        1 => Scelta::Processore,
        n => Acceleratore::TUTTI
            .get(usize::from(n - 2))
            .map_or(Scelta::Automatica, |a| Scelta::Solo(*a)),
    }
}

fn prendi<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn annota(cosa: &str) {
    crate::intelligenti::annota(cosa);
}

// ---------------------------------------------------------------------------------------------
// ONNX Runtime

const LIBRERIA: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else {
    "libonnxruntime.so"
};
const GRAFICA: &str = if cfg!(windows) {
    "onnxruntime_providers_webgpu.dll"
} else {
    "libonnxruntime_providers_webgpu.so"
};
const QUALCOMM: &str = if cfg!(windows) {
    "onnxruntime_providers_qnn.dll"
} else {
    "libonnxruntime_providers_qnn.so"
};
#[cfg(not(target_os = "android"))]
const NVIDIA: &str = if cfg!(windows) {
    "onnxruntime_providers_nv_tensorrt_rtx.dll"
} else {
    "libonnxruntime_providers_nv_tensorrt_rtx.so"
};

struct Motore {
    ambiente: Environment,
    /// The accelerators whose library was tried.
    aggiunti: Mutex<Vec<Acceleratore>>,
}

/// `nome` in the folders of the app. Android knows its own by name alone.
fn libreria(nome: &str) -> Option<PathBuf> {
    let dove = DOVE.get()?;
    dove.librerie
        .iter()
        .map(|d| d.join(nome))
        .find(|f| f.is_file())
        .or_else(|| cfg!(target_os = "android").then(|| PathBuf::from(nome)))
}

fn motore() -> Option<&'static Motore> {
    static MOTORE: OnceLock<Option<Motore>> = OnceLock::new();
    DOVE.get()?;
    MOTORE
        .get_or_init(|| {
            let f = libreria(LIBRERIA)?;
            let fatto = ort::init_from(&f)
                .map_err(|e| e.to_string())
                // Nothing about the use of Kroma leaves the device.
                .and_then(|a| a.with_telemetry(false).build().map_err(|e| e.to_string()));
            match fatto {
                Ok(ambiente) => {
                    ambiente.set_log_level(ort::logging::LogLevel::Error);
                    annota("ONNX Runtime: ready");
                    Some(Motore {
                        ambiente,
                        aggiunti: Mutex::default(),
                    })
                }
                Err(e) => {
                    annota(&format!("ONNX Runtime: {e}"));
                    None
                }
            }
        })
        .as_ref()
}

impl Motore {
    /// Loads the library that drives `a`, once.
    fn aggiungi(&self, a: Acceleratore) {
        let mut fatti = prendi(&self.aggiunti);
        if fatti.contains(&a) {
            return;
        }
        fatti.push(a);
        let file = match a {
            Acceleratore::Nvidia => scaricata(a),
            Acceleratore::Qualcomm => scaricata(a).and_then(|d| {
                // They look for each other by name, where Android would not look.
                let d = d.parent()?;
                precarica(d);
                // On Windows it comes with them.
                Some(d.join(QUALCOMM))
                    .filter(|f| f.is_file())
                    .or_else(|| libreria(QUALCOMM))
            }),
            Acceleratore::Grafica if !cfg!(target_os = "android") => libreria(GRAFICA),
            // Part of ONNX Runtime itself there.
            Acceleratore::Nnapi | Acceleratore::Grafica => None,
        };
        let Some(file) = file else { return };
        if a == Acceleratore::Nvidia
            && let Some(d) = file.parent()
        {
            precarica(d);
        }
        if let Err(e) = self.ambiente.register_ep_library(a.registrato(), &file) {
            annota(&format!("{}: {e}", a.id()));
        }
        let visti: Vec<String> = self
            .ambiente
            .devices()
            .map(|d| {
                let h = d.hardware_device();
                format!("{} ({:?})", d.ep().unwrap_or("?"), h.ty())
            })
            .collect();
        annota(&format!("{}: devices {}", a.id(), visti.join(", ")));
    }

    fn sessione(&self) -> Result<SessionBuilder, String> {
        Session::builder(&self.ambiente)
            .map_err(|e| e.to_string())?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())
    }

    /// On the processor, and nothing else: with accelerators around, ONNX Runtime would choose.
    fn sul_processore(&self, rete: &[u8]) -> Result<Session, String> {
        self.sessione()?
            .with_devices(
                self.ambiente
                    .devices()
                    .filter(|d| d.ep().is_ok_and(|n| n == "CPUExecutionProvider")),
                None,
            )
            .map_err(|e| e.to_string())?
            .commit_from_memory(rete)
            .map_err(|e| e.to_string())
    }

    /// `rete` on `a`. With `memoria`, what the chip needs is worked out once and kept there.
    fn accelerata(
        &self,
        a: Acceleratore,
        rete: &[u8],
        memoria: Option<&Path>,
    ) -> Result<Session, String> {
        let testo = |e: ort::Error<SessionBuilder>| e.to_string();
        self.aggiungi(a);
        let b = self.sessione()?;
        let opzioni: Vec<(String, String)> = match a {
            Acceleratore::Nnapi => {
                let b = b
                    .with_execution_providers([ort::ep::NNAPI::default()
                        .with_fp16(true)
                        .with_disable_cpu(true)
                        .build()
                        .error_on_failure()])
                    .map_err(testo)?;
                return crea(b, rete);
            }
            Acceleratore::Grafica if cfg!(target_os = "android") => {
                let b = b
                    .with_execution_providers([ort::ep::WebGPU::default()
                        .build()
                        .error_on_failure()])
                    .map_err(testo)?;
                return crea(b, rete);
            }
            Acceleratore::Grafica => Vec::new(),
            // What the card needs is worked out once.
            Acceleratore::Nvidia => pronte()
                .map(|d| ("nv_runtime_cache_path".to_owned(), d.display().to_string()))
                .into_iter()
                .collect(),
            Acceleratore::Qualcomm => {
                let mut v = vec![("htp_performance_mode".to_owned(), "burst".to_owned())];
                match scaricata(a) {
                    Some(f) => v.push(("backend_path".to_owned(), f.display().to_string())),
                    None => v.push(("backend_type".to_owned(), "htp".to_owned())),
                }
                // Only the simulator of the tests has to be told.
                if let Some(c) = DOVE.get().map(|d| &d.chip).filter(|c| !c.is_empty())
                    && cfg!(target_os = "linux")
                {
                    v.push(("soc_model".to_owned(), c.clone()));
                }
                v
            }
        };
        // `ort` wants to know whose each option is.
        let opzioni: Vec<(String, String)> = opzioni
            .into_iter()
            .map(|(k, v)| (format!("{}.{k}", a.registrato()), v))
            .collect();
        let trovato = || {
            self.ambiente
                .devices()
                .filter(|d| d.ep().is_ok_and(|n| n == a.registrato()))
                // Qualcomm's may offer the graphics chip as well.
                .min_by_key(|d| d.hardware_device().ty() != DeviceType::NPU)
        };
        if trovato().is_none() {
            return Err("not on this device".to_owned());
        }
        let monta = |b: SessionBuilder| b.with_devices(trovato(), Some(&opzioni)).map_err(testo);
        let Some(pronta) = memoria else {
            return crea(monta(b)?, rete);
        };
        if pronta.is_file() {
            match monta(self.sessione()?)?.commit_from_file(pronta) {
                Ok(s) => return Ok(s),
                Err(e) => {
                    annota(&format!("{}: kept network: {e}", a.id()));
                    let _ = std::fs::remove_file(pronta);
                }
            }
        }
        let mut tiene = monta(b)?;
        for (k, v) in [
            ("ep.context_enable", "1".to_owned()),
            ("ep.context_embed_mode", "1".to_owned()),
            ("ep.context_file_path", pronta.display().to_string()),
        ] {
            tiene = tiene.with_config_entry(k, v).map_err(testo)?;
        }
        crea(tiene, rete).or_else(|e| {
            annota(&format!("{}: cannot keep the network: {e}", a.id()));
            let _ = std::fs::remove_file(pronta);
            crea(monta(self.sessione()?)?, rete)
        })
    }
}

fn crea(mut b: SessionBuilder, rete: &[u8]) -> Result<Session, String> {
    b.commit_from_memory(rete).map_err(|e| e.to_string())
}

/// Loads the libraries in `d`, so that those that look for them by name find them.
fn precarica(d: &Path) {
    let Ok(v) = std::fs::read_dir(d) else { return };
    let mut v: Vec<PathBuf> = v.flatten().map(|f| f.path()).collect();
    v.sort();
    // Again, for those that need one of the others.
    for _ in 0..2 {
        v.retain(|f| {
            let n = f.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let libreria = n.ends_with(".dll") || n.contains(".so");
            // The first are for the NPU itself; the others are loaded as accelerators.
            libreria
                && !n.contains("Skel")
                && !n.contains("_providers_")
                && ort::util::preload_dylib(f).is_err()
        });
    }
    for f in v {
        if f.extension().is_some_and(|e| e == "dll" || e == "so") {
            annota(&format!("{}: not loaded", f.display()));
        }
    }
}

fn corri(s: &mut Session, forma: &[usize], dati: &[f32]) -> Result<Vec<Vec<f32>>, String> {
    let forma: Vec<i64> = forma.iter().map(|n| *n as i64).collect();
    let t = TensorRef::from_array_view((forma, dati)).map_err(|e| e.to_string())?;
    let out = s.run(ort::inputs![t]).map_err(|e| e.to_string())?;
    out.values()
        .map(|v| {
            v.try_extract_tensor::<f32>()
                .map(|(_, d)| d.to_vec())
                .map_err(|e| e.to_string())
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// What is known of this device

/// How a network did on an accelerator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Esito {
    /// Being tried: found at a start, it brought the app down.
    InProva,
    /// The app closed while it was tried.
    Caduta,
    /// It would not run.
    Errore,
    /// It gave other answers.
    Sbagliata,
    /// The processor is faster.
    Lenta,
    /// The same answers, sooner.
    Buona,
}

/// A trial: how it went, and the milliseconds it took there and where it ran before.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Prova {
    /// How it went.
    pub esito: Esito,
    /// Milliseconds on the accelerator.
    pub ms: f32,
    /// Milliseconds without.
    pub prima: f32,
}

#[derive(Default, Serialize, Deserialize)]
struct Memoria {
    /// What the trials were made with: they are made again when it changes.
    con: String,
    /// The graphics card.
    #[serde(default)]
    grafica: String,
    prove: BTreeMap<String, Prova>,
    /// How many times the app closed during a trial: phones close apps for reasons of their own,
    /// so once is not enough to blame the trial.
    #[serde(default)]
    chiusure: BTreeMap<String, u8>,
}

/// The app is closing by itself: what is being tried did not bring it down.
pub fn saluta() {
    if DOVE.get().is_none() {
        return;
    }
    let mut m = prendi(memoria());
    let prima = m.prove.len();
    m.prove.retain(|_, p| p.esito != Esito::InProva);
    if m.prove.len() != prima {
        salva(&m);
    }
}

/// What was being tried when the app was closed: tried again once, then left alone.
fn riprendi(m: &mut Memoria) {
    let chiuse: Vec<String> = m
        .prove
        .iter()
        .filter(|(_, p)| p.esito == Esito::InProva)
        .map(|(k, _)| k.clone())
        .collect();
    for k in chiuse {
        annota(&format!("{k}: the app closed while it was tried"));
        let n = m.chiusure.entry(k.clone()).or_default();
        *n += 1;
        if *n > 1 {
            if let Some(p) = m.prove.get_mut(&k) {
                p.esito = Esito::Caduta;
            }
        } else {
            m.prove.remove(&k);
        }
    }
}

fn file_memoria() -> Option<PathBuf> {
    Some(DOVE.get()?.cartella.as_ref()?.join("acceleratori.json"))
}

fn memoria() -> &'static Mutex<Memoria> {
    static M: OnceLock<Mutex<Memoria>> = OnceLock::new();
    M.get_or_init(|| {
        let con = DOVE.get().map_or_else(String::new, |d| {
            format!("{} {}", env!("CARGO_PKG_VERSION"), d.chip)
        });
        let mut m: Memoria = file_memoria()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .filter(|m: &Memoria| m.con == con)
            .unwrap_or_else(|| {
                // Another version may have other networks.
                if let Some(d) = pronte() {
                    let _ = std::fs::remove_dir_all(d);
                }
                Memoria::default()
            });
        m.con = con;
        riprendi(&mut m);
        Mutex::new(m)
    })
}

fn chiave(a: Acceleratore, rete: &str) -> String {
    format!("{}/{rete}", a.id())
}

fn segna(a: Acceleratore, rete: &str, p: Prova) {
    let mut m = prendi(memoria());
    m.prove.insert(chiave(a, rete), p);
    salva(&m);
}

fn salva(m: &Memoria) {
    if let Some(f) = file_memoria()
        && let Ok(b) = serde_json::to_vec_pretty(m)
    {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // Whole or not at all: it is read after crashes.
        let tmp = f.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(tmp, f);
        }
    }
}

fn nota(a: Acceleratore, rete: &str) -> Option<Prova> {
    prendi(memoria()).prove.get(&chiave(a, rete)).copied()
}

/// Everything tried so far on `a`: the network, and how it did.
#[must_use]
pub fn prove(a: Acceleratore) -> Vec<(String, Prova)> {
    if DOVE.get().is_none() {
        return Vec::new();
    }
    let inizio = format!("{}/", a.id());
    prendi(memoria())
        .prove
        .iter()
        .filter_map(|(k, p)| Some((k.strip_prefix(&inizio)?.to_owned(), *p)))
        .collect()
}

/// Forgets every trial: they are made again.
pub fn dimentica() {
    {
        let mut m = prendi(memoria());
        m.prove.clear();
        m.chiusure.clear();
    }
    if let Some(f) = file_memoria() {
        let _ = std::fs::remove_file(f);
    }
    if let Some(d) = pronte() {
        let _ = std::fs::remove_dir_all(d);
    }
    GIRO.fetch_add(1, Ordering::Relaxed);
}

/// Where the networks made ready for a chip are kept.
fn pronte() -> Option<PathBuf> {
    Some(DOVE.get()?.cartella.as_ref()?.join("pronte"))
}

/// Two networks that close the app are enough to leave an accelerator alone.
fn affidabile(a: Acceleratore) -> bool {
    prove(a)
        .iter()
        .filter(|(_, p)| p.esito == Esito::Caduta)
        .count()
        < 2
}

/// Whether `a` can be here at all.
#[must_use]
pub fn possibile(a: Acceleratore) -> bool {
    let android = cfg!(target_os = "android");
    match a {
        Acceleratore::Nvidia | Acceleratore::Qualcomm => scaricata(a).is_some(),
        Acceleratore::Nnapi => android,
        Acceleratore::Grafica => android || libreria(GRAFICA).is_some(),
    }
}

// ---------------------------------------------------------------------------------------------
// The networks

/// What gives an answer when no accelerator does.
pub(crate) type Lento<'a> = &'a dyn Fn(&[f32]) -> Result<Vec<Vec<f32>>, String>;

/// How far an accelerator's answers may be from the others, as a part of the answer.
pub(crate) const VICINO: f32 = 0.05;

/// A network that may be accelerated.
pub(crate) struct Rete {
    nome: String,
    forma: Vec<usize>,
    /// As an ONNX file.
    dati: Box<dyn Fn() -> Cow<'static, [u8]> + Send + Sync>,
    /// See [`VICINO`].
    vicino: f32,
    /// The graphics card is what it runs on already.
    senza_grafica: bool,
    /// Too heavy to be made ready for an NPU.
    senza_npu: bool,
    veloce: Mutex<Option<(Acceleratore, usize, Session)>>,
    processore: Mutex<Option<Session>>,
    in_prova: AtomicBool,
    /// The last [`GIRO`] all the trials were made in, plus one.
    provata: AtomicUsize,
}

/// One trial at a time: if the app closes, it is clear which one did it.
static UNA: Mutex<()> = Mutex::new(());

impl Rete {
    pub(crate) fn nuova(
        nome: impl Into<String>,
        forma: Vec<usize>,
        dati: impl Fn() -> Cow<'static, [u8]> + Send + Sync + 'static,
    ) -> Self {
        Self {
            nome: nome.into(),
            forma,
            dati: Box::new(dati),
            vicino: VICINO,
            senza_grafica: false,
            senza_npu: false,
            veloce: Mutex::default(),
            processore: Mutex::default(),
            in_prova: AtomicBool::new(false),
            provata: AtomicUsize::new(0),
        }
    }

    /// For a network that runs on the graphics card by itself, tile after tile.
    pub(crate) fn a_tasselli(mut self) -> Self {
        self.vicino = 0.01;
        self.senza_grafica = true;
        self
    }

    /// For a network whose making ready for an NPU takes more memory than a phone has to give.
    pub(crate) fn non_su_npu(mut self) -> Self {
        self.senza_npu = true;
        self
    }

    /// On the processor through ONNX Runtime; `None` without it.
    pub(crate) fn sul_processore(&self, dati: &[f32]) -> Option<Vec<Vec<f32>>> {
        let m = motore()?;
        let mut s = prendi(&self.processore);
        if s.is_none() {
            match m.sul_processore(&(self.dati)()) {
                Ok(n) => *s = Some(n),
                Err(e) => annota(&format!("network {}: {e}", self.nome)),
            }
        }
        corri(s.as_mut()?, &self.forma, dati)
            .inspect_err(|e| annota(&format!("network {}: {e}", self.nome)))
            .ok()
    }

    fn candidati(&self) -> Vec<Acceleratore> {
        if motore().is_none() {
            return Vec::new();
        }
        let scelta = scelta();
        Acceleratore::TUTTI
            .into_iter()
            .filter(|a| match scelta {
                Scelta::Automatica => true,
                Scelta::Processore => false,
                Scelta::Solo(s) => s == *a,
            })
            .filter(|a| !(self.senza_grafica && *a == Acceleratore::Grafica))
            .filter(|a| {
                !(self.senza_npu && matches!(a, Acceleratore::Qualcomm | Acceleratore::Nnapi))
            })
            .filter(|a| possibile(*a) && affidabile(*a))
            .collect()
    }

    fn sessione(&self, a: Acceleratore) -> Result<Session, String> {
        let m = motore().ok_or("no ONNX Runtime")?;
        let dati = (self.dati)();
        let memoria = matches!(a, Acceleratore::Nvidia | Acceleratore::Qualcomm)
            .then(pronte)
            .flatten()
            .and_then(|d| {
                std::fs::create_dir_all(&d).ok()?;
                Some(d.join(format!(
                    "{}-{}-{}.onnx",
                    a.id(),
                    self.nome,
                    env!("CARGO_PKG_VERSION")
                )))
            });
        m.accelerata(a, &dati, memoria.as_deref())
    }

    /// Runs the network on `dati`, on what is known to be the fastest; `lento` answers when
    /// nothing is known yet.
    pub(crate) fn esegui(
        self: &Arc<Self>,
        dati: &[f32],
        lento: Lento,
    ) -> Result<Vec<Vec<f32>>, String> {
        let giro = GIRO.load(Ordering::Relaxed);
        {
            // While it is being made ready by a trial, the others do not wait.
            if let Ok(mut v) = self.veloce.try_lock() {
                if v.as_ref().is_some_and(|v| v.1 != giro) {
                    *v = None;
                }
                if v.is_none()
                    && !self.in_prova.load(Ordering::Acquire)
                    && let Some((a, s, o)) = self.gia_buona(dati)
                {
                    *v = Some((a, giro, s));
                    return Ok(o);
                }
                if let Some((a, _, s)) = v.as_mut() {
                    match corri(s, &self.forma, dati) {
                        Ok(o) => return Ok(o),
                        Err(e) => {
                            annota(&format!("network {} on {}: {e}", self.nome, a.id()));
                            segna(
                                *a,
                                &self.nome,
                                Prova {
                                    esito: Esito::Errore,
                                    ms: 0.0,
                                    prima: 0.0,
                                },
                            );
                            *v = None;
                        }
                    }
                }
            }
        }
        let t = Instant::now();
        let giusta = lento(dati)?;
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        if self.provata.load(Ordering::Relaxed) != giro + 1
            && !self.candidati().is_empty()
            && !self.in_prova.swap(true, Ordering::AcqRel)
        {
            let (qui, dati, risposta) = (self.clone(), dati.to_vec(), giusta.clone());
            let filo = std::thread::Builder::new()
                .name("kroma-acceleratore".to_owned())
                .stack_size(16 << 20)
                .spawn(move || {
                    qui.prova(&dati, &risposta, ms, giro);
                    qui.in_prova.store(false, Ordering::Release);
                });
            if filo.is_err() {
                self.in_prova.store(false, Ordering::Release);
            }
        }
        Ok(giusta)
    }

    /// Ready on the accelerator that did well before, if any, with its first answer.
    fn gia_buona(&self, dati: &[f32]) -> Option<(Acceleratore, Session, Vec<Vec<f32>>)> {
        let (a, p) = self
            .candidati()
            .into_iter()
            .filter_map(|a| Some((a, nota(a, &self.nome)?)))
            .filter(|(_, p)| p.esito == Esito::Buona)
            .min_by(|a, b| a.1.ms.total_cmp(&b.1.ms))?;
        let _una = prendi(&UNA);
        segna(
            a,
            &self.nome,
            Prova {
                esito: Esito::InProva,
                ..p
            },
        );
        annota(&format!("network {} on {}: preparing", self.nome, a.id()));
        let s = self
            .sessione(a)
            .and_then(|mut s| corri(&mut s, &self.forma, dati).map(|o| (s, o)));
        let esito = if s.is_ok() {
            Esito::Buona
        } else {
            Esito::Errore
        };
        segna(a, &self.nome, Prova { esito, ..p });
        s.inspect_err(|e| annota(&format!("network {} on {}: {e}", self.nome, a.id())))
            .ok()
            .map(|(s, o)| (a, s, o))
    }

    /// Looks for the accelerator that gives `giusta` for `dati` the soonest, in less than `prima` ms.
    fn prova(&self, dati: &[f32], giusta: &[Vec<f32>], prima: f32, giro: usize) {
        let mut migliore: Option<(f32, Acceleratore, Session)> = None;
        for a in self.candidati() {
            if nota(a, &self.nome).is_some_and(|p| p.esito != Esito::Buona) {
                continue;
            }
            let _una = prendi(&UNA);
            let p = |esito, ms| Prova { esito, ms, prima };
            segna(a, &self.nome, p(Esito::InProva, 0.0));
            annota(&format!("network {} on {}: trying", self.nome, a.id()));
            let provata = self.sessione(a).and_then(|mut s| {
                // The first time, much is still to be made ready.
                corri(&mut s, &self.forma, dati)?;
                let mut meglio = f32::MAX;
                let mut o = Vec::new();
                for _ in 0..2 {
                    let t = Instant::now();
                    o = corri(&mut s, &self.forma, dati)?;
                    meglio = meglio.min(t.elapsed().as_secs_f32() * 1000.0);
                }
                Ok((s, o, meglio))
            });
            let (esito, ms, s) = match provata {
                Err(e) => {
                    annota(&format!("network {} on {}: {e}", self.nome, a.id()));
                    (Esito::Errore, 0.0, None)
                }
                Ok((_, o, ms)) if !uguali(&o, giusta, self.vicino) => (Esito::Sbagliata, ms, None),
                Ok((_, _, ms)) if ms >= prima => (Esito::Lenta, ms, None),
                Ok((s, _, ms)) => (Esito::Buona, ms, Some(s)),
            };
            segna(a, &self.nome, p(esito, ms));
            annota(&format!(
                "network {} on {}: {esito:?}, {ms:.0} ms instead of {prima:.0}",
                self.nome,
                a.id()
            ));
            if let Some(s) = s
                && migliore.as_ref().is_none_or(|m| ms < m.0)
            {
                migliore = Some((ms, a, s));
            }
        }
        if let Some((_, a, s)) = migliore {
            *prendi(&self.veloce) = Some((a, giro, s));
        }
        self.provata.store(giro + 1, Ordering::Relaxed);
    }

    /// Waits for the trial that is going on, if any.
    #[cfg(test)]
    fn aspetta(&self) {
        while self.in_prova.load(Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// Whether two answers say the same, one output at a time.
fn uguali(a: &[Vec<f32>], b: &[Vec<f32>], vicino: f32) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            let n = b.len().max(1) as f64;
            let media = |v: &mut dyn Iterator<Item = f64>| (v.sum::<f64>() / n).sqrt();
            let scarto = media(&mut a.iter().zip(b).map(|(a, b)| f64::from(a - b).powi(2)));
            let quanto = media(&mut b.iter().map(|b| f64::from(*b).powi(2)));
            a.len() == b.len() && scarto <= f64::from(vicino) * quanto + 0.002
        })
}

// ---------------------------------------------------------------------------------------------
// What is downloaded

/// Libraries of the makers of a chip, downloaded from where they publish them.
struct Scarico {
    a: Acceleratore,
    da: &'static str,
    nome: &'static str,
    lungo: u64,
    sha256: &'static str,
    /// The folder of the archive they are in.
    dentro: &'static str,
    /// The one that says they are all there.
    prima: &'static str,
}

const SCARICHI: &[Scarico] = &[
    #[cfg(target_os = "android")]
    Scarico {
        a: Acceleratore::Qualcomm,
        da: "https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-runtime/2.53.0/",
        nome: "qnn-runtime-2.53.0.aar",
        lungo: 84_395_958,
        sha256: "19145be81c2a0d9d067a8b9570dbda29686946757f482337cff25fd8126bccb7",
        dentro: "jni/arm64-v8a/",
        prima: "libQnnHtp.so",
    },
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    Scarico {
        a: Acceleratore::Qualcomm,
        da: "https://files.pythonhosted.org/packages/58/e1/11928f69b03bac2cfd912e1f2e8e387d1c6aa9a6c7e4410eab095fdc10f3/",
        nome: "onnxruntime_qnn-2.9.0-cp312-cp312-win_arm64.whl",
        lungo: 65_043_497,
        sha256: "3ee077a1a873cd5b2752b9f08845883c9fcc2ac6b1f44d593dd4d8e68470281c",
        dentro: "onnxruntime_qnn/",
        prima: "QnnHtp.dll",
    },
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Scarico {
        a: Acceleratore::Nvidia,
        da: "https://files.pythonhosted.org/packages/f1/ea/0a3745665c0ee6ffda61120622a146936303a92a22e005216fa3dd02e0b4/",
        nome: "onnxruntime_ep_nv_tensorrt_rtx_cu13-0.5.1-py3-none-manylinux_2_28_x86_64.whl",
        lungo: 151_590_866,
        sha256: "bc3cc1e7bf58ccd6d7255eb15d61cac81c3e4517974bac025f9252bb8433bcee",
        dentro: "onnxruntime_ep_nv_tensorrt_rtx/",
        prima: NVIDIA,
    },
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    Scarico {
        a: Acceleratore::Nvidia,
        da: "https://files.pythonhosted.org/packages/65/01/9abf3a8fcd958a41b39ae31e3f65dad372f23eb6941bbce0835d8ef011d9/",
        nome: "onnxruntime_ep_nv_tensorrt_rtx_cu13-0.5.1-py3-none-manylinux_2_35_aarch64.whl",
        lungo: 139_743_722,
        sha256: "e6119dcfa3b49793bed3f7be542bfe3b8d55e68acf68b6e9af54e2d2e0c6badc",
        dentro: "onnxruntime_ep_nv_tensorrt_rtx/",
        prima: NVIDIA,
    },
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    Scarico {
        a: Acceleratore::Nvidia,
        da: "https://files.pythonhosted.org/packages/95/f0/9e95f800336a33d74161a2a03c5130928c1150d77a4438e759952bc6c5d1/",
        nome: "onnxruntime_ep_nv_tensorrt_rtx_cu13-0.5.1-py3-none-win_amd64.whl",
        lungo: 104_707_587,
        sha256: "0c07ab437d27711f92bd7caa57f7a23659d6e71124743ccfe5463f5cdc8c708a",
        dentro: "onnxruntime_ep_nv_tensorrt_rtx/",
        prima: NVIDIA,
    },
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    Scarico {
        a: Acceleratore::Nvidia,
        da: "https://files.pythonhosted.org/packages/47/27/722d2b0e061b49bce332c2b212ad29677ff82f87a7c07c69920cc9c993e2/",
        nome: "onnxruntime_ep_nv_tensorrt_rtx_cu13-0.5.1-py3-none-win_arm64.whl",
        lungo: 89_378_444,
        sha256: "e6e05242db9b99685106260940301567016ed967c669d7411dc500c34a26dc13",
        dentro: "onnxruntime_ep_nv_tensorrt_rtx/",
        prima: NVIDIA,
    },
];

fn scarico(a: Acceleratore) -> Option<&'static Scarico> {
    SCARICHI.iter().find(|s| s.a == a)
}

fn cartella_scarico(s: &Scarico) -> Option<PathBuf> {
    // A folder for each version: libraries in use cannot be replaced.
    let versione = s
        .nome
        .trim_end_matches(".aar")
        .split('-')
        .find(|p| p.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or("0");
    Some(
        DOVE.get()?
            .cartella
            .as_ref()?
            .join(format!("{}-{versione}", s.a.id())),
    )
}

/// The library to start from, once downloaded.
fn scaricata(a: Acceleratore) -> Option<PathBuf> {
    // For the tests, which have them elsewhere.
    #[cfg(target_os = "linux")]
    if a == Acceleratore::Qualcomm {
        return libreria("libQnnHtp.so");
    }
    let s = scarico(a)?;
    Some(cartella_scarico(s)?.join(s.prima)).filter(|f| f.is_file())
}

/// Whether this device has a chip whose libraries can be downloaded, and are not here yet. The
/// number is how many bytes they are.
#[must_use]
pub fn da_scaricare() -> Option<(Acceleratore, u64)> {
    let d = DOVE.get()?;
    let scheda = prendi(memoria()).grafica.clone();
    let s = SCARICHI.iter().find(|s| match s.a {
        Acceleratore::Nvidia => rtx(&scheda),
        Acceleratore::Qualcomm => generazione(&d.chip).is_some(),
        _ => false,
    })?;
    scaricata(s.a).is_none().then_some((s.a, s.lungo))
}

/// Whether the card is one `TensorRT` for RTX runs on: the 30 series and later.
fn rtx(nome: &str) -> bool {
    let n = nome.to_uppercase();
    n.contains("NVIDIA")
        && n.contains("RTX")
        && !n.contains("QUADRO")
        && n.split(|c: char| !c.is_ascii_digit())
            .find(|t| t.len() >= 4)
            // RTX 2080, but also the RTX 4000 and 6000 for work, some of which are older: there
            // the trial tells.
            .is_some_and(|t| !t.starts_with("20"))
        || (n.contains("NVIDIA") && n.contains("RTX A"))
}

/// The version of Qualcomm's NPU in a chip, of those that run these networks. `Some("")` for a
/// chip not known by name, which may be newer.
fn generazione(chip: &str) -> Option<&'static str> {
    let n = chip.trim().to_uppercase();
    // Computers: X1E80100, X1P42100, X126100, X2E88100.
    if let Some(x) = n.split(|c: char| !c.is_ascii_alphanumeric()).find(|p| {
        p.len() > 5 && p.starts_with('X') && p[1..].starts_with(|c: char| c.is_ascii_digit())
    }) {
        return Some(match &x[1..2] {
            "1" => "V73",
            "2" => "V81",
            _ => "",
        });
    }
    let numero: u32 = n.strip_prefix("SM")?.get(..4)?.parse().ok()?;
    Some(match numero {
        8450 | 8475 | 7475 => "V69",
        8550 | 8635 | 7675 | 7635 => "V73",
        8650 => "V75",
        8750 | 8735 | 7750 => "V79",
        8850 | 8845 => "V81",
        n if n > 8850 => "",
        _ => return None,
    })
}

/// Downloads what [`da_scaricare`] says; `avanza` is told how much is done, from 0 to 1.
///
/// # Errors
/// Why it could not.
pub fn scarica(
    a: Acceleratore,
    ferma: &AtomicBool,
    avanza: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let s = scarico(a).ok_or("nothing to download")?;
    let d = cartella_scarico(s).ok_or("no folder")?;
    let tmp = d.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let fatto = download(
        &[FileSpec {
            name: s.nome,
            size: Some(s.lungo),
            sha256: Some(s.sha256),
            max: s.lungo,
        }],
        &[s.da.to_owned()],
        &tmp,
        &lightcraft_fetch::Options::default(),
        ferma,
        &mut |p| avanza(p.done as f32 / s.lungo as f32 * 0.95),
    )
    .map_err(|e| e.to_string())
    .and_then(|()| {
        let archivio = tmp.join(s.nome);
        let chip = DOVE.get().map_or("", |d| d.chip.as_str());
        estrai(&archivio, s, &tmp, generazione(chip).unwrap_or(""))?;
        std::fs::remove_file(archivio).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&d);
        std::fs::rename(&tmp, &d).map_err(|e| e.to_string())
    });
    if let Err(e) = fatto {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    avanza(1.0);
    // What was tried before did not have it.
    GIRO.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Takes the libraries out of the archive: of Qualcomm's, those for this phone.
fn estrai(archivio: &Path, s: &Scarico, dove: &Path, npu: &str) -> Result<(), String> {
    let f = std::fs::File::open(archivio).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut trovata = false;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let intero = e.name().map_err(|e| e.to_string())?.into_owned();
        let Some(nome) = intero.strip_prefix(s.dentro) else {
            continue;
        };
        if nome.is_empty()
            || nome.contains(['/', '\\'])
            // (the last are the signatures Windows wants for what runs on the NPU)
            || !(nome.contains(".so") || nome.ends_with(".dll") || nome.ends_with(".cat"))
            || (s.a == Acceleratore::Qualcomm && !serve(nome, npu))
        {
            continue;
        }
        trovata |= nome == s.prima;
        let mut out = std::fs::File::create(dove.join(nome)).map_err(|e| e.to_string())?;
        std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
    }
    if trovata {
        Ok(())
    } else {
        Err(format!("{} is not in the archive", s.prima))
    }
}

/// Whether a library of Qualcomm's is of use with the NPU of version `npu`.
fn serve(nome: &str, npu: &str) -> bool {
    let n = nome.to_lowercase();
    let n = n.strip_prefix("lib").unwrap_or(&n);
    let versione = n.strip_prefix("qnnhtpv").map(|r| &r[..r.len().min(2)]);
    match versione {
        Some("68") => false,
        Some(v) => npu.is_empty() || npu.ends_with(v),
        None => n.starts_with("qnnhtp") || n.starts_with("qnnsystem.") || nome == QUALCOMM,
    }
}

/// Whether the libraries of `a` were downloaded, and can be deleted.
#[must_use]
pub fn scaricate(a: Acceleratore) -> bool {
    scarico(a).is_some() && scaricata(a).is_some()
}

/// Deletes the libraries downloaded for `a`. Those in use stay until the app closes.
pub fn togli(a: Acceleratore) {
    if let Some(d) = scarico(a).and_then(cartella_scarico) {
        let _ = std::fs::remove_dir_all(d);
    }
    GIRO.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::intelligenti;

    /// With the libraries of `tools/librerie_reti.py` in `KROMA_LIBRERIE`: whether they are here.
    pub(crate) fn pronto() -> bool {
        let Some(d) = std::env::var_os("KROMA_LIBRERIE") else {
            return false;
        };
        intelligenti::diario(|c| eprintln!("LOG {c}"));
        prepara(Dove {
            librerie: std::env::split_paths(&d).collect(),
            cartella: Some(std::env::temp_dir().join(format!("kroma-acc-{}", std::process::id()))),
            chip: std::env::var("KROMA_CHIP").unwrap_or_default(),
        });
        assert!(motore().is_some(), "ONNX Runtime does not start");
        true
    }

    /// Something like a photo, for a network that wants `forma`.
    fn quadro(forma: &[usize]) -> Vec<f32> {
        let prima = forma[1] <= 4;
        let (h, w, c) = if prima {
            (forma[2], forma[3], forma[1])
        } else {
            (forma[1], forma[2], forma[3])
        };
        let mut v = vec![0.0; h * w * c];
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
                let dentro = f32::from(fx * fx + fy * fy < 0.06);
                for k in 0..c {
                    let luce = 0.5 + 0.3 * (fx * 9.0 + k as f32).sin() * (fy * 7.0).cos();
                    let i = if prima {
                        (k * h + y) * w + x
                    } else {
                        (y * w + x) * c + k
                    };
                    v[i] = if k == 3 {
                        dentro
                    } else {
                        luce * (0.4 + 0.6 * dentro)
                    };
                }
            }
        }
        v
    }

    /// The networks give the same answers whatever runs them. `KROMA_ACC` names an accelerator
    /// that has to do well: without, those that are there are tried and told.
    #[test]
    fn every_network_answers_the_same_everywhere() {
        if !pronto() {
            return;
        }
        let vuole = std::env::var("KROMA_ACC").ok();
        let una = std::env::var("KROMA_RETE").ok();
        if let Some(a) = vuole.as_deref().and_then(Acceleratore::da) {
            scegli(Scelta::Solo(a));
        }
        for m in intelligenti::tutte() {
            if una.as_ref().is_some_and(|u| u != m.nome()) {
                continue;
            }
            let dati = quadro(m.forma());
            // The first times also make them ready.
            m.con_tract(&dati).expect("tract runs");
            let t = Instant::now();
            let tract = m.con_tract(&dati).expect("tract runs");
            let vecchio = t.elapsed();
            let qui = m.rete().sul_processore(&dati).expect("runs");
            let t = Instant::now();
            let qui2 = m.rete().sul_processore(&dati).expect("runs");
            eprintln!(
                "MIS {}: tract {vecchio:.0?}, ONNX Runtime {:.0?}",
                m.nome(),
                t.elapsed()
            );
            assert!(uguali(&qui, &tract, 0.01), "{}: tract differs", m.nome());
            assert!(uguali(&qui, &qui2, 1e-4));
            // Any time is good here: what counts is the answer.
            m.rete().prova(&dati, &qui, f32::MAX, 0);
            for a in Acceleratore::TUTTI {
                let p = nota(a, m.nome());
                if let Some(p) = p {
                    eprintln!(
                        "MIS {} on {}: {:?} {:.0} ms",
                        m.nome(),
                        a.id(),
                        p.esito,
                        p.ms
                    );
                    assert_ne!(p.esito, Esito::Sbagliata, "{} on {}", m.nome(), a.id());
                }
                if vuole.as_deref() == Some(a.id()) {
                    assert!(p.is_some_and(|p| p.esito == Esito::Buona), "{p:?}");
                    // The next one is answered by it, made ready again from what was kept.
                    *prendi(&m.rete().veloce) = None;
                    let mai = |_: &[f32]| Err("the accelerator should have answered".to_owned());
                    let o = m.rete().esegui(&dati, &mai).expect("runs");
                    assert!(uguali(&o, &qui, VICINO));
                }
            }
        }
    }

    /// The makers' archives, in the folder `KROMA_ARCHIVI`, give the libraries that are needed,
    /// and without the chip nothing worse happens than not using it.
    #[test]
    fn the_downloaded_libraries_come_out_of_their_archives() {
        let Some(da) = std::env::var_os("KROMA_ARCHIVI").map(PathBuf::from) else {
            return;
        };
        if !pronto() {
            return;
        }
        let q = Scarico {
            a: Acceleratore::Qualcomm,
            da: "",
            nome: "qnn-runtime-2.53.0.aar",
            lungo: 0,
            sha256: "",
            dentro: "jni/arm64-v8a/",
            prima: "libQnnHtp.so",
        };
        let d = std::env::temp_dir().join(format!("kroma-npu-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("a folder");
        estrai(&da.join(q.nome), &q, &d, "V75").expect("opens");
        let mut nomi: Vec<String> = std::fs::read_dir(&d)
            .expect("lists")
            .flatten()
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .collect();
        nomi.sort();
        eprintln!("MIS for V75: {nomi:?}");
        assert!(nomi.contains(&"libQnnHtpV75Skel.so".to_owned()));
        assert!(!nomi.iter().any(|n| n.contains("V73")));
        let _ = std::fs::remove_dir_all(&d);

        let Some(s) = scarico(Acceleratore::Nvidia) else {
            return;
        };
        let d = cartella_scarico(s).expect("a folder");
        assert!(d.ends_with("nvidia-0.5.1"), "{}", d.display());
        std::fs::create_dir_all(&d).expect("a folder");
        estrai(&da.join(s.nome), s, &d, "").expect("opens");
        assert!(scaricate(Acceleratore::Nvidia) && possibile(Acceleratore::Nvidia));
        let m = intelligenti::rete_volto();
        let e = m.rete().sessione(Acceleratore::Nvidia).err();
        eprintln!("MIS without a card: {e:?}");
        assert!(e.is_some());
        togli(Acceleratore::Nvidia);
        assert!(!possibile(Acceleratore::Nvidia));
    }

    /// A trial that closes the app twice is not made again.
    #[test]
    fn what_closes_the_app_is_left_alone() {
        let mut m = Memoria::default();
        let p = |esito| Prova {
            esito,
            ms: 0.0,
            prima: 1.0,
        };
        m.prove.insert("gpu/volto".into(), p(Esito::Buona));
        for giro in 0..2 {
            m.prove.insert("gpu/tocco".into(), p(Esito::InProva));
            riprendi(&mut m);
            assert_eq!(
                m.prove.get("gpu/tocco").map(|p| p.esito),
                (giro > 0).then_some(Esito::Caduta)
            );
        }
        assert_eq!(m.prove["gpu/volto"].esito, Esito::Buona);
    }

    /// While an accelerator is tried the answer is already here, and the next one is its own.
    #[test]
    fn nobody_waits_for_the_trial() {
        if !pronto() || !possibile(Acceleratore::Grafica) {
            return;
        }
        let m = intelligenti::rete_volto();
        let dati = quadro(m.forma());
        let giusta = m.rete().sul_processore(&dati).expect("runs");
        let r = Arc::new(Rete::nuova("prova", m.forma().to_vec(), || {
            include_bytes!("../modelli/volto.onnx").as_slice().into()
        }));
        let o = r.esegui(&dati, &|_| Ok(giusta.clone())).expect("runs");
        assert_eq!(o, giusta);
        r.aspetta();
        let p = nota(Acceleratore::Grafica, "prova");
        eprintln!("MIS trial: {p:?}");
        assert!(p.is_none_or(|p| !matches!(p.esito, Esito::InProva | Esito::Sbagliata)));
    }

    /// Tries `rete` on the accelerator of `KROMA_ACC`, against `giusta` and what ONNX Runtime does
    /// on the processor.
    pub(crate) fn come_le_altre(rete: &Rete, dati: &[f32], giusta: &[Vec<f32>]) {
        let qui = rete.sul_processore(dati).expect("runs");
        assert!(uguali(&qui, giusta, 0.01), "{}", rete.nome);
        let Some(a) = std::env::var("KROMA_ACC")
            .ok()
            .and_then(|a| Acceleratore::da(&a))
        else {
            return;
        };
        scegli(Scelta::Solo(a));
        rete.prova(dati, &qui, f32::MAX, 0);
        assert_eq!(nota(a, &rete.nome).map(|p| p.esito), Some(Esito::Buona));
    }

    #[test]
    fn an_answer_far_from_the_right_one_is_refused() {
        let v = vec![vec![1.0, 2.0, 3.0], vec![0.0; 4]];
        assert!(uguali(&v, &v, 0.01));
        assert!(uguali(&[vec![1.001, 2.0, 3.0], vec![0.001; 4]], &v, 0.01));
        assert!(!uguali(&[vec![1.3, 2.0, 3.0], vec![0.0; 4]], &v, 0.05));
        assert!(!uguali(&[vec![1.0, f32::NAN, 3.0], vec![0.0; 4]], &v, 0.05));
        assert!(!uguali(&[vec![1.0, 2.0, 3.0]], &v, 0.05));
        assert!(!uguali(&[vec![1.0, 2.0], vec![0.0; 4]], &v, 0.05));
    }

    #[test]
    fn chips_and_cards_are_known_by_name() {
        assert_eq!(generazione("SM8650"), Some("V75"));
        assert_eq!(generazione("SM8650-AB"), Some("V75"));
        assert_eq!(generazione("SM8950"), Some(""));
        assert_eq!(generazione("SM8350"), None);
        assert_eq!(generazione("Tensor G4"), None);
        for si in [
            "NVIDIA GeForce RTX 3060",
            "NVIDIA GeForce RTX 5090 Laptop GPU",
            "NVIDIA RTX A2000",
        ] {
            assert!(rtx(si), "{si}");
        }
        for no in [
            "NVIDIA GeForce RTX 2080 Ti",
            "NVIDIA GeForce GTX 1660",
            "Quadro RTX 4000",
            "AMD Radeon RX 7800 XT",
        ] {
            assert!(!rtx(no), "{no}");
        }
        assert!(serve("libQnnHtpV75Skel.so", "V75") && serve("libQnnHtpPrepare.so", "V75"));
        assert!(!serve("libQnnHtpV73Skel.so", "V75") && !serve("libQnnGpu.so", ""));
        assert!(serve("QnnHtpV73Stub.dll", "V73") && serve("libqnnhtpv73.cat", "V73"));
        assert!(!serve("libqnnhtpv81.cat", "V73") && !serve("QnnGpu.dll", "V73"));
        assert!(serve("QnnSystem.dll", "V73") && serve(QUALCOMM, "V73") && !serve("Genie.dll", ""));
        let pc = |n: &str| format!("Snapdragon(R) X Elite - {n} - Qualcomm(R) Oryon(TM) CPU");
        assert_eq!(generazione(&pc("X1E80100")), Some("V73"));
        assert_eq!(generazione(&pc("X126100")), Some("V73"));
        assert_eq!(generazione(&pc("X2E88100")), Some("V81"));
        assert_eq!(generazione("Snapdragon (TM) 8cx Gen 3 @ 3.0 GHz"), None);
        assert_eq!(
            generazione("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz"),
            None
        );
        assert!(serve("libQnnHtpV81Stub.so", "") && !serve("libQnnHtpV68Stub.so", ""));
    }

    /// The networks of the graphics card, written as ONNX files, give what the plain calculation
    /// does: every kind of layer there is.
    #[test]
    fn a_network_written_as_a_file_is_the_same() {
        use lightcraft_gpu::rete::{Misura, Rete as DiGrafica, Strato, sul_processore};
        if !pronto() {
            return;
        }
        let mut n = 0u32;
        let mut pesi = |quanti: usize| -> Vec<f32> {
            (0..quanti)
                .map(|_| {
                    n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    half::f16::from_f32((n >> 8) as f32 / (1 << 24) as f32 * 0.6 - 0.3).to_f32()
                })
                .collect()
        };
        let mut strato =
            |da, piu, somma, misura, lato, (entrano, escono), pendenze: &[f32]| Strato {
                da,
                piu,
                somma,
                misura,
                lato,
                entrano,
                escono,
                pesi: pesi(lato * lato * entrano * escono),
                scarti: pesi(if da == 2 { 0 } else { escono }),
                pendenze: pendenze.to_vec(),
            };
        let r = DiGrafica {
            canali: 4,
            strati: vec![
                strato(0, None, None, Misura::Pari, 3, (4, 8), &[0.0]),
                strato(1, None, Some(1), Misura::Pari, 3, (8, 8), &[0.25]),
                strato(2, None, None, Misura::Meta, 2, (8, 12), &[]),
                strato(3, None, Some(3), Misura::Pari, 1, (12, 12), &[]),
                strato(4, Some(3), None, Misura::Doppia, 2, (12, 8), &[0.0]),
                strato(5, Some(2), None, Misura::Pari, 3, (8, 3), &[0.1, 0.2, 0.3]),
            ],
        };
        let (w, h) = (12, 8);
        let dati: Vec<f32> = quadro(&[1, 4, h, w]);
        let giusta = vec![sul_processore(&r, w, h, &dati)];
        let f = crate::rete_onnx::scrivi(&r, w, h);
        let rete = Rete::nuova("scritta", vec![1, 4, h, w], move || f.clone().into());
        let o = rete.sul_processore(&dati).expect("runs");
        assert!(uguali(&o, &giusta, 1e-4));
    }
}
