//! Every control the panel shows must visibly change the photo. For each one: set its
//! prerequisites (a radius means nothing with no sharpening), move it, and measure how much the
//! picture changes. Detail controls are measured on a 100% crop, the others on a preview.
//! Needs `KROMA_RAW_SAMPLES` (skipped when unset).

use kroma_motore::{Foto, Risultato, StageCache, carica, imposta, imposta_opzione};

/// A control to test: its id, the value to move it to, and the controls it needs set first.
type Prova = (&'static str, f64, &'static [(&'static str, f64)]);

const CONTROLLI: &[Prova] = &[
    ("light.exposure", 1.0, &[]),
    ("light.contrast", 60.0, &[]),
    ("light.highlights", -80.0, &[]),
    ("light.shadows", 80.0, &[]),
    ("light.whites", 60.0, &[]),
    ("light.blacks", -60.0, &[]),
    ("wb.temp", 3500.0, &[]),
    ("wb.tint", 40.0, &[]),
    ("effects.texture", 80.0, &[]),
    ("effects.clarity", 80.0, &[]),
    ("effects.dehaze", 60.0, &[]),
    ("color.vibrance", 80.0, &[]),
    ("color.saturation", 60.0, &[]),
    ("curve.highlights", 60.0, &[]),
    ("curve.lights", 60.0, &[]),
    ("curve.darks", -60.0, &[]),
    ("curve.shadows", -60.0, &[]),
    ("mixer.red.hue", 80.0, &[]),
    ("mixer.orange.hue", 80.0, &[]),
    ("mixer.yellow.hue", 80.0, &[]),
    ("mixer.green.hue", 80.0, &[]),
    ("mixer.aqua.hue", 80.0, &[]),
    ("mixer.blue.hue", 80.0, &[]),
    ("mixer.purple.hue", 80.0, &[]),
    ("mixer.magenta.hue", 80.0, &[]),
    ("mixer.red.sat", -80.0, &[]),
    ("mixer.orange.sat", -80.0, &[]),
    ("mixer.yellow.sat", -80.0, &[]),
    ("mixer.green.sat", -80.0, &[]),
    ("mixer.aqua.sat", -80.0, &[]),
    ("mixer.blue.sat", -80.0, &[]),
    ("mixer.purple.sat", -80.0, &[]),
    ("mixer.magenta.sat", -80.0, &[]),
    ("mixer.red.lum", -80.0, &[]),
    ("mixer.orange.lum", -80.0, &[]),
    ("mixer.yellow.lum", -80.0, &[]),
    ("mixer.green.lum", -80.0, &[]),
    ("mixer.aqua.lum", -80.0, &[]),
    ("mixer.blue.lum", -80.0, &[]),
    ("mixer.purple.lum", -80.0, &[]),
    ("mixer.magenta.lum", -80.0, &[]),
    ("detail.sharpenAmount", 120.0, &[]),
    (
        "detail.sharpenRadius",
        2.5,
        &[("detail.sharpenAmount", 100.0)],
    ),
    (
        "detail.sharpenDetail",
        90.0,
        &[("detail.sharpenAmount", 100.0)],
    ),
    (
        "detail.sharpenMasking",
        80.0,
        &[("detail.sharpenAmount", 100.0)],
    ),
    ("detail.nrLuminance", 80.0, &[]),
    ("detail.nrDetail", 10.0, &[("detail.nrLuminance", 60.0)]),
    ("detail.nrContrast", 90.0, &[("detail.nrLuminance", 60.0)]),
    ("detail.nrColor", 100.0, &[]),
    ("detail.nrColorDetail", 90.0, &[("detail.nrColor", 60.0)]),
    (
        "detail.nrColorSmoothness",
        90.0,
        &[("detail.nrColor", 60.0)],
    ),
    ("optics.distortion", 40.0, &[]),
    ("optics.vignetting", 80.0, &[]),
    (
        "optics.vignettingMidpoint",
        10.0,
        &[("optics.vignetting", 80.0)],
    ),
    ("vignette.amount", -60.0, &[]),
    ("vignette.midpoint", 10.0, &[("vignette.amount", -60.0)]),
    ("vignette.roundness", 80.0, &[("vignette.amount", -60.0)]),
    ("vignette.feather", 10.0, &[("vignette.amount", -60.0)]),
    (
        "vignette.highlights",
        80.0,
        &[("vignette.amount", -60.0), ("light.exposure", 1.0)],
    ),
    ("grain.amount", 80.0, &[]),
    ("grain.size", 90.0, &[("grain.amount", 60.0)]),
    ("grain.roughness", 90.0, &[("grain.amount", 60.0)]),
];

const OPZIONI: &[&str] = &["optics.lensProfile", "optics.removeCa", "treatment.bw"];

fn dettaglio(id: &str) -> bool {
    id.starts_with("detail.") || id.starts_with("grain.") || id == "optics.removeCa"
}

fn pixel(r: Risultato) -> Vec<u8> {
    match r {
        Risultato::Pixel { immagine, .. } => immagine
            .data
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        Risultato::Texture { .. } => panic!("the tests run on the CPU path"),
    }
}

fn rendi(
    foto: &Foto,
    s: &kroma_motore::DevelopSettings,
    crop: bool,
    cache: &StageCache,
) -> Vec<u8> {
    if crop {
        let (w, h) = kroma_motore::dimensioni_piene(foto, s);
        let (w, h) = (w as u32, h as u32);
        pixel(kroma_motore::sviluppa_finestra(
            foto,
            s,
            (w, h),
            (w / 2 - 256, h / 2 - 256, 512, 512),
            cache,
        ))
    } else {
        pixel(kroma_motore::sviluppa(foto, s, 800, 800, cache))
    }
}

/// Mean absolute difference per channel, 0–255.
fn differenza(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| f64::from(x.abs_diff(*y)))
        .sum::<f64>()
        / a.len() as f64
}

#[test]
fn every_control_changes_some_photo() {
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        eprintln!("KROMA_RAW_SAMPLES not set, skipping");
        return;
    };
    // The lens profile of a lens with no correction in its file needs the lensfun database
    // (LIGHTCRAFT_LENSFUN_DIR); without it, the option is checked on files that carry one.
    let mut file: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e != "kroma"))
        .collect();
    file.sort();
    let mut massimo: Vec<(String, f64)> = CONTROLLI
        .iter()
        .map(|c| c.0.to_string())
        .chain(OPZIONI.iter().map(|o| (*o).to_string()))
        .map(|id| (id, 0.0))
        .collect();
    for path in &file {
        let Ok(foto) = carica(path, usize::MAX) else {
            continue;
        };
        let cache = StageCache::default();
        eprintln!("== {}", path.display());
        for (k, &(id, valore, prima)) in CONTROLLI.iter().enumerate() {
            let mut base = foto.impostazioni_iniziali();
            for &(p, v) in prima {
                assert!(imposta(&mut base, &foto, p, v), "{p}");
            }
            let mut mosso = base.clone();
            assert!(imposta(&mut mosso, &foto, id, valore), "{id} not set");
            let crop = dettaglio(id);
            let d = differenza(
                &rendi(&foto, &base, crop, &cache),
                &rendi(&foto, &mosso, crop, &cache),
            );
            eprintln!("  {id:28} {d:7.3}");
            massimo[k].1 = massimo[k].1.max(d);
        }
        for (k, &id) in OPZIONI.iter().enumerate() {
            let base = foto.impostazioni_iniziali();
            let mut mosso = base.clone();
            imposta_opzione(&mut mosso, id, !kroma_motore::opzione(&base, id));
            let crop = dettaglio(id);
            let d = differenza(
                &rendi(&foto, &base, crop, &cache),
                &rendi(&foto, &mosso, crop, &cache),
            );
            eprintln!("  {id:28} {d:7.3}");
            let i = CONTROLLI.len() + k;
            massimo[i].1 = massimo[i].1.max(d);
        }
    }
    // Colour noise smoothness only widens the colour smoothing (×1 to ×2): on the samples, all at
    // low ISO, its change is real but small (as Lightroom's slider is).
    let soglia = |id: &str| {
        if id == "detail.nrColorSmoothness" {
            0.05
        } else {
            0.25
        }
    };
    let finti: Vec<_> = massimo.iter().filter(|(id, d)| *d < soglia(id)).collect();
    assert!(
        finti.is_empty(),
        "controls with no visible effect on any sample: {finti:?}"
    );
}
