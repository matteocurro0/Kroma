//! Photos of one scene laid one on another: the sharpest of each part (focus stacking), their
//! mean (less noise, a longer exposure), what stays still (people walking by go away), or the
//! brightest (star and light trails). One photo at a time is in memory.

use lightcraft_geom::Homography;
use lightcraft_merge::align::{align_pair, warp, work_image};
use lightcraft_merge::features::{Features, detect};
use lightcraft_merge::{DngSamples, Frame, FrameColor, load_frame, write_linear_dng};
use lightcraft_raster::{Plane, Rgb32f};
use rayon::prelude::*;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// What is kept of the photos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pila {
    /// The sharpest of each part.
    Fuoco,
    /// Their mean.
    Media,
    /// What most of them have.
    Fermo,
    /// The brightest.
    Scie,
}

/// Long edge of the pictures the photos are aligned on.
const LAVORO: usize = 1600;
/// Phones have less memory: their stacks come out at most this long.
const LATO_MAX: Option<usize> = if cfg!(target_os = "android") {
    Some(4200)
} else {
    None
};

/// One photo of `foto`, as a DNG. `avanza` hears how far along it is and stops the work by
/// answering `false`.
pub fn impila(
    foto: &[PathBuf],
    come: Pila,
    avanza: &(impl Fn(f32) -> bool + Sync),
) -> Result<Vec<u8>, String> {
    let primo = foto.first().ok_or("no photos")?;
    let mut base = leggi(primo)?;
    let (w, h) = (base.image.width, base.image.height);
    let guida = work_image(&base.image, luce_di(&base), LAVORO);
    let segni = detect(&guida.0, 2500);
    let mut mucchio = Mucchio::nuovo(come, w, h)?;
    let n = foto.len();
    mucchio.metti(&base.image, None)?;
    for (i, p) in foto.iter().enumerate().skip(1) {
        if !avanza(0.9 * i as f32 / n as f32) {
            return Err("stopped".into());
        }
        let f = leggi(p)?;
        if (f.image.width, f.image.height) != (w, h) {
            return Err(format!("{} has another size", p.display()));
        }
        let (img, dentro) = allinea(&base, &segni, f, come);
        mucchio.metti(&img, Some(&dentro))?;
    }
    if !avanza(0.9) {
        return Err("stopped".into());
    }
    base.image = Rgb32f::filled(1, 1, [0.0; 3]);
    let img = mucchio.finisci()?;
    let colore = if base.raw { colore(foto) } else { None }.unwrap_or_else(|| {
        let mut c = base.color;
        if let Some(m) = base.wb_multipliers {
            c.set_as_shot_multipliers(m);
        }
        c
    });
    let mut meta = base.metadata;
    meta.software = Some("Kroma".into());
    write_linear_dng(
        &img,
        &colore,
        lightcraft_geom::Orientation::Normal,
        &meta,
        base.baseline_exposure,
        DngSamples::Half,
        &[],
    )
    .map_err(|e| e.to_string())
}

fn leggi(p: &Path) -> Result<Frame, String> {
    let bytes = crate::copie::byte(p).map_err(|e| format!("{}: {e}", p.display()))?;
    load_frame(&bytes, LATO_MAX, true).map_err(|e| format!("{}: {e}", p.display()))
}

/// The colour tags of the photos: many cameras' files have none, and LightCraft works them out
/// only for its own merges. A small one of these photos has them.
fn colore(foto: &[PathBuf]) -> Option<FrameColor> {
    use lightcraft_engine::merge::{MergeFinish, MergeJob, MergeKind};
    let hdr = lightcraft_merge::HdrOptions {
        align: false,
        deghost: lightcraft_merge::Deghost::None,
    };
    let lavoro = MergeJob {
        kind: MergeKind::Hdr { hdr },
        finish: MergeFinish::default(),
        sources: foto
            .iter()
            .take(2)
            .zip(1..)
            .map(|(p, i)| {
                (
                    lightcraft_engine::catalog::PhotoId(i),
                    p.to_string_lossy().into_owned(),
                )
            })
            .collect(),
        preview: Some(256),
        read: std::sync::Arc::new(|p| crate::copie::byte(p.as_ref()).map_err(|e| e.to_string())),
    };
    let fatto = lavoro.run(&|_, _| true).ok()?;
    let raw = lightcraft_raw::decode(&fatto.dng).ok()?;
    Some(FrameColor::Camera(Box::new(raw.color)))
}

/// What brings a photo's middle grey to where features are easy to see.
fn luce_di(f: &Frame) -> f32 {
    0.18 / lightcraft_merge::align::median_luma(&f.image, f.clip)
}

/// `f` as the first photo sees it, as bright as it, and where it reaches.
fn allinea(base: &Frame, segni: &Features, mut f: Frame, come: Pila) -> (Rgb32f, Vec<bool>) {
    // Trails are taken from a tripod, and what moves in them must not drag the photo along.
    let h = if come == Pila::Scie {
        Homography::IDENTITY
    } else {
        let (piccola, scala) = work_image(&f.image, luce_di(&f), LAVORO);
        let suoi = detect(&piccola, 2500);
        align_pair(segni, &suoi, scala, base.image.width, base.image.height, 7).h
    };
    let ev = match (base.exposure, f.exposure) {
        (Some(a), Some(b)) if come != Pila::Scie => 2.0_f64.powf(a - b) as f32,
        _ => 1.0,
    };
    if (ev - 1.0).abs() > 0.01 {
        f.image
            .data
            .par_iter_mut()
            .for_each(|p| *p = p.map(|v| v * ev));
    }
    let (mut img, dentro) = warp(&f.image, &h);
    // Out of its reach the first photo stands in, so nothing dark comes in from there.
    img.data
        .par_iter_mut()
        .zip(&dentro)
        .zip(&base.image.data)
        .for_each(|((p, d), b)| {
            if !d {
                *p = *b;
            }
        });
    (img, dentro)
}

fn luma(p: [f32; 3]) -> f32 {
    0.25 * p[0] + 0.5 * p[1] + 0.25 * p[2]
}

enum Mucchio {
    /// The levels of the pyramid, finest first: how strongly each photo speaks there, and what
    /// it says times that; the last one is the plain mean.
    Fuoco {
        livelli: Vec<(Rgb32f, Plane)>,
        base: Rgb32f,
        n: f32,
    },
    Media(Rgb32f, Plane),
    Scie(Rgb32f),
    /// Each photo on the disk, in half floats: the middle one is looked for a few rows at a time.
    Fermo {
        file: std::fs::File,
        dove: PathBuf,
        w: usize,
        h: usize,
        n: usize,
    },
}

impl Drop for Mucchio {
    fn drop(&mut self) {
        if let Self::Fermo { dove, .. } = self {
            let _ = std::fs::remove_file(dove);
        }
    }
}

impl Mucchio {
    fn nuovo(come: Pila, w: usize, h: usize) -> Result<Self, String> {
        let nero = |w, h| Rgb32f::filled(w, h, [0.0; 3]);
        Ok(match come {
            Pila::Fuoco => {
                let mut livelli = Vec::new();
                let (mut x, mut y) = (w, h);
                while x.min(y) > 24 && livelli.len() < 8 {
                    livelli.push((nero(x, y), Plane::filled(x, y, 0.0)));
                    (x, y) = (x.div_ceil(2), y.div_ceil(2));
                }
                Self::Fuoco {
                    livelli,
                    base: nero(x, y),
                    n: 0.0,
                }
            }
            Pila::Media => Self::Media(nero(w, h), Plane::filled(w, h, 0.0)),
            Pila::Scie => Self::Scie(nero(w, h)),
            Pila::Fermo => {
                static NUMERO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let k = NUMERO.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dove =
                    std::env::temp_dir().join(format!("kroma-pila-{}-{k}", std::process::id()));
                let file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(&dove)
                    .map_err(|e| e.to_string())?;
                Self::Fermo {
                    file,
                    dove,
                    w,
                    h,
                    n: 0,
                }
            }
        })
    }

    /// One more photo. Where it does not reach (`dentro`) it counts for nothing.
    fn metti(&mut self, img: &Rgb32f, dentro: Option<&[bool]>) -> Result<(), String> {
        let vale = |i: usize| dentro.is_none_or(|d| d[i]);
        match self {
            Self::Media(somma, peso) => {
                somma
                    .data
                    .par_iter_mut()
                    .zip(&mut peso.data)
                    .enumerate()
                    .for_each(|(i, (s, n))| {
                        if vale(i) {
                            for c in 0..3 {
                                s[c] += img.data[i][c];
                            }
                            *n += 1.0;
                        }
                    });
            }
            Self::Scie(m) => m.data.par_iter_mut().enumerate().for_each(|(i, p)| {
                if vale(i) && luma(img.data[i]) > luma(*p) {
                    *p = img.data[i];
                }
            }),
            Self::Fermo { file, n, .. } => {
                let mut riga = Vec::with_capacity(img.width * 6);
                let mut o = std::io::BufWriter::with_capacity(1 << 20, &mut *file);
                for r in img.data.chunks(img.width) {
                    riga.clear();
                    for p in r {
                        for &v in p {
                            let m = lightcraft_denoise_core::product::to_f16(v);
                            riga.extend(m.to_le_bytes());
                        }
                    }
                    o.write_all(&riga).map_err(|e| e.to_string())?;
                }
                o.flush().map_err(|e| e.to_string())?;
                drop(o);
                *n += 1;
            }
            Self::Fuoco { livelli, base, n } => {
                let mut ora = img.clone();
                let mut dentro: Option<Vec<bool>> = dentro.map(<[bool]>::to_vec);
                for (somma, peso) in livelli.iter_mut() {
                    let meta = dimezza(&ora);
                    let gonfia = raddoppia(&meta, ora.width, ora.height);
                    let w = ora.width;
                    ora.data
                        .par_iter_mut()
                        .zip(&gonfia.data)
                        .for_each(|(a, b)| {
                            for c in 0..3 {
                                a[c] -= b[c];
                            }
                        });
                    let forza = forza(&ora);
                    somma
                        .data
                        .par_iter_mut()
                        .zip(&mut peso.data)
                        .enumerate()
                        .for_each(|(i, (s, n))| {
                            if dentro.as_ref().is_some_and(|d| !d[i]) {
                                return;
                            }
                            let f = forza.data[i];
                            for c in 0..3 {
                                s[c] += ora.data[i][c] * f;
                            }
                            *n += f;
                        });
                    dentro = dentro.map(|d| {
                        let (a, b) = (meta.width, meta.height);
                        (0..a * b)
                            .map(|i| {
                                d[(i / a * 2).min(d.len() / w - 1) * w + (i % a * 2).min(w - 1)]
                            })
                            .collect()
                    });
                    ora = meta;
                }
                // The broad light is the same in all of them.
                for (s, p) in base.data.iter_mut().zip(&ora.data) {
                    for c in 0..3 {
                        s[c] += p[c];
                    }
                }
                *n += 1.0;
            }
        }
        Ok(())
    }

    fn finisci(mut self) -> Result<Rgb32f, String> {
        match &mut self {
            Self::Media(somma, peso) => {
                somma
                    .data
                    .par_iter_mut()
                    .zip(&peso.data)
                    .for_each(|(s, n)| *s = s.map(|v| v / n.max(1.0)));
                Ok(std::mem::replace(somma, Rgb32f::filled(1, 1, [0.0; 3])))
            }
            Self::Scie(m) => Ok(std::mem::replace(m, Rgb32f::filled(1, 1, [0.0; 3]))),
            Self::Fermo { file, w, h, n, .. } => mediana(file, *w, *h, *n),
            Self::Fuoco { livelli, base, n } => {
                let mut ora = std::mem::replace(base, Rgb32f::filled(1, 1, [0.0; 3]));
                for p in &mut ora.data {
                    *p = p.map(|v| v / n.max(1.0));
                }
                for (somma, peso) in livelli.iter_mut().rev() {
                    let mut g = raddoppia(&ora, somma.width, somma.height);
                    g.data
                        .par_iter_mut()
                        .zip(&somma.data)
                        .zip(&peso.data)
                        .for_each(|((g, s), n)| {
                            for c in 0..3 {
                                g[c] += s[c] / n.max(f32::MIN_POSITIVE);
                            }
                        });
                    ora = g;
                }
                ora.data
                    .par_iter_mut()
                    .for_each(|p| *p = p.map(|v| v.max(0.0)));
                Ok(ora)
            }
        }
    }
}

/// Half the size: each pixel the mean of a tent around it.
fn dimezza(i: &Rgb32f) -> Rgb32f {
    let (w, h) = (i.width.div_ceil(2), i.height.div_ceil(2));
    const K: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];
    // Across, then down.
    let mut a = Rgb32f::filled(w, i.height, [0.0; 3]);
    a.data.par_chunks_mut(w).enumerate().for_each(|(y, r)| {
        let da = &i.data[y * i.width..][..i.width];
        for (x, p) in r.iter_mut().enumerate() {
            for (k, m) in K.iter().enumerate() {
                let q = da[(2 * x + k).saturating_sub(2).min(i.width - 1)];
                for c in 0..3 {
                    p[c] += m * q[c];
                }
            }
        }
    });
    let mut b = Rgb32f::filled(w, h, [0.0; 3]);
    b.data.par_chunks_mut(w).enumerate().for_each(|(y, r)| {
        for (k, m) in K.iter().enumerate() {
            let da = (2 * y + k).saturating_sub(2).min(i.height - 1);
            for (p, q) in r.iter_mut().zip(&a.data[da * w..][..w]) {
                for c in 0..3 {
                    p[c] += m * q[c];
                }
            }
        }
    });
    b
}

/// Twice the size, `w` by `h`.
fn raddoppia(i: &Rgb32f, w: usize, h: usize) -> Rgb32f {
    let mut o = Rgb32f::filled(w, h, [0.0; 3]);
    o.data.par_chunks_mut(w).enumerate().for_each(|(y, r)| {
        let (y0, y1) = (y / 2, y.div_ceil(2).min(i.height - 1));
        for (x, p) in r.iter_mut().enumerate() {
            let (x0, x1) = (x / 2, x.div_ceil(2).min(i.width - 1));
            let v = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| i.data[y * i.width + x]);
            for c in 0..3 {
                p[c] = 0.25 * (v[0][c] + v[1][c] + v[2][c] + v[3][c]);
            }
        }
    });
    o
}

/// How sharp the detail is around each pixel, to a power that lets the sharpest photo win; where
/// all are as soft, they weigh the same and their noise is averaged out.
fn forza(d: &Rgb32f) -> Plane {
    let (w, h) = (d.width, d.height);
    let e: Vec<f32> = d.data.par_iter().map(|p| luma(p.map(f32::abs))).collect();
    let r = 2_isize;
    let media = |v: &[f32], passo: usize, n: usize, i: usize, k: usize| {
        let mut s = 0.0;
        for q in -r..=r {
            let j = (k as isize + q).clamp(0, n as isize - 1) as usize;
            s += v[i + j * passo];
        }
        s / (2 * r + 1) as f32
    };
    let mut a = vec![0.0; w * h];
    a.par_chunks_mut(w).enumerate().for_each(|(y, riga)| {
        for (x, p) in riga.iter_mut().enumerate() {
            *p = media(&e, 1, w, y * w, x);
        }
    });
    let mut o = Plane::filled(w, h, 0.0);
    o.data.par_chunks_mut(w).enumerate().for_each(|(y, riga)| {
        for (x, p) in riga.iter_mut().enumerate() {
            let f = (media(&a, w, h, x, y) * 400.0 + 0.02).min(1e3);
            *p = (f * f * f) * (f * f);
        }
    });
    o
}

/// The middle value of the `n` photos of `file`, a few rows at a time.
fn mediana(file: &mut std::fs::File, w: usize, h: usize, n: usize) -> Result<Rgb32f, String> {
    const RIGHE: usize = 64;
    let mut o = Rgb32f::filled(w, h, [0.0; 3]);
    let foto = (w * h * 6) as u64;
    for (k, fascia) in o.data.chunks_mut(w * RIGHE).enumerate() {
        let lunga = fascia.len() * 6;
        let mut v = vec![0_u8; lunga * n];
        for (i, b) in v.chunks_mut(lunga).enumerate() {
            let da = i as u64 * foto + (k * RIGHE * w * 6) as u64;
            file.seek(SeekFrom::Start(da)).map_err(|e| e.to_string())?;
            file.read_exact(b).map_err(|e| e.to_string())?;
        }
        fascia.par_iter_mut().enumerate().for_each(|(x, p)| {
            let mut t = Vec::with_capacity(n);
            for (c, q) in p.iter_mut().enumerate() {
                t.clear();
                t.extend((0..n).map(|i| {
                    let a = i * lunga + x * 6 + c * 2;
                    lightcraft_denoise_core::product::from_f16(u16::from_le_bytes([v[a], v[a + 1]]))
                }));
                t.sort_by(f32::total_cmp);
                *q = if n % 2 == 1 {
                    t[n / 2]
                } else {
                    0.5 * (t[n / 2 - 1] + t[n / 2])
                };
            }
        });
    }
    Ok(o)
}

#[cfg(test)]
mod prove {
    use super::*;

    const W: usize = 420;
    const H: usize = 300;

    fn caso(k: u32) -> f32 {
        let k = k.wrapping_mul(2_654_435_761) ^ (k >> 13);
        (k.wrapping_mul(1_597_334_677) >> 16) as f32 / 65535.0
    }

    /// Patches of many sizes: something to align on and to be out of focus.
    fn scena(x: f32, y: f32) -> f32 {
        let q = |l: f32, s: u32| {
            caso(((x / l).floor() as i32 * 7919 + (y / l).floor() as i32 * 104_729) as u32 ^ s)
        };
        0.1 + 0.3 * q(23.0, 1) + 0.3 * q(9.0, 2) + 0.2 * q(4.0, 3)
    }

    fn salva(dove: &Path, f: impl Fn(usize, usize) -> f32) {
        let mut px = Vec::with_capacity(W * H * 6);
        for y in 0..H {
            for x in 0..W {
                let v = (f(x, y).clamp(0.0, 1.0).powf(1.0 / 2.2) * 65535.0) as u16;
                px.extend([v; 3].map(u16::to_be_bytes).concat());
            }
        }
        let f = std::fs::File::create(dove).expect("file");
        let mut e = png::Encoder::new(f, W as u32, H as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Sixteen);
        e.write_header()
            .and_then(|mut w| w.write_image_data(&px))
            .expect("png");
    }

    fn sfocata(x: usize, y: usize, r: i32) -> f32 {
        let (mut s, mut n) = (0.0, 0.0);
        for j in -r..=r {
            for i in -r..=r {
                s += scena(x as f32 + i as f32, y as f32 + j as f32);
                n += 1.0;
            }
        }
        s / n
    }

    fn verde(dng: &[u8], dove: impl Fn(usize, usize) -> bool) -> Vec<f32> {
        let f = crate::carica_byte(Path::new("x.dng"), dng, usize::MAX).expect("opens");
        assert_eq!((f.sorgente.width, f.sorgente.height), (W, H));
        // On the photo's own scale: a merge may be dimmed to fit under its white.
        let v: Vec<f32> = f.sorgente.data.iter().map(|p| p[1]).collect();
        let (mut vera, mut sua) = (0.0, 0.0);
        for (i, x) in v.iter().enumerate().filter(|(i, _)| dove(i % W, i / W)) {
            vera += scena((i % W) as f32, (i / W) as f32);
            sua += x;
        }
        let k = vera / sua;
        v.iter().map(|x| x * k).collect()
    }

    fn scarto(v: &[f32], dove: impl Fn(usize, usize) -> bool) -> f32 {
        let (mut s, mut n) = (0.0, 0.0);
        for y in 8..H - 8 {
            for x in 8..W - 8 {
                if dove(x, y) {
                    s += (v[y * W + x] - scena(x as f32, y as f32)).abs();
                    n += 1.0;
                }
            }
        }
        s / n
    }

    #[test]
    fn stacks_keep_what_they_say() {
        let d = std::env::temp_dir().join(format!("kroma-impila-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("folder");
        let va = |_: f32| true;

        // Sharp on the left in one, on the right in the other.
        let foto = [d.join("f0.png"), d.join("f1.png")];
        salva(&foto[0], |x, y| {
            if x < W / 2 {
                scena(x as f32, y as f32)
            } else {
                sfocata(x, y, 4)
            }
        });
        salva(&foto[1], |x, y| {
            if x < W / 2 {
                sfocata(x, y, 4)
            } else {
                scena(x as f32, y as f32)
            }
        });
        let v = verde(
            &impila(&foto, Pila::Fuoco, &va).expect("stacked"),
            |_, _| true,
        );
        let (sx, dx) = (
            scarto(&v, |x, _| x < W / 2 - 8),
            scarto(&v, |x, _| x > W / 2 + 8),
        );
        let molle: Vec<f32> = (0..W * H).map(|i| sfocata(i % W, i / W, 4)).collect();
        let prima = scarto(&molle, |_, _| true);
        eprintln!("MIS focus: left {sx}, right {dx}, out of focus {prima}");
        assert!(sx < prima * 0.25 && dx < prima * 0.25);

        // Noise, and someone walking by.
        let rumore =
            |k: usize, x: usize, y: usize| 0.12 * (caso((k * W * H + y * W + x) as u32) - 0.5);
        let foto: Vec<PathBuf> = (0..5).map(|k| d.join(format!("n{k}.png"))).collect();
        for (k, p) in foto.iter().enumerate() {
            salva(p, |x, y| {
                if x / 60 == k + 1 && y > 100 && y < 220 {
                    return 0.95;
                }
                scena(x as f32, y as f32) + rumore(k, x, y)
            });
        }
        let lontano = |x: usize, y: usize| !(60..=360).contains(&x) || !(90..=230).contains(&y);
        let v = verde(&impila(&foto, Pila::Media, &va).expect("stacked"), lontano);
        let media = scarto(&v, lontano);
        assert!(media < 0.03 * 0.62, "{media}");
        let v = verde(&impila(&foto, Pila::Fermo, &va).expect("stacked"), lontano);
        let fermo = scarto(&v, |x, y| !lontano(x, y));
        assert!(fermo < 0.03, "still there: {fermo}");
        let r = crate::carica_byte(
            Path::new("x.dng"),
            &impila(&foto, Pila::Scie, &va).expect("stacked"),
            usize::MAX,
        )
        .expect("opens");
        let riga = &r.sorgente.data[160 * W..][..W];
        let cima = r.sorgente.data.iter().map(|p| p[1]).fold(0.0, f32::max);
        assert!((70..350).all(|x| riga[x][1] > cima * 0.9), "a trail");

        // Stopped, nothing comes out and nothing is left behind.
        assert!(impila(&foto, Pila::Fermo, &|_: f32| false).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
