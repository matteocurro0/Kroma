//! The neural networks that make a photo better, run on the graphics card.
//!
//! [`Rumore`] takes the noise out of a RAW better than the built-in filter: `DRUNet`, by Kai Zhang
//! and others ("Plug-and-Play Image Restoration with Deep Denoiser Prior"; MIT, code and weights
//! from the `KAIR` repository). It is large, so it is downloaded when the user asks for it, and
//! needs a graphics card.
//!
//! [`Dettagli`] works out the colours of a RAW with the same network ("plug and play", from the same
//! paper): what the sensor saw stays, and the network fills in the rest, a little finer each time.
//!
//! [`raddoppia`] makes a picture twice as large with its detail kept, and nothing invented: `DPSR`
//! by the same author (MIT, same repository), taught to undo a reduction faithfully. It is inside
//! the app.

use crate::acceleratore;
use half::f16;
use lightcraft_denoise_core::builtin::Builtin;
use lightcraft_denoise_core::run::{Error, TileRunner};
use lightcraft_fetch::{FileSpec, download};
use lightcraft_gpu::rete::{Esecutore, Misura, Rete, Strato};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// Where the downloaded networks are kept. Only the first call counts.
pub fn cartella(dir: PathBuf) {
    let _ = CARTELLA.set(dir);
}

/// How the settings name the network that cleans RAWs.
pub const RUMORE: &str = "drunet-color";
/// How the settings name the same network working out the colours too.
pub const DETTAGLI: &str = "drunet-demosaic";
/// Its version, for the same.
pub const RUMORE_VERSIONE: &str = "1.0";

const DA: &str = "https://github.com/cszn/KAIR/releases/download/v1.0";
const FILE: &str = "drunet_color.pth";
const LUNGO: u64 = 130_579_305;
const SHA256: &str = "479abe3c5327dfd10ff54a80ec7d4098ca80752a5c9492cdff31cee430bec4b4";
/// Weights in the network, kept in half precision once here.
const PESI: usize = 32_640_960;
/// Where the weights of each layer start in the file, in the network's order. The file is one,
/// known by its hash: nothing else of it needs to be read.
const INIZI: [usize; 64] = [
    36_961_017,
    51_715_873,
    97_673_225,
    95_903_705,
    9_452_153,
    97_378_297,
    72_736_633,
    13_138_585,
    97_951_769,
    97_820_689,
    90_005_433,
    9_599_617,
    30_980_817,
    48_766_737,
    10_189_449,
    28_031_681,
    54_812_473,
    90_595_265,
    31_570_649,
    93_544_401,
    34_601_713,
    28_621_513,
    13_286_049,
    46_407_433,
    49_356_569,
    55_697_233,
    25_672_377,
    72_884_097,
    111_557_465,
    74_981_257,
    100_786_225,
    16_235_185,
    14_961,
    36_970_241,
    120_994_657,
    60_940_137,
    98_099_233,
    58_056_537,
    52_453_169,
    70_377_329,
    10_779_281,
    85_155_745,
    91_185_097,
    32_242_409,
    87_646_129,
    60_415_841,
    100_196_393,
    51_863_337,
    96_051_169,
    96_641_001,
    110_377_801,
    110_967_633,
    15_645_353,
    84_418_449,
    87_515_049,
    32_094_945,
    85_008_281,
    130_431_849,
    97_230_833,
    97_525_761,
    55_402_305,
    55_549_769,
    110_223_417,
    110_370_881,
];

fn file() -> Option<PathBuf> {
    Some(CARTELLA.get()?.join("rumore.f16"))
}

/// Whether the network that cleans RAWs is here.
#[must_use]
pub fn rumore_pronta() -> bool {
    file()
        .and_then(|f| std::fs::metadata(f).ok())
        .is_some_and(|m| m.len() == PESI as u64 * 2)
}

/// Downloads the network that cleans RAWs; `avanza` is told how much is done, from 0 to 1.
///
/// # Errors
/// Why it could not.
pub fn scarica_rumore(ferma: &AtomicBool, avanza: &mut dyn FnMut(f32)) -> Result<(), String> {
    let f = file().ok_or("no folder for the networks")?;
    scarica_file((DA, FILE, LUNGO, SHA256), &f, &converti, ferma, avanza)
}

/// Where the downloaded networks are kept.
pub(crate) fn dove() -> Option<&'static Path> {
    CARTELLA.get().map(PathBuf::as_path)
}

/// What is made of the bytes of a published file.
type Lavorazione<'a> = &'a dyn Fn(&[u8]) -> Result<Vec<u8>, String>;

/// Downloads a published file (the folder it is in, its name, length and SHA-256) and keeps in
/// `f` what `fa` makes of it.
pub(crate) fn scarica_file(
    (da, nome, lungo, sha256): (&str, &'static str, u64, &'static str),
    f: &Path,
    fa: Lavorazione,
    ferma: &AtomicBool,
    avanza: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let d = f.parent().ok_or("no folder for the networks")?;
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    download(
        &[FileSpec {
            name: nome,
            size: Some(lungo),
            sha256: Some(sha256),
            max: lungo,
        }],
        &[da.to_owned()],
        d,
        &lightcraft_fetch::Options::default(),
        ferma,
        &mut |p| avanza(p.done as f32 / lungo as f32),
    )
    .map_err(|e| e.to_string())?;
    let scaricato = d.join(nome);
    let b = std::fs::read(&scaricato).map_err(|e| e.to_string())?;
    let fatto = fa(&b)?;
    let tmp = f.with_extension("tmp");
    std::fs::write(&tmp, fatto).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, f).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(scaricato);
    Ok(())
}

/// Adds the numbers of `v`, a published file's, to `o` in half precision.
pub(crate) fn in_mezzi(v: &[u8], o: &mut Vec<u8>) {
    for x in v.as_chunks::<4>().0 {
        o.extend(f16::from_f32(f32::from_le_bytes(*x)).to_le_bytes());
    }
}

/// The weights in the published file, layer after layer in half floats.
fn converti(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut mezzi = Vec::with_capacity(PESI * 2);
    for (s, da) in forma().iter().zip(INIZI) {
        let n = s.lato * s.lato * s.entrano * s.escono;
        let v = b.get(da..da + n * 4).ok_or("the file is too short")?;
        in_mezzi(v, &mut mezzi);
    }
    Ok(mezzi)
}

fn strato(da: usize, misura: Misura, entrano: usize, escono: usize) -> Strato {
    Strato {
        da,
        piu: None,
        somma: None,
        misura,
        lato: if misura == Misura::Pari { 3 } else { 2 },
        entrano,
        escono,
        pesi: Vec::new(),
        scarti: Vec::new(),
        pendenze: Vec::new(),
    }
}

/// The layers of `DRUNet`, without their weights: down through three halvings and up again, four
/// residual blocks at every size, each size added to the way up.
fn forma() -> Vec<Strato> {
    let canali = [64, 128, 256, 512];
    let mut v = vec![strato(0, Misura::Pari, 4, 64)];
    // Two convolutions, and what came in added to what comes out.
    fn blocchi(v: &mut Vec<Strato>, c: usize) {
        for _ in 0..4 {
            let da = v.len();
            v.push(Strato {
                pendenze: vec![0.0],
                ..strato(da, Misura::Pari, c, c)
            });
            v.push(Strato {
                somma: Some(da),
                ..strato(da + 1, Misura::Pari, c, c)
            });
        }
    }
    let mut lati = vec![1];
    for i in 0..3 {
        blocchi(&mut v, canali[i]);
        v.push(strato(v.len(), Misura::Meta, canali[i], canali[i + 1]));
        lati.push(v.len());
    }
    blocchi(&mut v, 512);
    for i in (0..3).rev() {
        v.push(Strato {
            piu: Some(lati[i + 1]),
            ..strato(v.len(), Misura::Doppia, canali[i + 1], canali[i])
        });
        blocchi(&mut v, canali[i]);
    }
    v.push(Strato {
        piu: Some(1),
        ..strato(v.len(), Misura::Pari, 64, 3)
    });
    v
}

/// Side of the tiles, in cells of the mosaic.
pub(crate) const TASSELLO: usize = 256;
/// Cells neighbouring tiles share.
pub(crate) const COMUNE: usize = 24;

/// The network that cleans RAWs, ready on the graphics card.
pub(crate) struct Rumore {
    esecutore: Rapida,
    /// Side of its tiles, in cells.
    lato: usize,
    /// The noise of the photo, and what is around the network: the scale where the noise is the
    /// same everywhere, and the colours worked out at the end.
    filtro: Builtin,
}

/// A network on the graphics card, or on what is found to be faster.
struct Rapida {
    esecutore: Esecutore,
    rete: Arc<acceleratore::Rete>,
}

impl Rapida {
    /// `rete` for pictures of side `lato`; the next time it is asked for, what was learnt of
    /// accelerators is still known.
    fn nuova(nome: &str, rete: fn() -> Result<Rete, String>, lato: usize) -> Result<Self, String> {
        static NOTE: Mutex<BTreeMap<String, Arc<acceleratore::Rete>>> = Mutex::new(BTreeMap::new());
        let r = rete()?;
        let nome = format!("{nome}{lato}");
        let mut note = NOTE.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Self {
            esecutore: Esecutore::nuovo(&r, lato, lato)?,
            rete: note
                .entry(nome.clone())
                .or_insert_with(|| {
                    let forma = vec![1, r.canali, lato, lato];
                    let dati = move || match rete() {
                        Ok(r) => crate::rete_onnx::scrivi(&r, lato, lato).into(),
                        Err(_) => Vec::new().into(),
                    };
                    Arc::new(acceleratore::Rete::nuova(nome, forma, dati).a_tasselli())
                })
                .clone(),
        })
    }

    fn esegui(&self, dati: &[f32]) -> Result<Vec<f32>, String> {
        self.rete
            .esegui(dati, &|d| Ok(vec![self.esecutore.esegui(d)?]))?
            .pop()
            .ok_or_else(|| "no answer".to_owned())
    }
}

/// The network that cleans RAWs, ready for pictures of side `lato`.
fn drunet(lato: usize) -> Result<Rapida, String> {
    Rapida::nuova("rumore", pesi_drunet, lato)
}

fn pesi_drunet() -> Result<Rete, String> {
    let b =
        std::fs::read(file().ok_or("no folder for the networks")?).map_err(|e| e.to_string())?;
    let mut pesi = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| f16::from_le_bytes(*x).to_f32());
    let mut strati = forma();
    for s in &mut strati {
        let n = s.lato * s.lato * s.entrano * s.escono;
        s.pesi.extend(pesi.by_ref().take(n));
    }
    Ok(Rete { canali: 4, strati })
}

impl Rumore {
    pub(crate) fn nuova(filtro: Builtin) -> Result<Self, String> {
        Self::da(filtro, TASSELLO)
    }

    /// The same for tiles of `lato` cells.
    fn da(filtro: Builtin, lato: usize) -> Result<Self, String> {
        Ok(Self {
            esecutore: drunet(lato)?,
            filtro,
            lato,
        })
    }

    /// Cleans the four colours of the mosaic, whose noise is one everywhere. The network knows
    /// pictures of three colours: it sees them twice, once with each of the two greens.
    fn pulisci(&self, piani: &[Vec<f32>]) -> Result<Vec<Vec<f32>>, Error> {
        let (min, max) = piani
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        // From 0 to 1, as the network wants; not stretched so much that the noise is more than
        // it was taught.
        let scala = 1.0 / (max - min).max(255.0 / 50.0);
        let n = self.lato * self.lato;
        let gira = |verde: usize| {
            let mut v = Vec::with_capacity(4 * n);
            for p in [0, verde, 3] {
                v.extend(piani[p].iter().map(|x| (x - min) * scala));
            }
            v.resize(4 * n, scala);
            self.esecutore.esegui(&v).map_err(Error::Runtime)
        };
        let (a, b) = (gira(1)?, gira(2)?);
        let torna = |v: f32| v / scala + min;
        let mezzo = |c: usize| {
            a[c * n..(c + 1) * n]
                .iter()
                .zip(&b[c * n..(c + 1) * n])
                .map(|(a, b)| torna((a + b) / 2.0))
                .collect()
        };
        let verde = |v: &[f32]| v[n..2 * n].iter().map(|v| torna(*v)).collect();
        Ok(vec![mezzo(0), verde(&a), verde(&b), mezzo(2)])
    }
}

impl TileRunner for Rumore {
    fn run(&self, input: &[f32]) -> Result<Vec<f32>, Error> {
        self.filtro
            .run_with(input, &|piani, _, _| self.pulisci(piani))
    }
}

/// The same for [`Dettagli`], whose network looks at every pixel.
pub(crate) const TASSELLO_DETTAGLI: usize = 128;
pub(crate) const COMUNE_DETTAGLI: usize = 24;
/// How rough what is filled in is thought to be, pass after pass, out of 255. Chosen
/// on photos taken apart and put together again: fewer passes did worse.
const PASSATE: [f32; 6] = [9.0, 7.0, 5.0, 3.0, 2.0, 1.0];

/// Cleans a RAW and works out its colours with the network, both.
pub(crate) struct Dettagli {
    rumore: Rumore,
    esecutore: Rapida,
    /// What brings red, green and blue to the same light, and the photo to that of the pictures
    /// the network learnt on.
    scala: [f32; 3],
}

impl Dettagli {
    /// For the photo with this `mosaico`, whose colours are laid out as `colore` says.
    pub(crate) fn nuova(
        filtro: Builtin,
        mosaico: &[f32],
        colore: &dyn Fn(usize) -> usize,
    ) -> Result<Self, String> {
        let mut somma = [(0f64, 0usize); 3];
        for i in (0..mosaico.len()).step_by(7) {
            // What is burnt has no colour.
            if mosaico[i] < 0.9 {
                let s = &mut somma[colore(i)];
                *s = (s.0 + f64::from(mosaico[i].max(0.0)), s.1 + 1);
            }
        }
        let media = somma.map(|(s, n)| (s / n.max(1) as f64).max(1e-4) as f32);
        let pari = media.map(|m| (media[1] / m).clamp(0.25, 6.0));
        let mut luci: Vec<f32> = (0..mosaico.len())
            .step_by(61)
            .map(|i| mosaico[i] * pari[colore(i)])
            .collect();
        let cima = if luci.is_empty() {
            1.0
        } else {
            let i = (luci.len() - 1) * 99 / 100;
            *luci.select_nth_unstable_by(i, f32::total_cmp).1
        };
        Ok(Self {
            rumore: Rumore::da(filtro, TASSELLO_DETTAGLI)?,
            esecutore: drunet(2 * TASSELLO_DETTAGLI)?,
            scala: pari.map(|p| p * 0.85 / cima.clamp(0.02, 2.0)),
        })
    }

    /// Fills in better what `rgb`, three planes, had worked out from its neighbours.
    fn affina(&self, rgb: &mut [f32]) -> Result<(), Error> {
        let lato = 2 * TASSELLO_DETTAGLI;
        let n = lato * lato;
        // As the eye sees light, where the network learnt.
        let mut v: Vec<f32> = (0..3 * n)
            .map(|i| (rgb[i] * self.scala[i / n]).max(0.0).powf(1.0 / 2.2))
            .collect();
        let vero = |c: usize, i: usize| {
            let (x, y) = (i % lato % 2, i / lato % 2);
            c == x + y
        };
        let visto = v.clone();
        v.resize(4 * n, 0.0);
        for s in PASSATE {
            v[3 * n..].fill(s / 255.0);
            let o = self.esecutore.esegui(&v).map_err(Error::Runtime)?;
            for c in 0..3 {
                for i in 0..n {
                    let k = c * n + i;
                    v[k] = if vero(c, i) { visto[k] } else { o[k] };
                }
            }
        }
        for (i, r) in rgb.iter_mut().enumerate().take(3 * n) {
            if !vero(i / n, i % n) {
                *r = v[i].max(0.0).powf(2.2) / self.scala[i / n];
            }
        }
        Ok(())
    }
}

impl TileRunner for Dettagli {
    fn run(&self, input: &[f32]) -> Result<Vec<f32>, Error> {
        let mut rgb = self.rumore.run(input)?;
        self.affina(&mut rgb)?;
        Ok(rgb)
    }
}

/// The weights of the network that doubles pictures.
static DOPPIA: &[u8] = include_bytes!("../modelli/doppia.f16");
/// Side of its tiles, in pixels, and how much of each side only helps the rest: a phone's
/// graphics card takes smaller buffers.
const LATO: usize = if cfg!(target_os = "android") {
    192
} else {
    256
};
const MARGINE: usize = 20;

/// The layers of `DPSR` for twice the size: sixteen residual blocks, then four pixels from each.
fn forma_doppia() -> Vec<Strato> {
    const C: usize = 96;
    let relu = |s: Strato| Strato {
        pendenze: vec![0.0],
        ..s
    };
    let pari = |da, entrano, escono| strato(da, Misura::Pari, entrano, escono);
    let mut v = vec![pari(0, 4, C)];
    for _ in 0..16 {
        let da = v.len();
        v.push(relu(pari(da, C, C)));
        v.push(Strato {
            somma: Some(da),
            ..pari(da + 1, C, C)
        });
    }
    v.push(Strato {
        somma: Some(1),
        ..pari(v.len(), C, C)
    });
    v.push(relu(pari(v.len(), C, 4 * C)));
    // The four channels of each colour become the four pixels.
    let mut apre = strato(v.len(), Misura::Doppia, 4 * C, C);
    apre.pesi = vec![0.0; 4 * C * C * 4];
    for i in 0..4 * C {
        apre.pesi[(i * C + i / 4) * 4 + i % 4] = 1.0;
    }
    v.push(apre);
    v.push(relu(pari(v.len(), C, C)));
    v.push(pari(v.len(), C, 3));
    v
}

fn doppia() -> Rete {
    let mut pesi = DOPPIA
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| f16::from_le_bytes(*x).to_f32());
    let mut strati = forma_doppia();
    let ultimo = strati.len() - 1;
    for (i, s) in strati.iter_mut().enumerate() {
        if s.misura == Misura::Doppia {
            continue;
        }
        let n = s.lato * s.lato * s.entrano * s.escono;
        s.pesi.extend(pesi.by_ref().take(n));
        if i != ultimo {
            s.scarti.extend(pesi.by_ref().take(s.escono));
        }
    }
    Rete { canali: 4, strati }
}

/// Makes a picture of `w` × `h` twice as large. `leggi(x, y)` gives its pixels, 0 to 1 as they are
/// shown, and `scrivi` gets those of the large one; `avanza` is told how much is done, and stops
/// it by answering `false`.
///
/// # Errors
/// Without a graphics card that can, or when stopped.
pub fn raddoppia(
    (w, h): (usize, usize),
    leggi: &dyn Fn(usize, usize) -> [f32; 3],
    scrivi: &mut dyn FnMut(usize, usize, [f32; 3]),
    avanza: &dyn Fn(f32) -> bool,
) -> Result<(), String> {
    let e = Rapida::nuova("doppia", || Ok(doppia()), LATO)?;
    let passo = LATO - 2 * MARGINE;
    let (nx, ny) = (w.div_ceil(passo), h.div_ceil(passo));
    let n = LATO * LATO;
    // The fourth plane is the noise to take out: none.
    let mut dentro = vec![0f32; 4 * n];
    for i in 0..nx * ny {
        if !avanza(i as f32 / (nx * ny) as f32) {
            return Err("stopped".into());
        }
        let (x0, y0) = (i % nx * passo, i / nx * passo);
        for y in 0..LATO {
            for x in 0..LATO {
                // Past the edges, the edge.
                let p = leggi(
                    (x0 + x).saturating_sub(MARGINE).min(w - 1),
                    (y0 + y).saturating_sub(MARGINE).min(h - 1),
                );
                for c in 0..3 {
                    dentro[c * n + y * LATO + x] = p[c];
                }
            }
        }
        let fuori = e.esegui(&dentro)?;
        for y in y0 * 2..((y0 + passo).min(h)) * 2 {
            for x in x0 * 2..((x0 + passo).min(w)) * 2 {
                let j = (y - y0 * 2 + 2 * MARGINE) * 2 * LATO + x - x0 * 2 + 2 * MARGINE;
                scrivi(
                    x,
                    y,
                    [fuori[j], fuori[4 * n + j], fuori[8 * n + j]].map(|v| v.clamp(0.0, 1.0)),
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layers_hold_the_weights() {
        let v = forma();
        assert_eq!(v.len(), INIZI.len());
        let n: usize = v
            .iter()
            .map(|s| s.lato * s.lato * s.entrano * s.escono)
            .sum();
        assert_eq!(n, PESI);
        let n: usize = doppia()
            .strati
            .iter()
            .filter(|s| s.misura == Misura::Pari)
            .map(|s| s.pesi.len() + s.scarti.len())
            .sum();
        assert_eq!(n * 2, DOPPIA.len());
    }

    /// The networks made of tiles say the same through ONNX Runtime, and on an accelerator.
    #[test]
    fn the_tiles_are_the_same_on_accelerators() {
        if !crate::acceleratore::tests::pronto() {
            return;
        }
        if let Some(d) = std::env::var_os("KROMA_RETI") {
            cartella(d.into());
        }
        const L: usize = 96;
        let img =
            image_di(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg"));
        let mut dati = vec![0f32; 4 * L * L];
        for i in 0..L * L {
            for (c, v) in img.data[(i / L + 60) * img.width + i % L + 180]
                .iter()
                .take(3)
                .enumerate()
            {
                dati[c * L * L + i] = f32::from(*v) / 255.0;
            }
        }
        let mut reti = vec![Rapida::nuova("doppia", || Ok(doppia()), L)];
        if rumore_pronta() {
            reti.push(drunet(L));
        }
        for r in reti {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("MIS no graphics card: {e}");
                    return;
                }
            };
            let giusta = vec![r.esecutore.esegui(&dati).unwrap()];
            crate::acceleratore::tests::come_le_altre(&r.rete, &dati, &giusta);
        }
    }

    /// A picture reduced to half and doubled again is nearer to what it was than one enlarged
    /// the usual way.
    #[test]
    fn a_doubled_picture_keeps_its_detail() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let img = image_di(&p);
        let (w, h) = (300, 200);
        let vera = |x: usize, y: usize| img.data[(y + 60) * img.width + x + 80].map(f32::from);
        let mezza = |x: usize, y: usize| -> [f32; 3] {
            std::array::from_fn(|c| {
                let s = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(a, b)| vera(2 * x + a, 2 * y + b)[c])
                    .iter()
                    .sum::<f32>();
                s / 4.0 / 255.0
            })
        };
        let mut doppia = vec![[0f32; 3]; w * h];
        if let Err(e) = raddoppia(
            (w / 2, h / 2),
            &mezza,
            &mut |x, y, p| doppia[y * w + x] = p,
            &|_| true,
        ) {
            eprintln!("skipped: {e}");
            return;
        }
        let errore = |f: &dyn Fn(usize, usize) -> [f32; 3]| -> f32 {
            let mut e = 0.0;
            for y in 4..h - 4 {
                for x in 4..w - 4 {
                    let (a, b) = (f(x, y), vera(x, y));
                    e += (0..3).map(|c| (a[c] - b[c] / 255.0).powi(2)).sum::<f32>();
                }
            }
            e
        };
        let nuova = errore(&|x, y| doppia[y * w + x]);
        let solita = errore(&|x, y| {
            // Between the four nearest.
            let (fx, fy) = (x as f32 / 2.0 - 0.25, y as f32 / 2.0 - 0.25);
            let (ix, iy) = (fx as usize, fy as usize);
            let (tx, ty) = (fx.fract(), fy.fract());
            std::array::from_fn(|c| {
                let g = |a, b| mezza(ix + a, iy + b)[c];
                (g(0, 0) * (1.0 - tx) + g(1, 0) * tx) * (1.0 - ty)
                    + (g(0, 1) * (1.0 - tx) + g(1, 1) * tx) * ty
            })
        });
        eprintln!("MIS doubled: {nuova} against {solita}");
        assert!(nuova < solita * 0.7, "{nuova} against {solita}");
    }

    fn image_di(p: &Path) -> crate::Rgba8 {
        let b = std::fs::read(p).expect("read");
        crate::miniature::sviluppata(b, &crate::DevelopSettings::default(), 4096).expect("decodes")
    }

    /// With the network downloaded (`KROMA_RETI`), a noisy mosaic comes out nearer to the clean
    /// one than with the built-in filter.
    #[test]
    fn the_network_cleans_better() {
        let Some(d) = std::env::var_os("KROMA_RETI") else {
            return;
        };
        let d = PathBuf::from(d);
        // Beside it, the file as published.
        if let Ok(b) = std::fs::read(d.join(FILE)) {
            let qui = std::fs::read(d.join("rumore.f16")).expect("reads");
            assert!(converti(&b).expect("converts") == qui);
            eprintln!("MIS the published file becomes the same weights");
        }
        cartella(d);
        let img =
            image_di(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg"));
        let t = TASSELLO;
        let (a, b) = (0.008f32, 3e-5f32);
        let mut seme = 7u64;
        let mut caso = || {
            seme = seme
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seme >> 40) as f32 + 0.5) / (1u64 << 24) as f32
        };
        let mut pulito = Vec::new();
        let mut sporco = Vec::new();
        for (c, dx, dy) in [(0, 0, 0), (1, 1, 0), (1, 0, 1), (2, 1, 1)] {
            for i in 0..t * t {
                let (x, y) = (i % t * 2 + dx, i / t * 2 + dy);
                let p = img.data[y.min(img.height - 1) * img.width + x.min(img.width - 1)];
                let v = (f32::from(p[c]) / 255.0).powf(2.2) * 0.8;
                let g = (-2.0 * caso().ln()).sqrt() * (std::f32::consts::TAU * caso()).cos();
                pulito.push(v);
                sporco.push(v + g * (a * v + b).sqrt());
            }
        }
        let filtro = Builtin::with_noise((a, b));
        let rete = match Rumore::nuova(filtro) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipped: {e}");
                return;
            }
        };
        let ora = std::time::Instant::now();
        // The error where each plane has its samples, as the eye sees it.
        let errore = |rgb: &[f32]| -> f32 {
            let l = 2 * t;
            let mut e = 0.0;
            for (k, (c, dx, dy)) in [(0, 0, 0), (1, 1, 0), (1, 0, 1), (2, 1, 1)]
                .into_iter()
                .enumerate()
            {
                for i in 0..t * t {
                    let v = rgb[c * l * l + (i / t * 2 + dy) * l + i % t * 2 + dx];
                    e += (v.max(0.0).sqrt() - pulito[k * t * t + i].sqrt()).powi(2);
                }
            }
            e / (4 * t * t) as f32
        };
        let r = errore(&rete.run(&sporco).expect("runs"));
        eprintln!("MIS network tile in {:.1} s", ora.elapsed().as_secs_f32());
        let f = errore(&filtro.run(&sporco).expect("runs"));
        eprintln!("MIS network {r:e}, filter {f:e}");
        assert!(r < f * 0.85, "{r:e} against {f:e}");
    }

    /// The colours the network works out are nearer to the true ones than those of the usual way.
    #[test]
    fn the_network_works_out_finer_detail() {
        let Some(d) = std::env::var_os("KROMA_RETI") else {
            return;
        };
        cartella(PathBuf::from(d));
        let img =
            image_di(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg"));
        let t = TASSELLO_DETTAGLI;
        let l = 2 * t;
        // Reduced to half, so that it has detail in every pixel; red and blue darker, as sensors
        // see them.
        let luce = [0.5f32, 1.0, 0.7];
        let vera = |c: usize, x: usize, y: usize| {
            let s: f32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .map(|(a, b)| {
                    let (x, y) = (2 * x + a, 2 * y + b);
                    let p = img.data[y.min(img.height - 1) * img.width + x.min(img.width - 1)];
                    (f32::from(p[c]) / 255.0).powf(2.2)
                })
                .sum();
            s / 4.0 * 0.6 * luce[c]
        };
        let mosaico: Vec<f32> = (0..l * l)
            .map(|i| vera(i % l % 2 + i / l % 2, i % l, i / l))
            .collect();
        let mut piani = Vec::new();
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            piani.extend((0..t * t).map(|i| mosaico[(i / t * 2 + dy) * l + i % t * 2 + dx]));
        }
        let filtro = Builtin::with_noise((1e-6, 1e-8));
        let r = match Dettagli::nuova(filtro, &mosaico, &|i| i % l % 2 + i / l % 2) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipped: {e}");
                return;
            }
        };
        let errore = |rgb: &[f32]| -> f32 {
            let mut e = 0.0;
            for c in 0..3 {
                for y in 8..l - 8 {
                    for x in 8..l - 8 {
                        let v = rgb[c * l * l + y * l + x].max(0.0) / luce[c];
                        e += (v.sqrt() - (vera(c, x, y) / luce[c]).sqrt()).powi(2);
                    }
                }
            }
            e
        };
        let ora = std::time::Instant::now();
        let fine = errore(&r.run(&piani).expect("runs"));
        eprintln!("MIS detail tile in {:.1} s", ora.elapsed().as_secs_f32());
        let solito = errore(&filtro.run(&piani).expect("runs"));
        eprintln!("MIS detail {fine}, usual {solito}");
        assert!(fine < solito * 0.6, "{fine} against {solito}");
    }

    /// A piece of a real RAW, seen by both (`KROMA_RAW_SAMPLES`, `KROMA_RETI`): the same light and
    /// colour, whatever the detail. The pictures go to `KROMA_VEDI`.
    #[test]
    fn finer_detail_keeps_the_colours_of_a_raw() {
        let v = |n: &str| std::env::var_os(n).map(PathBuf::from);
        let (Some(reti), Some(campioni)) = (v("KROMA_RETI"), v("KROMA_RAW_SAMPLES")) else {
            return;
        };
        cartella(reti);
        let b = std::fs::read(campioni.join("IMG_1813.CR2")).expect("reads");
        let m = lightcraft_raw::decode(&b).expect("decodes");
        let m = m.normalized().expect("normalised");
        let cfa = m.cfa.clone().expect("a mosaic");
        let colore = |i: usize| usize::from(cfa.color_at(i % m.width, i / m.width));
        let misura = lightcraft_denoise_core::builtin::measure_noise(&m.data, m.width, m.height);
        let filtro = misura.map_or_else(Builtin::default, Builtin::with_noise);
        let r = match Dettagli::nuova(filtro, &m.data, &colore) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipped: {e}");
                return;
            }
        };
        eprintln!("MIS noise {misura:?}, scale {:?}", r.scala);
        let t = TASSELLO_DETTAGLI;
        let l = 2 * t;
        // The piece with the most fine detail, starting where red is.
        let ricco = |x0: usize, y0: usize| -> f32 {
            let mut s = 0.0;
            for y in (y0..y0 + l).step_by(4) {
                for x in (x0..x0 + l).step_by(3) {
                    let i = y * m.width + x;
                    s += (m.data[i] - m.data[i + 2]).abs() / (m.data[i] + m.data[i + 2] + 0.01);
                }
            }
            s
        };
        let (mut x0, mut y0) = (1..m.height / l - 1)
            .flat_map(|j| (1..m.width / l - 1).map(move |i| (i * l, j * l)))
            .max_by(|a, b| ricco(a.0, a.1).total_cmp(&ricco(b.0, b.1)))
            .expect("large enough");
        while cfa.color_at(x0, y0) != 0 {
            if cfa.color_at(x0 + 1, y0) == 0 {
                x0 += 1;
            } else {
                y0 += 1;
            }
        }
        let mut piani = Vec::new();
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            piani.extend(
                (0..t * t).map(|i| m.data[(y0 + i / t * 2 + dy) * m.width + x0 + i % t * 2 + dx]),
            );
        }
        let a = filtro.run(&piani).expect("runs");
        let pulita = r.rumore.run(&piani).expect("runs");
        let mut b = pulita.clone();
        r.affina(&mut b).expect("runs");
        for c in 0..3 {
            let media = |v: &[f32]| v[c * l * l..(c + 1) * l * l].iter().sum::<f32>();
            let q = media(&b) / media(&a);
            assert!((q - 1.0).abs() < 0.03, "colour {c} changed by {q}");
        }
        if let Some(d) = v("KROMA_VEDI") {
            for (nome, v) in [
                ("solito.png", &a),
                ("pulita.png", &pulita),
                ("fine.png", &b),
            ] {
                let o = std::fs::File::create(d.join(nome)).expect("file");
                let mut e = png::Encoder::new(o, l as u32, l as u32);
                e.set_color(png::ColorType::Rgb);
                let px: Vec<u8> = (0..3 * l * l)
                    .map(|i| {
                        let c = i % 3;
                        let v = v[c * l * l + i / 3] * r.scala[c];
                        (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8
                    })
                    .collect();
                let mut w = e.write_header().expect("header");
                w.write_image_data(&px).expect("pixels");
            }
        }
    }
}
