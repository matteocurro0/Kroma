//! Several photos into one: brackets of exposures into an HDR photo, a turn of the camera into a
//! panorama, or both. The result is a DNG beside the first photo, still to be developed.

use crate::{esporta, sidecar};
use lightcraft_engine::catalog::PhotoId;
use lightcraft_engine::merge::{MergeFinish, MergeJob, MergeKind};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the photos make together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Unione {
    /// The same scene at several exposures.
    Hdr,
    /// A wider scene than one photo holds; every position may be a bracket.
    Panorama,
    /// The same scene, laid one on another.
    Pila(crate::impila::Pila),
}

/// How bright a photo was taken, in stops.
fn esposizione(foto: &Path) -> Option<f64> {
    let m = esporta::meta_di(foto);
    let (t, n) = (m.exposure_time?, m.f_number?);
    let iso = f64::from(m.iso?);
    (t > 0.0 && n > 0.0 && iso > 0.0).then(|| (t * iso / 100.0 / (n * n)).log2())
}

/// How many photos each position of a panorama has: 1, or the length of its brackets.
fn a_gruppi(ev: &[f64]) -> usize {
    let n = ev.len();
    (2..=n / 2)
        .find(|&b| {
            n.is_multiple_of(b)
                && ev
                    .iter()
                    .zip(ev.iter().cycle().skip(b))
                    .take(n - b)
                    .all(|(a, c)| (a - c).abs() < 0.2)
                && ev[1..b].iter().any(|e| (e - ev[0]).abs() > 0.5)
        })
        .unwrap_or(1)
}

/// Writes a merged photo beside `primo`, under a name nothing has yet.
fn salva(primo: &Path, coda: &str, dng: &[u8]) -> Result<PathBuf, String> {
    let cartella = primo.parent().unwrap_or(Path::new("."));
    let nome = format!(
        "{}-{coda}",
        primo.file_stem().unwrap_or_default().to_string_lossy()
    );
    let dest = esporta::nome_libero(cartella, &nome, "dng");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
        .map_err(|e| e.to_string())?;
    if let Err(e) = f.write_all(dng).and_then(|()| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&dest);
        return Err(e.to_string());
    }
    Ok(dest)
}

/// Makes one photo of `foto` and gives its file. `avanza` hears how far along it is and stops
/// the work by answering `false`. The photos themselves are only read.
pub fn unisci(
    foto: &[PathBuf],
    tipo: Unione,
    avanza: impl Fn(f32) -> bool + Sync,
) -> Result<PathBuf, String> {
    let primo = foto.first().ok_or("no photos")?;
    if let Unione::Pila(come) = tipo {
        use crate::impila::Pila;
        let coda = match come {
            Pila::Fuoco => "Focus",
            Pila::Media => "Mean",
            Pila::Fermo => "Still",
            Pila::Scie => "Trails",
        };
        return salva(primo, coda, &crate::impila::impila(foto, come, &avanza)?);
    }
    let hdr = lightcraft_merge::HdrOptions {
        align: true,
        deghost: lightcraft_merge::Deghost::Medium,
    };
    let pano = lightcraft_merge::PanoOptions {
        auto_crop: true,
        ..Default::default()
    };
    let gruppi = match tipo {
        Unione::Hdr | Unione::Pila(_) => 1,
        Unione::Panorama => foto
            .iter()
            .map(|p| esposizione(p))
            .collect::<Option<Vec<_>>>()
            .map_or(1, |ev| a_gruppi(&ev)),
    };
    let (kind, coda) = match tipo {
        Unione::Hdr | Unione::Pila(_) => (MergeKind::Hdr { hdr }, "HDR"),
        Unione::Panorama if gruppi > 1 => (
            MergeKind::HdrPanorama {
                hdr,
                pano,
                bracket: gruppi,
            },
            "HDR-Panorama",
        ),
        Unione::Panorama => (MergeKind::Panorama { pano }, "Panorama"),
    };
    let lavoro = MergeJob {
        kind,
        finish: MergeFinish::default(),
        sources: foto
            .iter()
            .zip(1..)
            .map(|(p, i)| (PhotoId(i), p.to_string_lossy().into_owned()))
            .collect(),
        preview: None,
        read: Arc::new(|p| crate::copie::byte(p.as_ref()).map_err(|e| e.to_string())),
    };
    let fatto = lavoro.run(&|quota, _| avanza(quota))?;

    let dest = salva(primo, coda, &fatto.dng)?;
    // The empty edges of a panorama start cropped away: they are still there, under the crop.
    if let Some([x, y, w, h]) = fatto.crop
        && let Ok(aperta) = crate::carica_byte(&dest, &fatto.dng, 256)
    {
        let mut s = aperta.impostazioni_iniziali();
        s.crop.geometry.rect = lightcraft_geom::Rect::from_xywh(x, y, w, h);
        let _ = sidecar::scrivi(&sidecar::percorso(&dest), &sidecar::Sidecar::nuovo(s));
    }
    Ok(dest)
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn brackets_are_told_from_a_plain_panorama() {
        assert_eq!(a_gruppi(&[0.0, 0.0, 0.05, 0.0]), 1);
        assert_eq!(a_gruppi(&[0.0, 2.0, -2.0, 0.0, 2.0, -2.0]), 3);
        assert_eq!(a_gruppi(&[0.0, 2.0, 0.1, 2.05]), 2);
        assert_eq!(a_gruppi(&[0.0, 2.0, 0.0]), 1);
        assert_eq!(a_gruppi(&[0.0]), 1);
    }

    fn cartella(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kroma-unioni-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("folder");
        d
    }

    /// A scene with something to align on, far brighter on the right.
    fn scena(x: f32, y: f32) -> f32 {
        let (i, j) = ((x / 9.0).floor() as i32, (y / 9.0).floor() as i32);
        let caso = ((i * 7919 + j * 104_729) as u32).wrapping_mul(2_654_435_761) >> 24;
        (0.02 + caso as f32 / 255.0 * 0.12) * if x > 260.0 { 14.0 } else { 1.0 }
    }

    fn scatto(dove: &Path, spostata: f32, luce: f32) {
        let (w, h) = (400u32, 300u32);
        let mut px = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = (scena(x as f32 + spostata, y as f32) * luce).clamp(0.0, 1.0);
                let v = (v.powf(1.0 / 2.2) * 65535.0) as u16;
                px.extend([v; 3].map(u16::to_be_bytes).concat());
            }
        }
        let f = std::fs::File::create(dove).expect("file");
        let mut e = png::Encoder::new(f, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Sixteen);
        e.write_header()
            .and_then(|mut w| w.write_image_data(&px))
            .expect("png");
    }

    #[test]
    fn three_exposures_make_one_photo_with_all_the_light() {
        let d = cartella("hdr");
        let foto: Vec<PathBuf> = [(0, 1.0), (1, 0.25), (2, 4.0)]
            .map(|(i, l)| {
                let p = d.join(format!("a{i}.png"));
                scatto(&p, 0.0, l);
                p
            })
            .into();
        let r = unisci(&foto, Unione::Hdr, |_| true).expect("merged");
        assert_eq!(r, d.join("a0-HDR.dng"));
        let f = crate::carica(&r, 400).expect("opens");
        let massimo = f.sorgente.data.iter().map(|p| p[1]).fold(0.0, f32::max);
        let minimo = f.sorgente.data.iter().map(|p| p[1]).fold(9.0, f32::min);
        // The lights the first photo had lost are there, far above its darks.
        assert!(massimo / minimo.max(1e-4) > 25.0, "{minimo} {massimo}");
        // A second one takes another name.
        let r2 = unisci(&foto, Unione::Hdr, |_| true).expect("merged again");
        assert_eq!(r2, d.join("a0-HDR-2.dng"));
        // Stopped, it leaves nothing.
        assert!(unisci(&foto, Unione::Hdr, |_| false).is_err());
        assert!(!d.join("a0-HDR-3.dng").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn photos_side_by_side_make_a_panorama() {
        let d = cartella("pano");
        let foto: Vec<PathBuf> = (0..3)
            .map(|i| {
                let p = d.join(format!("p{i}.png"));
                // Dark enough to have detail everywhere.
                scatto(&p, i as f32 * 150.0 - 400.0, 6.0);
                p
            })
            .collect();
        let r = unisci(&foto, Unione::Panorama, |_| true).expect("stitched");
        let f = crate::carica(&r, 2000).expect("opens");
        assert!(
            f.sorgente.width > f.sorgente.height * 17 / 10,
            "{}x{}",
            f.sorgente.width,
            f.sorgente.height
        );
        let _ = std::fs::remove_dir_all(d);
    }
}
