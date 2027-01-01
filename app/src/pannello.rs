//! The develop panel: which of LightCraft's controls Kroma shows, in which sections, and how
//! a dial's value maps to the develop settings. The settings themselves live in
//! [`crate::sviluppo::STATO`]; the panel's model mirrors them.

use crate::sviluppo::STATO;
use crate::ui::{Controllo, MainWindow, Opzione, SezioneDati};
use kroma_motore::{DevelopSettings, Foto, Histogram};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// The panel's sections: id, numeric controls, on/off options (LightCraft ids).
pub const SEZIONI: &[(&str, &[&str], &[&str])] = &[
    ("profilo", &["profile.amount"], &[]),
    ("migliora", &[], &[]),
    (
        "luce",
        &[
            // How far above SDR white the photo may go on an HDR screen (shown with HDR on).
            "hdr.maxEv",
            "light.exposure",
            "light.contrast",
            "light.highlights",
            "light.shadows",
            "light.whites",
            "light.blacks",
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
        "zone",
        &["zones.shadows", "zones.midtones", "zones.highlights"],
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
            // The black and white mix takes the mixer's place on a photo without colours.
            "bw.red",
            "bw.orange",
            "bw.yellow",
            "bw.green",
            "bw.aqua",
            "bw.blue",
            "bw.purple",
            "bw.magenta",
        ],
        &[],
    ),
    // Its controls are the chosen colour's: `crate::gruppi` shows them.
    ("puntuale", &[], &[]),
    (
        "viraggio",
        &[
            "grading.shadows.hue",
            "grading.shadows.sat",
            "grading.shadows.lum",
            "grading.midtones.hue",
            "grading.midtones.sat",
            "grading.midtones.lum",
            "grading.highlights.hue",
            "grading.highlights.sat",
            "grading.highlights.lum",
            "grading.global.hue",
            "grading.global.sat",
            "grading.global.lum",
            "grading.blending",
            "grading.balance",
        ],
        &[],
    ),
    (
        "armonia",
        &["harmony.amount", "harmony.scheme", "harmony.hue"],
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
            // Noise taken out of the RAW itself.
            "enhance.denoise",
            "refine.haloGuard",
            "refine.moire",
        ],
        &[],
    ),
    (
        "ottica",
        &[
            "optics.distortion",
            "optics.vignetting",
            "optics.vignettingMidpoint",
            "optics.defringePurple",
            "optics.defringeGreen",
            "optics.defringePurpleHueLo",
            "optics.defringePurpleHueHi",
            "optics.defringeGreenHueLo",
            "optics.defringeGreenHueHi",
        ],
        &["optics.lensProfile", "optics.removeCa"],
    ),
    (
        "prospettiva",
        &[
            "geometry.vertical",
            "geometry.horizontal",
            "geometry.rotate",
            "geometry.aspect",
            "geometry.scale",
            "geometry.offsetX",
            "geometry.offsetY",
        ],
        &["geometry.constrain"],
    ),
    (
        "sfocatura",
        &[
            "lensBlur.amount",
            "lensBlur.boost",
            "lensBlur.transition",
            "fuoco.misura",
            "lensBlur.focus",
            "lensBlur.range",
            "lensBlur.rim",
            "lensBlur.catEye",
        ],
        &[],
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
    (
        "cielo",
        &["sky.shift", "sky.scale", "sky.light", "sky.haze"],
        &[],
    ),
    (
        "atmosfera",
        &[
            "atmosphere.glow",
            "atmosphere.glowSize",
            "atmosphere.golden",
            "atmosphere.rays",
            "atmosphere.raysLength",
            "atmosphere.stars",
            "atmosphere.starsSize",
            "atmosphere.starsPoints",
            "atmosphere.starsTurn",
        ],
        &[],
    ),
    ("livelli", &[], &[]),
    (
        "calibra",
        &[
            "calibration.shadowsTint",
            "calibration.redHue",
            "calibration.redSat",
            "calibration.greenHue",
            "calibration.greenSat",
            "calibration.blueHue",
            "calibration.blueSat",
        ],
        &[],
    ),
    // Last: it is there only while the photo is edited in HDR.
    (
        "sdr",
        &[
            "hdr.sdrBrightness",
            "hdr.sdrContrast",
            "hdr.sdrHighlights",
            "hdr.sdrShadows",
            "hdr.sdrWhites",
            "hdr.sdrClarity",
        ],
        &[],
    ),
];

/// How many sections there are for a photo edited so.
fn quante(s: &DevelopSettings) -> usize {
    SEZIONI.len() - usize::from(!s.hdr.enabled)
}

/// The temperature dial of a raw turns along LightCraft's Kelvin track, as a −1…+1 position.
fn kelvin(foto: &Foto, id: &str) -> bool {
    id == "wb.temp" && foto.bianco_in_kelvin()
}

/// How `id` is shown on its dial for these settings.
/// Whether a control has nothing to act on: the amount it refines is at zero.
fn inerte(s: &DevelopSettings, id: &str) -> bool {
    let da = match id {
        "refine.haloGuard"
        | "detail.sharpenRadius"
        | "detail.sharpenDetail"
        | "detail.sharpenMasking" => "detail.sharpenAmount",
        "detail.nrDetail" | "detail.nrContrast" => "detail.nrLuminance",
        "detail.nrColorDetail" | "detail.nrColorSmoothness" => "detail.nrColor",
        "optics.vignettingMidpoint" => "optics.vignetting",
        "optics.defringePurpleHueLo" | "optics.defringePurpleHueHi" => "optics.defringePurple",
        "optics.defringeGreenHueLo" | "optics.defringeGreenHueHi" => "optics.defringeGreen",
        "lensBlur.boost"
        | "lensBlur.transition"
        | "lensBlur.focus"
        | "lensBlur.range"
        | "lensBlur.rim"
        | "lensBlur.catEye" => "lensBlur.amount",
        "fuoco.misura" => return kroma_motore::automatico::fuoco(s) < 2,
        "vignette.midpoint" | "vignette.roundness" | "vignette.feather" | "vignette.highlights" => {
            "vignette.amount"
        }
        "grain.size" | "grain.roughness" => "grain.amount",
        "atmosphere.glowSize" => "atmosphere.glow",
        "atmosphere.raysLength" => "atmosphere.rays",
        "atmosphere.starsSize" | "atmosphere.starsPoints" | "atmosphere.starsTurn" => {
            "atmosphere.stars"
        }
        // The plain look has no strength.
        "profile.amount" => return s.profile.id == "lc.color",
        "grading.blending" | "grading.balance" => return s.grading.is_neutral(),
        _ => return false,
    };
    kroma_motore::controls::get(s, da) == Some(0.0)
}

/// `id` as a control at `v`, on the range `spec`.
pub fn come_controllo(
    spec: &kroma_motore::controls::ControlSpec,
    v: f64,
    separatore: &str,
) -> Controllo {
    let campo = spec.max - spec.min;
    Controllo {
        id: spec.id.into(),
        valore: v as f32,
        minimo: spec.min as f32,
        massimo: spec.max as f32,
        passo: spec.step as f32,
        partenza: spec.default as f32,
        tacca: if spec.id.ends_with(".exposure") {
            1.0 / 3.0
        } else {
            (campo / 20.0) as f32
        },
        decimali: i32::from(spec.decimals),
        // A true minus sign and the language's decimal separator, like the rest of the UI.
        testo: spec
            .format(v)
            .replace('-', "\u{2212}")
            .replace('.', separatore)
            .into(),
        modificato: (v - spec.default).abs() > spec.step / 2.0,
        inerte: false,
    }
}

pub fn controllo(
    foto: &Foto,
    s: &DevelopSettings,
    id: &str,
    separatore: &str,
) -> Option<Controllo> {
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
            decimali: 0,
            testo: format!("{:.0} K", (v / 50.0).round() * 50.0).into(),
            modificato,
            inerte: false,
        });
    }
    Some(Controllo {
        inerte: inerte(s, id),
        ..come_controllo(&spec, v, separatore)
    })
}

/// The decimal separator of the UI's language.
pub fn separatore_di(app: &MainWindow) -> String {
    separatore(app)
}

pub fn separatore(app: &MainWindow) -> String {
    use slint::ComponentHandle;
    app.global::<crate::ui::Tema>().get_separatore().to_string()
}

/// An option's row: on, and why it can't act on this photo (a lens profile with no profile).
fn dati_opzione(foto: &Foto, s: &DevelopSettings, iniziali: &DevelopSettings, id: &str) -> Opzione {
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
        partenza: kroma_motore::opzione(iniziali, id),
        nota,
    }
}

/// Connects the groups' actions.
pub fn avvia(app: &MainWindow) {
    use crate::ui::Pannello;
    use slint::ComponentHandle;
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Pannello>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_cambia, |app, id, v| cambia(&app, &id, v));
    collega!(on_scrivi, |app, id, testo| scrivi(&app, &id, &testo));
    collega!(on_azzera, |app, id| azzera(&app, &id));
    collega!(on_opzione, |app, id, v| opzione(&app, &id, v));
    collega!(on_bianco_auto, |app| bianco_automatico(&app));
    collega!(on_apri_profili, |app| app.invoke_mostra_profili());
    collega!(on_preleva, |app, x, y| preleva(&app, x, y));
    collega!(on_lente_muovi, |app, dx, dy| crate::lente::muovi(
        &app, dx, dy
    ));
    collega!(on_lente_centra, |app| crate::lente::centra(&app));
    collega!(on_curva_premuta, |app, x, y| crate::curva::premuta(
        &app, x, y
    ));
    collega!(on_curva_mossa, |app, x, y| crate::curva::mossa(&app, x, y));
    collega!(on_curva_rilasciata, |app| crate::curva::rilasciata(&app));
    collega!(on_curva_azzera, |app, c| crate::curva::azzera(&app, c));
    collega!(on_curva_doppio, |app, x, y| crate::curva::doppio(
        &app, x, y
    ));
    collega!(on_curva_scegli, |app, c| crate::curva::canale(&app, c));
    app.global::<Pannello>().set_grana(striscia_grana());
    app.global::<Pannello>().set_ruota(ruota());
    crate::profili::avvia(app);
    crate::gruppi::avvia(app);
    crate::migliora::avvia(app);
    crate::atmosfera::avvia(app);
    crate::armonia::avvia(app);
    crate::cielo::avvia(app);
    crate::livelli::avvia(app);
}

/// Section `i` as the open photo has it.
fn sezione(foto: &Foto, st: &crate::sviluppo::Stato, i: usize, sep: &str) -> SezioneDati {
    let (id, controlli, opzioni) = SEZIONI[i];
    SezioneDati {
        id: id.into(),
        controlli: ModelRc::new(VecModel::from(
            controlli
                .iter()
                .filter_map(|c| controllo(foto, &st.impostazioni, c, sep))
                .collect::<Vec<_>>(),
        )),
        opzioni: ModelRc::new(VecModel::from(
            opzioni
                .iter()
                .map(|o| dati_opzione(foto, &st.impostazioni, &st.iniziali, o))
                .collect::<Vec<_>>(),
        )),
        modificata: modificata(&st.impostazioni, &st.iniziali, id, controlli, opzioni),
    }
}

/// Fills the panel for the open photo. The rows are made once and then only updated, so the
/// groups the user opened stay open from photo to photo.
pub fn ricostruisci(app: &MainWindow) {
    if app.get_sezioni().row_count() > 0 {
        aggiorna(app);
        return;
    }
    let sep = separatore(app);
    let sezioni: Vec<SezioneDati> = STATO.with_borrow(|st| {
        // Before the first photo, the controls as they are for a picture with nothing special:
        // the panel is ready when the photo comes.
        let nessuna;
        let foto = match &st.foto {
            Some(f) => f.as_ref(),
            None => {
                let icona = include_bytes!("../icons/kroma-256.png");
                match kroma_motore::carica_byte(std::path::Path::new(""), icona, 16) {
                    Ok(f) => {
                        nessuna = f;
                        &nessuna
                    }
                    Err(_) => return Vec::new(),
                }
            }
        };
        (0..quante(&st.impostazioni))
            .map(|i| sezione(foto, st, i, &sep))
            .collect()
    });
    app.set_sezioni(ModelRc::from(Rc::new(VecModel::from(sezioni))));
    crate::disposizione::mostra(app);
    // What the groups show beside their controls.
    if STATO.with_borrow(|s| s.foto.is_some()) {
        aggiorna(app);
    }
}

/// Brings every control's shown value up to date, touching only the rows that changed.
pub fn aggiorna(app: &MainWindow) {
    crate::profili::aggiorna_scelta(app);
    crate::gruppi::aggiorna(app);
    crate::migliora::aggiorna(app);
    crate::atmosfera::aggiorna(app);
    crate::cielo::aggiorna(app);
    crate::livelli::aggiorna(app);
    crate::pulito::aggiorna(app);
    crate::cancella::lavora(app);
    let sep = separatore(app);
    let sezioni = app.get_sezioni();
    STATO.with_borrow(|st| {
        let Some(foto) = st.foto.as_ref() else { return };
        // The last section comes and goes with HDR.
        if let Some(v) = sezioni.as_any().downcast_ref::<VecModel<SezioneDati>>()
            && v.row_count() > 0
        {
            let quante = quante(&st.impostazioni);
            let cambiano = v.row_count() != quante;
            while v.row_count() > quante {
                v.remove(v.row_count() - 1);
            }
            while v.row_count() < quante {
                v.push(sezione(foto, st, v.row_count(), &sep));
            }
            if cambiano {
                crate::disposizione::mostra(app);
            }
        }
        for (i, (nome, controlli, opzioni)) in SEZIONI.iter().enumerate() {
            let Some(mut sez) = sezioni.row_data(i) else {
                continue;
            };
            let cambiata = modificata(&st.impostazioni, &st.iniziali, nome, controlli, opzioni);
            if sez.modificata != cambiata {
                sez.modificata = cambiata;
                sezioni.set_row_data(i, sez.clone());
            }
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
                let nuova = dati_opzione(foto, &st.impostazioni, &st.iniziali, id);
                if sez.opzioni.row_data(j).is_some_and(|o| o != nuova) {
                    sez.opzioni.set_row_data(j, nuova);
                }
            }
        }
    });
}

/// A dial moved: `valore` is the dial's value (a −1…+1 position for a raw's temperature).
pub fn cambia(app: &MainWindow, id: &str, valore: f32) {
    if id.starts_with("mask.") {
        crate::maschere::regola(app, id, f64::from(valore));
        return;
    }
    let vero = crate::gruppi::vero(id);
    let id = vero.as_deref().unwrap_or(id);
    let prima = STATO.with_borrow(|st| st.impostazioni.lens_blur.clone());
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
    // The first blur needs to know what to keep sharp.
    if id == "lensBlur.amount"
        && prima.amount <= 0.0
        && valore > 0.0
        && prima.focus_mask.is_none()
        && prima.depth.is_none()
        && STATO.with_borrow(|st| kroma_motore::automatico::fuoco(&st.impostazioni) < 2)
    {
        crate::gruppi::distanza(app, None);
    }
    cambiate(app);
}

/// A value typed by hand, as the panel shows it: "+0,85", "−12", "5400 K".
pub fn scrivi(app: &MainWindow, id: &str, testo: &str) {
    let Some(v) = numero(testo) else {
        return;
    };
    if id.starts_with("mask.") {
        crate::maschere::regola(app, id, v);
        return;
    }
    let vero = crate::gruppi::vero(id);
    let id = vero.as_deref().unwrap_or(id);
    STATO.with_borrow_mut(|st| {
        let Some(foto) = st.foto.clone() else { return };
        if let Some(spec) = kroma_motore::specifica(&foto, id) {
            let v = v.clamp(spec.min, spec.max);
            kroma_motore::imposta(&mut st.impostazioni, &foto, id, v);
        }
    });
    cambiate(app);
}

/// The number in a typed value: either decimal separator, either minus, a unit ignored.
pub fn numero(testo: &str) -> Option<f64> {
    let pulito: String = testo
        .chars()
        .filter_map(|c| match c {
            '\u{2212}' | '-' => Some('-'),
            ',' | '.' => Some('.'),
            c if c.is_ascii_digit() => Some(c),
            _ => None,
        })
        .collect();
    pulito.parse().ok().filter(|v: &f64| v.is_finite())
}

/// Puts one control back to the photo's starting value.
pub fn azzera(app: &MainWindow, id: &str) {
    if let Some(r) = kroma_motore::maschere::specifica(id) {
        crate::maschere::regola(app, id, r.default);
        return;
    }
    // A picked colour has no value of its own on the photo as it came.
    if let Some(vero) = crate::gruppi::vero(id) {
        STATO.with_borrow_mut(|st| {
            let Some(foto) = st.foto.clone() else { return };
            if let Some(r) = kroma_motore::specifica(&foto, &vero) {
                let v = kroma_motore::livelli::di_serie(&st.impostazioni, &vero);
                let v = v.unwrap_or(r.default);
                kroma_motore::imposta(&mut st.impostazioni, &foto, &vero, v);
            }
        });
        cambiate(app);
        return;
    }
    // Where the focus starts from is the subject.
    if matches!(id, "lensBlur.focus" | "lensBlur.range")
        && STATO.with_borrow(|st| st.impostazioni.lens_blur.depth.is_some())
    {
        crate::gruppi::distanza(app, None);
        return;
    }
    STATO.with_borrow_mut(|st| {
        let Some(foto) = st.foto.clone() else { return };
        let iniziali = st.iniziali.clone();
        if let Some(v) = kroma_motore::valore(&iniziali, &foto, id) {
            kroma_motore::imposta(&mut st.impostazioni, &foto, id, v);
        }
        // Both numbers back to the camera's: that is "as shot" again.
        if id.starts_with("wb.")
            && ["wb.temp", "wb.tint"].iter().all(|w| {
                let v = |s| kroma_motore::valore(s, &foto, w).unwrap_or(0.0);
                (v(&st.impostazioni) - v(&iniziali)).abs() < 0.5
            })
        {
            st.impostazioni.wb = iniziali.wb;
        }
    });
    cambiate(app);
}

/// White balance measured on the whole photo, off the UI thread (it reads every pixel).
pub fn bianco_automatico(app: &MainWindow) {
    use slint::ComponentHandle;
    let Some((foto, mut s)) =
        STATO.with_borrow(|st| Some((st.foto.clone()?, st.impostazioni.clone())))
    else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        kroma_motore::prelievo::bianco_automatico(&mut s, &foto);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let ancora = STATO.with_borrow_mut(|st| {
                let ancora = st
                    .foto
                    .as_ref()
                    .is_some_and(|f| std::sync::Arc::ptr_eq(f, &foto));
                if ancora {
                    st.impostazioni.wb = s.wb;
                }
                ancora
            });
            if ancora {
                cambiate(&app);
            }
        });
    });
}

/// The eyedropper pressed the photo at (`x`, `y`), fractions of what is shown.
pub fn preleva(app: &MainWindow, x: f32, y: f32) {
    use crate::ui::{Pannello, TipoAptico};
    use slint::ComponentHandle;
    let g = app.global::<Pannello>();
    if g.get_contagocce() == 3 {
        let (x, y) = STATO.with_borrow(|st| st.sulla_foto(f64::from(x), f64::from(y)));
        g.set_contagocce(0);
        crate::gruppi::pizzica(app, x, y);
        crate::aptica::vibra(TipoAptico::Conferma);
        return;
    }
    if g.get_contagocce() == 4 {
        // Stays on: a focus is found by trying.
        let (x, y) = STATO.with_borrow(|st| st.sulla_foto(f64::from(x), f64::from(y)));
        crate::gruppi::sposta(app, x as f32, y as f32);
        crate::aptica::vibra(TipoAptico::Conferma);
        return;
    }
    let bianco = g.get_contagocce() == 1;
    let colore = STATO.with_borrow_mut(|st| {
        let foto = st.foto.clone()?;
        let (x, y) = st.sulla_foto(f64::from(x), f64::from(y));
        if bianco {
            kroma_motore::prelievo::bianco_da(&mut st.impostazioni, &foto, x, y);
            return None;
        }
        kroma_motore::prelievo::colore_da(&st.impostazioni, &foto, x, y)
    });
    if bianco {
        g.set_contagocce(0);
        cambiate(app);
    } else if let Some(c) = colore {
        // Stays on: colours are often tried one after the other.
        g.set_colore(c as i32);
    }
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// The hue wheel: red on the right, turning anticlockwise, stronger outwards.
fn ruota() -> slint::Image {
    const L: usize = 360;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(L as u32, L as u32);
    let r = L as f32 / 2.0;
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % L) as f32 + 0.5 - r, r - (i / L) as f32 - 0.5);
        let d = x.hypot(y);
        let h = y.atan2(x).to_degrees().rem_euclid(360.0) / 60.0;
        let s = (d / (r - 1.0)).min(1.0);
        // Darker towards the middle, so that the handle and white stand out.
        let v = 0.42 + 0.43 * s;
        let canale = |k: f32| {
            let k = (k + h).rem_euclid(6.0);
            let c = v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0));
            (c * 255.0) as u8
        };
        // The edge fades over a pixel.
        let a = ((r - d).clamp(0.0, 1.0) * 255.0) as u8;
        *px = slint::Rgba8Pixel::new(canale(5.0), canale(3.0), canale(1.0), a);
    }
    slint::Image::from_rgba8(buf)
}

/// Film grain from none (left) to full (right), for the grain control.
pub fn striscia_grana() -> slint::Image {
    const W: u32 = 640;
    const H: u32 = 104;
    let mut seme = 0x9E37_79B9u32;
    let mut caso = move || {
        seme ^= seme << 13;
        seme ^= seme >> 17;
        seme ^= seme << 5;
        (seme >> 8) as f32 / 16_777_216.0
    };
    // Noise at two sizes, like clumps of silver over single grains.
    let grossi: Vec<f32> = (0..(W / 2 + 1) * (H / 2 + 1))
        .map(|_| caso() - 0.5)
        .collect();
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(W, H);
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % W, i as u32 / W);
        let g = grossi[(y / 2 * (W / 2 + 1) + x / 2) as usize] + (caso() + caso() - 1.0) * 0.6;
        let v = g * 150.0 * x as f32 / W as f32;
        let c = |base: f32| (base + v).clamp(0.0, 255.0) as u8;
        *p = slint::Rgba8Pixel::new(c(128.0), c(123.0), c(114.0), 255);
    }
    slint::Image::from_rgba8(buf)
}

/// Puts one section back to the photo's starting settings.
pub fn azzera_sezione(app: &MainWindow, i: usize) {
    let Some((nome, controlli, opzioni)) = SEZIONI.get(i) else {
        return;
    };
    STATO.with_borrow_mut(|st| {
        let Some(foto) = st.foto.clone() else { return };
        let iniziali = st.iniziali.clone();
        match *nome {
            // "As shot" is a mode, not a pair of values.
            "bianco" => st.impostazioni.wb = iniziali.wb,
            "profilo" => st.impostazioni.profile = iniziali.profile,
            // The parametric curve and the points.
            "curva" => st.impostazioni.curve = iniziali.curve,
            "puntuale" => st.impostazioni.point_colors = iniziali.point_colors,
            // The lines found, besides the controls.
            "prospettiva" => st.impostazioni.geometry = iniziali.geometry,
            "migliora" => kroma_motore::migliora::togli_tutti(&mut st.impostazioni, false),
            "cielo" => st.impostazioni.sky = iniziali.sky,
            "livelli" => st.impostazioni.layers = iniziali.layers,
            "atmosfera" => {
                kroma_motore::migliora::togli_tutti(&mut st.impostazioni, true);
                st.impostazioni.atmosphere = iniziali.atmosphere;
            }
            "sfocatura" => {
                kroma_motore::automatico::togli_sfocatura(&mut st.impostazioni, &iniziali);
            }
            _ => {
                if *nome == "dettaglio" {
                    st.impostazioni.enhance = iniziali.enhance.clone();
                }
                for id in *controlli {
                    if let Some(v) = kroma_motore::valore(&iniziali, &foto, id) {
                        kroma_motore::imposta(&mut st.impostazioni, &foto, id, v);
                    }
                }
                for id in *opzioni {
                    let v = kroma_motore::opzione(&iniziali, id);
                    kroma_motore::imposta_opzione(&mut st.impostazioni, id, v);
                }
            }
        }
    });
    crate::curva::disegna(app);
    cambiate(app);
}

/// Whether anything a section shows differs from the photo's starting settings.
fn modificata(
    s: &DevelopSettings,
    iniziali: &DevelopSettings,
    nome: &str,
    controlli: &[&str],
    opzioni: &[&str],
) -> bool {
    match nome {
        "bianco" => s.wb != iniziali.wb,
        "profilo" => s.profile != iniziali.profile,
        "curva" => s.curve != iniziali.curve,
        "puntuale" => s.point_colors != iniziali.point_colors,
        "prospettiva" => s.geometry != iniziali.geometry,
        "migliora" => kroma_motore::migliora::ce_ne(s, false),
        "cielo" => s.sky != iniziali.sky,
        "livelli" => s.layers != iniziali.layers,
        "atmosfera" => {
            s.atmosphere != iniziali.atmosphere || kroma_motore::migliora::ce_ne(s, true)
        }
        "sfocatura" => s.lens_blur != iniziali.lens_blur,
        "dettaglio" if s.enhance != iniziali.enhance => true,
        _ => {
            let valore = kroma_motore::controls::get;
            controlli
                .iter()
                .any(|id| valore(s, id) != valore(iniziali, id))
                || opzioni
                    .iter()
                    .any(|id| kroma_motore::opzione(s, id) != kroma_motore::opzione(iniziali, id))
        }
    }
}

/// The settings changed by hand: an undo step to record, the panel and the photo to refresh.
pub fn cambiate(app: &MainWindow) {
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
    cambiate(app);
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
    // Muted colours whose sum is a light grey, where the three channels overlap; the outline
    // is smoothed over the neighbouring bins, without touching the ends (clipping).
    const TINTE: [[f32; 3]; 3] = [
        [118.0, 34.0, 32.0],
        [36.0, 104.0, 48.0],
        [40.0, 58.0, 124.0],
    ];
    for x in 0..ISTO_W {
        let b = x * bins / ISTO_W;
        let intorno = if b < 2 || b + 2 >= bins {
            b..b + 1
        } else {
            b - 1..b + 2
        };
        let altezze = canali.map(|c| {
            let v = c[intorno.clone()].iter().sum::<u32>() as f32;
            (v / intorno.len() as f32 / alto).sqrt().min(1.0) * (ISTO_H as f32 - 2.0)
        });
        let cima = altezze.iter().copied().fold(0.0, f32::max).ceil() as usize;
        for da_sotto in 0..cima.min(ISTO_H) {
            // Part of a pixel at the outline: no stairs.
            let a = altezze.map(|h| (h - da_sotto as f32).clamp(0.0, 1.0));
            let i = ((ISTO_H - 1 - da_sotto) * ISTO_W + x) * 4;
            for k in 0..3 {
                let v = a[0] * TINTE[0][k] + a[1] * TINTE[1][k] + a[2] * TINTE[2][k];
                px[i + k] = v.min(255.0) as u8;
            }
            px[i + 3] = (a[0].max(a[1]).max(a[2]) * 225.0) as u8;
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

#[cfg(test)]
mod tests {
    #[test]
    fn typed_values_are_understood() {
        assert_eq!(super::numero("+0,85"), Some(0.85));
        assert_eq!(super::numero("\u{2212}12"), Some(-12.0));
        assert_eq!(super::numero(" 5400 K"), Some(5400.0));
        assert_eq!(super::numero("-1.5"), Some(-1.5));
        assert_eq!(super::numero("abc"), None);
        assert_eq!(super::numero("1-2"), None);
    }
}
