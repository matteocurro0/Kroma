//! The develop panel: which of LightCraft's controls Kroma shows, in which sections, and how
//! a dial's value maps to the develop settings. The settings themselves live in
//! [`crate::sviluppo::STATO`]; the panel's model mirrors them.

use crate::sviluppo::STATO;
use crate::ui::{Controllo, MainWindow, Opzione, SezioneDati};
use kroma_motore::{DevelopSettings, Foto, Histogram};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// The panel's sections: id, numeric controls, on/off options (LightCraft ids).
const SEZIONI: &[(&str, &[&str], &[&str])] = &[
    (
        "luce",
        &[
            "light.exposure",
            "light.contrast",
            "light.highlights",
            "light.shadows",
            "light.whites",
            "light.blacks",
            // How far above SDR white the photo may go on an HDR screen (with HDR on).
            "hdr.maxEv",
        ],
        &["hdr.enabled"],
    ),
    ("bianco", &["wb.temp", "wb.tint"], &[]),
    (
        "presenza",
        &[
            "effects.texture",
            "effects.clarity",
            "effects.dehaze",
            "color.vibrance",
            "color.saturation",
        ],
        &["treatment.bw"],
    ),
    (
        "curva",
        &[
            "curve.highlights",
            "curve.lights",
            "curve.darks",
            "curve.shadows",
        ],
        &[],
    ),
    (
        "hsl",
        &[
            "mixer.red.hue",
            "mixer.orange.hue",
            "mixer.yellow.hue",
            "mixer.green.hue",
            "mixer.aqua.hue",
            "mixer.blue.hue",
            "mixer.purple.hue",
            "mixer.magenta.hue",
            "mixer.red.sat",
            "mixer.orange.sat",
            "mixer.yellow.sat",
            "mixer.green.sat",
            "mixer.aqua.sat",
            "mixer.blue.sat",
            "mixer.purple.sat",
            "mixer.magenta.sat",
            "mixer.red.lum",
            "mixer.orange.lum",
            "mixer.yellow.lum",
            "mixer.green.lum",
            "mixer.aqua.lum",
            "mixer.blue.lum",
            "mixer.purple.lum",
            "mixer.magenta.lum",
        ],
        &[],
    ),
    (
        "dettaglio",
        &[
            "detail.sharpenAmount",
            "detail.sharpenRadius",
            "detail.sharpenDetail",
            "detail.sharpenMasking",
            "detail.nrLuminance",
            "detail.nrDetail",
            "detail.nrContrast",
            "detail.nrColor",
            "detail.nrColorDetail",
            "detail.nrColorSmoothness",
        ],
        &[],
    ),
    (
        "ottica",
        &[
            "optics.distortion",
            "optics.vignetting",
            "optics.vignettingMidpoint",
        ],
        &["optics.lensProfile", "optics.removeCa"],
    ),
    (
        "effetti",
        &[
            "vignette.amount",
            "vignette.midpoint",
            "vignette.roundness",
            "vignette.feather",
            "vignette.highlights",
            "grain.amount",
            "grain.size",
            "grain.roughness",
        ],
        &[],
    ),
];

/// The temperature dial of a raw turns along LightCraft's Kelvin track, as a −1…+1 position.
fn kelvin(foto: &Foto, id: &str) -> bool {
    id == "wb.temp" && foto.bianco_in_kelvin()
}

/// How `id` is shown on its dial for these settings.
fn controllo(foto: &Foto, s: &DevelopSettings, id: &str, separatore: &str) -> Option<Controllo> {
    let spec = kroma_motore::specifica(foto, id)?;
    let v = kroma_motore::valore(s, foto, id).unwrap_or(spec.default);
    let modificato = (v - spec.default).abs() > spec.step / 2.0;
    if kelvin(foto, id) {
        let pos = |k: f64| (spec.position(k) * 2.0 - 1.0) as f32;
        return Some(Controllo {
            id: id.into(),
            valore: pos(v),
            minimo: -1.0,
            massimo: 1.0,
            passo: 0.005,
            partenza: pos(spec.default),
            tacca: 0.05,
            campo: 0.6,
            decimali: 0,
            testo: format!("{:.0} K", (v / 50.0).round() * 50.0).into(),
            modificato,
        });
    }
    let campo = spec.max - spec.min;
    Some(Controllo {
        id: id.into(),
        valore: v as f32,
        minimo: spec.min as f32,
        massimo: spec.max as f32,
        passo: spec.step as f32,
        partenza: spec.default as f32,
        tacca: if id == "light.exposure" {
            1.0 / 3.0
        } else {
            (campo / 20.0) as f32
        },
        campo: if id == "light.exposure" {
            3.0
        } else {
            (campo * 0.3) as f32
        },
        decimali: i32::from(spec.decimals),
        // A true minus sign and the language's decimal separator, like the rest of the UI.
        testo: spec
            .format(v)
            .replace('-', "\u{2212}")
            .replace('.', separatore)
            .into(),
        modificato,
    })
}

/// The decimal separator of the UI's language.
pub fn separatore_di(app: &MainWindow) -> String {
    separatore(app)
}

fn separatore(app: &MainWindow) -> String {
    use slint::ComponentHandle;
    app.global::<crate::ui::Tema>().get_separatore().to_string()
}

/// An option's row: on, and why it can't act on this photo (a lens profile with no profile).
fn dati_opzione(foto: &Foto, s: &DevelopSettings, id: &str) -> Opzione {
    let nota = if id == "optics.lensProfile" && foto.info.lens.is_none() {
        if kroma_motore::obiettivi::disponibili() {
            1
        } else {
            2
        }
    } else {
        0
    };
    Opzione {
        id: id.into(),
        attiva: kroma_motore::opzione(s, id),
        nota,
    }
}

/// Rebuilds the whole panel for the open photo (a new photo, a reset, an undo).
pub fn ricostruisci(app: &MainWindow) {
    let sep = separatore(app);
    let sezioni: Vec<SezioneDati> = STATO.with_borrow(|st| {
        let Some(foto) = st.foto.as_ref() else {
            return Vec::new();
        };
        SEZIONI
            .iter()
            .map(|(id, controlli, opzioni)| SezioneDati {
                id: (*id).into(),
                controlli: ModelRc::new(VecModel::from(
                    controlli
                        .iter()
                        .filter_map(|c| controllo(foto, &st.impostazioni, c, &sep))
                        .collect::<Vec<_>>(),
                )),
                opzioni: ModelRc::new(VecModel::from(
                    opzioni
                        .iter()
                        .map(|o| dati_opzione(foto, &st.impostazioni, o))
                        .collect::<Vec<_>>(),
                )),
            })
            .collect()
    });
    app.set_sezioni(ModelRc::new(Rc::new(VecModel::from(sezioni))));
}

/// Brings every control's shown value up to date, touching only the rows that changed.
pub fn aggiorna(app: &MainWindow) {
    let sep = separatore(app);
    let sezioni = app.get_sezioni();
    STATO.with_borrow(|st| {
        let Some(foto) = st.foto.as_ref() else { return };
        for (i, (_, controlli, opzioni)) in SEZIONI.iter().enumerate() {
            let Some(sez) = sezioni.row_data(i) else {
                continue;
            };
            for (j, id) in controlli.iter().enumerate() {
                if let (Some(nuovo), Some(vecchio)) = (
                    controllo(foto, &st.impostazioni, id, &sep),
                    sez.controlli.row_data(j),
                ) && nuovo != vecchio
                {
                    sez.controlli.set_row_data(j, nuovo);
                }
            }
            for (j, id) in opzioni.iter().enumerate() {
                let nuova = dati_opzione(foto, &st.impostazioni, id);
                if sez.opzioni.row_data(j).is_some_and(|o| o != nuova) {
                    sez.opzioni.set_row_data(j, nuova);
                }
            }
        }
    });
}

/// A dial moved: `valore` is the dial's value (a −1…+1 position for a raw's temperature).
pub fn cambia(app: &MainWindow, id: &str, valore: f32) {
    STATO.with_borrow_mut(|st| {
        let Some(foto) = st.foto.clone() else { return };
        let mut v = f64::from(valore);
        if kelvin(&foto, id)
            && let Some(spec) = kroma_motore::specifica(&foto, id)
        {
            v = (spec.value_at((v + 1.0) / 2.0) / spec.step).round() * spec.step;
        }
        kroma_motore::imposta(&mut st.impostazioni, &foto, id, v);
    });
    crate::modifiche::segna();
    crate::modifiche::aggiorna_pulsanti(app);
    aggiorna(app);
    use slint::ComponentHandle;
    app.window().request_redraw();
}

/// An on/off option changed.
pub fn opzione(app: &MainWindow, id: &str, attiva: bool) {
    STATO.with_borrow_mut(|st| {
        kroma_motore::imposta_opzione(&mut st.impostazioni, id, attiva);
    });
    crate::modifiche::segna();
    crate::modifiche::aggiorna_pulsanti(app);
    aggiorna(app);
    use slint::ComponentHandle;
    app.window().request_redraw();
}

/// Width and height of the histogram image.
const ISTO_W: usize = 256;
const ISTO_H: usize = 96;

/// Draws the histogram (red, green and blue, additive) and says whether shadows or
/// highlights are clipped: (image, shadows clipped, highlights clipped).
pub fn istogramma(h: &Histogram) -> (slint::Image, bool, bool) {
    let mut px = vec![0u8; ISTO_W * ISTO_H * 4];
    let canali = [&h.r, &h.g, &h.b];
    let bins = h.r.len().max(1);
    // Scale to the tallest bin away from the ends, so a clipped spike doesn't flatten the rest.
    let alto = canali
        .iter()
        .flat_map(|c| c.iter().skip(1).take(bins.saturating_sub(2)))
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    for x in 0..ISTO_W {
        let b = x * bins / ISTO_W;
        for (k, c) in canali.iter().enumerate() {
            let v = c.get(b).copied().unwrap_or(0) as f32 / alto;
            let altezza = (v.sqrt().min(1.0) * (ISTO_H as f32 - 2.0)) as usize;
            for y in ISTO_H - altezza..ISTO_H {
                let i = (y * ISTO_W + x) * 4;
                px[i + k] = px[i + k].saturating_add(150);
                px[i + 3] = px[i + 3].max(170);
            }
        }
    }
    let soglia = (h.total as f32 * 0.0005).max(1.0) as u32;
    let taglio = |i: usize| {
        canali
            .iter()
            .any(|c| c.get(i).copied().unwrap_or(0) > soglia)
    };
    let ombre = taglio(0);
    let luci = taglio(bins - 1);
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &px,
        ISTO_W as u32,
        ISTO_H as u32,
    );
    (slint::Image::from_rgba8(buf), ombre, luci)
}

/// The title shown for a photo.
pub fn titolo(foto: &Foto) -> SharedString {
    let fotocamera = foto.fotocamera();
    if fotocamera.is_empty() {
        foto.nome.clone().into()
    } else {
        format!("{} · {fotocamera}", foto.nome).into()
    }
}
