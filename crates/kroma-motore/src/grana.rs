//! Noise taken out of a photo whatever it comes from: a JPEG, a picture already developed, the
//! RAW of a sensor that is not a Bayer mosaic. `SCUNet`, by Kai Zhang and others ("Practical Blind
//! Image Denoising via Swin-Conv-UNet and Data Synthesis"; Apache-2.0, code and weights), which
//! learnt on pictures ruined the way cameras and files do: it needs not be told how noisy they are.
//!
//! The app has the network without its weights, which are downloaded once from where its authors
//! published them.

use crate::acceleratore::Rete;
use lightcraft_raster::Rgb32f;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

const DA: &str = "https://github.com/cszn/KAIR/releases/download/v1.0";
const FILE: &str = "scunet_color_real_psnr.pth";
const LUNGO: u64 = 71_982_841;
const SHA256: &str = "fa78899ba2caec9d235a900e91d96c689da71c42029230c2028b00f09f809c2e";

/// The ONNX file without its weights: pieces of it, each after its length and where in the
/// published file are the weights that follow it, and how many.
static SENZA: &[u8] = include_bytes!("../modelli/grana.senza");

/// Side of the tiles.
const LATO: usize = 256;
/// Pixels neighbouring tiles share: half only help the rest, in the others one fades in the next.
const COMUNE: usize = 48;
const PASSO: usize = LATO - COMUNE;
/// Of those, the ones at the very edge that are not used.
const BORDO: usize = 8;

fn file() -> Option<PathBuf> {
    Some(crate::reti::dove()?.join("grana-1.onnx"))
}

/// Whether the network is here.
#[must_use]
pub fn pronta() -> bool {
    static LUNGA: OnceLock<u64> = OnceLock::new();
    let lunga = *LUNGA.get_or_init(|| pezzi().map(|(p, _, n)| (p.len() + 2 * n) as u64).sum());
    file()
        .and_then(|f| std::fs::metadata(f).ok())
        .is_some_and(|m| m.len() == lunga)
}

/// Downloads the network; `avanza` is told how much is done, from 0 to 1.
///
/// # Errors
/// Why it could not.
pub fn scarica(ferma: &AtomicBool, avanza: &mut dyn FnMut(f32)) -> Result<(), String> {
    let f = file().ok_or("no folder for the networks")?;
    crate::reti::scarica_file((DA, FILE, LUNGO, SHA256), &f, &monta, ferma, avanza)
}

/// The pieces of [`SENZA`]: what is written, then where its weights start and how many they are.
fn pezzi() -> impl Iterator<Item = (&'static [u8], usize, usize)> {
    let mut resto = SENZA;
    std::iter::from_fn(move || {
        let (testa, dopo) = resto.split_at_checked(12)?;
        let n = |i: usize| {
            u32::from_le_bytes([testa[i], testa[i + 1], testa[i + 2], testa[i + 3]]) as usize
        };
        let (pezzo, dopo) = dopo.split_at_checked(n(0))?;
        resto = dopo;
        Some((pezzo, n(4), n(8)))
    })
}

/// The whole network, from the published file `b`.
fn monta(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut o = Vec::with_capacity(SENZA.len() + b.len() / 2);
    for (pezzo, da, n) in pezzi() {
        o.extend_from_slice(pezzo);
        let v = b.get(da..da + n * 4).ok_or("the file is too short")?;
        crate::reti::in_mezzi(v, &mut o);
    }
    Ok(o)
}

fn rete() -> &'static Arc<Rete> {
    static RETE: OnceLock<Arc<Rete>> = OnceLock::new();
    RETE.get_or_init(|| {
        let rete = Rete::nuova("grana", vec![1, 3, LATO, LATO], || {
            file()
                .and_then(|f| std::fs::read(f).ok())
                .unwrap_or_default()
                .into()
        });
        // Qualcomm's libraries took over 6 GB to make it ready, in their simulator.
        Arc::new(rete.non_su_npu())
    })
}

/// Light as the eye sees it, where the network learnt; straight below zero, where noise goes too.
fn vista(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn luce(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// `i` on a side of `n`, mirrored past its edges.
fn specchio(i: isize, n: usize) -> usize {
    let giro = (2 * n) as isize;
    let j = i.rem_euclid(giro) as usize;
    if j < n { j } else { 2 * n - 1 - j }
}

/// How much of a tile's pixel `i` is used, on a side with `n` tiles of which this is number `t`.
fn peso(i: usize, t: usize, n: usize) -> f32 {
    let sale =
        |d: usize| ((d as f32 + 0.5 - BORDO as f32) / (COMUNE - 2 * BORDO) as f32).clamp(0.0, 1.0);
    let prima = if t == 0 { 1.0 } else { sale(i) };
    let dopo = if t + 1 == n { 1.0 } else { sale(LATO - 1 - i) };
    prima.min(dopo)
}

/// How many tiles a side of `n` pixels takes.
fn tasselli(n: usize) -> usize {
    n.saturating_sub(COMUNE).div_ceil(PASSO).max(1)
}

/// A part of a picture: left, top, width and height.
pub(crate) type Parte = (usize, usize, usize, usize);

/// `img` without its noise; only its `parte`, when there is one, the rest as it was. `scala`
/// brings its light to that of a picture to be looked at; `avanza` is told how many tiles are done
/// out of how many, and stops it by answering `false`: then there is no picture.
pub(crate) fn pulisci(
    img: &Rgb32f,
    parte: Option<Parte>,
    scala: f32,
    avanza: &dyn Fn(usize, usize) -> bool,
) -> Result<Option<Rgb32f>, String> {
    let (x0, y0, w, h) = parte.unwrap_or((0, 0, img.width, img.height));
    if w == 0 || h == 0 || x0 + w > img.width || y0 + h > img.height {
        return Err("no such part of the photo".into());
    }
    let mut o = img.clone();
    for y in y0..y0 + h {
        o.data[y * img.width + x0..][..w].fill([0.0; 3]);
    }
    let (nx, ny) = (tasselli(w), tasselli(h));
    let n = LATO * LATO;
    let mut dentro = vec![0f32; 3 * n];
    for t in 0..nx * ny {
        if !avanza(t, nx * ny) {
            return Ok(None);
        }
        let (tx, ty) = (t % nx, t / nx);
        // A part sees what is around it; the photo ends, and is mirrored.
        let dove = |x: usize, y: usize| {
            let x = specchio((x0 + tx * PASSO + x) as isize, img.width);
            let y = specchio((y0 + ty * PASSO + y) as isize, img.height);
            y * img.width + x
        };
        for y in 0..LATO {
            for x in 0..LATO {
                let p = img.data[dove(x, y)];
                for c in 0..3 {
                    dentro[c * n + y * LATO + x] = vista(p[c] * scala).clamp(-0.1, 1.0);
                }
            }
        }
        let fuori = rete()
            .esegui(&dentro, &|d| {
                rete()
                    .sul_processore(d)
                    .ok_or_else(|| "the network does not run here".to_owned())
            })?
            .pop()
            .filter(|v| v.len() == 3 * n)
            .ok_or("no answer")?;
        for y in 0..LATO.min(h - ty * PASSO) {
            let py = peso(y, ty, ny);
            for x in 0..LATO.min(w - tx * PASSO) {
                let p = py * peso(x, tx, nx);
                if p <= 0.0 {
                    continue;
                }
                let i = (y0 + ty * PASSO + y) * img.width + x0 + tx * PASSO + x;
                for c in 0..3 {
                    // Brighter than white the network does not see: as it was.
                    let oltre = (img.data[i][c] - 1.0 / scala).max(0.0);
                    o.data[i][c] += p * (luce(fuori[c * n + y * LATO + x]) / scala + oltre);
                }
            }
        }
    }
    let _ = avanza(nx * ny, nx * ny);
    Ok(Some(o))
}

/// What brings the light of a RAW's colours to that of a picture to be looked at.
pub(crate) fn scala(img: &Rgb32f) -> f32 {
    let mut v: Vec<f32> = img
        .data
        .iter()
        .step_by(61)
        .map(|p| p[0].max(p[1]).max(p[2]))
        .collect();
    if v.is_empty() {
        return 1.0;
    }
    let i = (v.len() - 1) * 99 / 100;
    let cima = *v.select_nth_unstable_by(i, f32::total_cmp).1;
    0.85 / cima.clamp(0.02, 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_tiles_make_one_picture() {
        for w in [1, 40, 256, 257, 464, 465, 1000] {
            let n = tasselli(w);
            assert!((n - 1) * PASSO + LATO >= w, "{w} pixels in {n} tiles");
            for x in 0..w {
                let somma: f32 = (0..n)
                    .filter(|t| (t * PASSO..t * PASSO + LATO).contains(&x))
                    .map(|t| peso(x - t * PASSO, t, n))
                    .sum();
                assert!((somma - 1.0).abs() < 1e-5, "{x} of {w}: {somma}");
            }
        }
        assert_eq!(
            [-1, 0, 4, 5, 9, 10].map(|i| specchio(i, 5)),
            [0, 0, 4, 4, 0, 0]
        );
        for v in [-0.01, 0.0, 0.002, 0.18, 1.0] {
            assert!((luce(vista(v)) - v).abs() < 1e-5);
        }
    }

    /// The network says the same on an accelerator.
    #[test]
    fn it_is_the_same_on_accelerators() {
        if let Some(d) = std::env::var_os("KROMA_RETI") {
            crate::reti::cartella(d.into());
        }
        if !pronta() || !crate::acceleratore::tests::pronto() {
            return;
        }
        let n = LATO * LATO;
        let dati: Vec<f32> = (0..3 * n)
            .map(|i| {
                let (x, y) = ((i % LATO) as f32, (i % n / LATO) as f32);
                let grana = (i * 7919 % 1013) as f32 / 1013.0 - 0.5;
                (0.5 + 0.3 * (x / 17.0).sin() * (y / 23.0).cos() + 0.15 * grana).clamp(0.0, 1.0)
            })
            .collect();
        let giusta = rete().sul_processore(&dati).expect("runs");
        crate::acceleratore::tests::come_le_altre(rete(), &dati, &giusta);
    }

    #[test]
    fn a_grainy_picture_comes_out_near_the_clean_one() {
        let dir = std::env::var_os("KROMA_RETI");
        if let Some(d) = dir {
            crate::reti::cartella(d.into());
        }
        if !pronta() || !crate::acceleratore::tests::pronto() {
            return;
        }
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let f = crate::carica(&p, usize::MAX).expect("opens");
        let (w, h) = (330, 270);
        let mut vera = Rgb32f::new(w, h);
        for i in 0..w * h {
            vera.data[i] = f.sorgente.data[(i / w + 20) * f.sorgente.width + i % w + 120];
        }
        let mut stato = 7u64;
        let mut caso = || {
            stato = stato
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (stato >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut sgranata = vera.clone();
        for p in &mut sgranata.data {
            for v in p {
                let n: f32 = (0..12).map(|_| caso()).sum::<f32>() - 6.0;
                *v = luce(vista(*v) + n * 0.08);
            }
        }
        // Brighter than white, in an HDR photo.
        sgranata.data[0] = [3.0; 3];
        let t = std::time::Instant::now();
        let o = pulisci(&sgranata, None, 1.0, &|_, _| true)
            .expect("runs")
            .expect("not stopped");
        eprintln!(
            "MIS {} tiles in {:?}",
            tasselli(w) * tasselli(h),
            t.elapsed()
        );
        let lontana = |a: &Rgb32f| {
            let s: f32 = a.data[1..]
                .iter()
                .zip(&vera.data[1..])
                .flat_map(|(a, b)| (0..3).map(move |c| (vista(a[c]) - vista(b[c])).powi(2)))
                .sum();
            (s / (3 * w * h) as f32).sqrt()
        };
        eprintln!("MIS from {} to {}", lontana(&sgranata), lontana(&o));
        assert!(lontana(&o) < lontana(&sgranata) * 0.45);
        assert!(o.data[0][1] > 2.0, "{:?}", o.data[0]);
        // A part alone is cleaned, the rest does not move.
        let parte = (100, 60, 150, 120);
        let q = pulisci(&sgranata, Some(parte), 1.0, &|_, _| true)
            .expect("runs")
            .expect("not stopped");
        assert_eq!(q.data[5], sgranata.data[5]);
        let i = 120 * w + 170;
        assert!((q.data[i][1] - o.data[i][1]).abs() < 0.03);
        assert!(
            pulisci(&sgranata, None, 1.0, &|t, _| t < 1)
                .expect("runs")
                .is_none()
        );
    }
}
