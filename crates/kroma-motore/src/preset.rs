//! Develop presets (LightCraft's built-in looks and the user's own) and copy/paste of
//! settings between photos. A preset or a copy is a partial settings object: applying it
//! changes only what it names.

use crate::intelligenti::{self, Cosa};
use crate::maschere::{Mask, MaskShape};
use crate::{DevelopSettings, Foto, migliora};
use lightcraft_develop::SegMask;
pub use lightcraft_develop::presets::{Preset, SettingsGroup};

/// What a preset made from a photo, and a copy, carry: everything but what belongs to that
/// photo alone (its crop and turns, retouching spots, masks drawn on it, red eye). Masks that find
/// what they cover come too, to find it again: see [`trovabili`].
const GRUPPI: &[SettingsGroup] = &[
    SettingsGroup::Profile,
    SettingsGroup::Treatment,
    SettingsGroup::WhiteBalance,
    SettingsGroup::Light,
    SettingsGroup::ToneCurve,
    SettingsGroup::Color,
    SettingsGroup::ColorMixer,
    SettingsGroup::ColorGrading,
    SettingsGroup::Effects,
    SettingsGroup::Vignette,
    SettingsGroup::Grain,
    SettingsGroup::Detail,
    SettingsGroup::Optics,
    SettingsGroup::Calibration,
];

/// A look's name, how much of each improvement it has, and its other settings.
type Adattivo = (&'static str, &'static [(Cosa, f64)], &'static str);

/// Looks that work on what is in the photo: how much of each improvement, and what goes with it.
const ADATTIVI: [Adattivo; 6] = [
    (
        "Dramatic Sky",
        &[(Cosa::Cielo, 100.0)],
        r#"{"light":{"contrast":8.0}}"#,
    ),
    (
        "Epic Vista",
        &[(Cosa::Cielo, 75.0)],
        r#"{"light":{"shadows":22.0,"contrast":10.0},"color":{"vibrance":22.0}}"#,
    ),
    (
        "Subject Pop",
        &[(Cosa::Soggetto, 75.0), (Cosa::Sfondo, 60.0)],
        "{}",
    ),
    (
        "Natural Portrait",
        &[(Cosa::Viso, 40.0), (Cosa::Occhi, 35.0), (Cosa::Denti, 35.0)],
        "{}",
    ),
    (
        "Magazine Portrait",
        &[
            (Cosa::Viso, 70.0),
            (Cosa::Occhi, 65.0),
            (Cosa::Denti, 60.0),
            (Cosa::Labbra, 45.0),
            (Cosa::Capelli, 50.0),
            (Cosa::Sfondo, 45.0),
        ],
        r#"{"light":{"contrast":6.0}}"#,
    ),
    ("Quiet Background", &[(Cosa::Sfondo, 100.0)], "{}"),
];

/// The group of the looks that find what is in the photo.
pub const GRUPPO_ADATTIVI: &str = "Adaptive";

fn adattivi() -> impl Iterator<Item = Preset> {
    ADATTIVI.iter().map(|(nome, quanto, altro)| {
        let mut s = DevelopSettings::default();
        for (cosa, v) in *quanto {
            if let Some(i) = migliora::TUTTI.iter().position(|(c, _)| c == cosa) {
                migliora::metti(&mut s, i, intelligenti::da_cercare(*cosa));
                migliora::imposta(&mut s, i, *v);
            }
        }
        let id = format!("kroma.{}", lightcraft_engine::presets::slug(nome));
        let mut p = Preset::from_settings(&id, nome, GRUPPO_ADATTIVI, &s, &[SettingsGroup::Masks]);
        if let Ok(altro) = serde_json::from_str(altro) {
            lightcraft_develop::presets::deep_merge(&mut p.settings, &altro);
        }
        p
    })
}

/// The looks that find what is in the photo, then LightCraft's own (Warm Glow, Teal & Orange,
/// Faded Matte, High Contrast B&W…).
#[must_use]
pub fn predefiniti() -> Vec<Preset> {
    adattivi()
        .chain(lightcraft_engine::presets::builtin())
        .collect()
}

/// The masks of `s` that can be found on another photo, without where they are on this one.
fn trovabili(s: &DevelopSettings) -> Vec<Mask> {
    let mut v = s.masks.clone();
    v.retain(|m| {
        m.components.iter().all(|c| {
            matches!(c.shape, MaskShape::DepthRange { .. }) || Cosa::di(&c.shape).is_some()
        })
    });
    for c in v.iter_mut().flat_map(|m| &mut m.components) {
        match &mut c.shape {
            MaskShape::Prompt { seg, detail, .. } => {
                *seg = None;
                detail.clear();
            }
            MaskShape::DepthRange { depth, .. } => *depth = None,
            _ => {}
        }
    }
    v
}

/// The map of a blur that has yet to look at the photo: everything at the same distance.
fn da_misurare() -> SegMask {
    SegMask::from_logits(2, &[0.0; 4])
}

/// The part of `s` a preset or a copy takes, and the groups it is made of.
fn parte(s: &DevelopSettings) -> (DevelopSettings, Vec<SettingsGroup>) {
    let mut groups = GRUPPI.to_vec();
    let mut s = s.clone();
    s.masks = trovabili(&s);
    if !s.masks.is_empty() {
        groups.push(SettingsGroup::Masks);
    }
    // A blur by distance comes along, to measure the distances of the other photo: those of this
    // one stay here.
    if s.lens_blur.depth.is_some() {
        s.lens_blur.depth = Some(da_misurare());
        groups.push(SettingsGroup::LensBlur);
    }
    (s, groups)
}

/// A preset named `nome` from `s` (white balance included, as Lightroom's default).
#[must_use]
pub fn crea(nome: &str, s: &DevelopSettings) -> Preset {
    let id = format!("kroma.{}", lightcraft_engine::presets::slug(nome));
    let (s, mut groups) = parte(s);
    // A look should not carry the photo's white balance: it would tint every other photo.
    groups.retain(|g| *g != SettingsGroup::WhiteBalance);
    Preset::from_settings(&id, nome, "Kroma", &s, &groups)
}

/// `p` applied to a photo with settings `s`, at full strength. Its masks may still have to find
/// what they cover: see [`completa`].
#[must_use]
pub fn applica(p: &Preset, s: &DevelopSettings, foto: &Foto) -> DevelopSettings {
    let mut n = lightcraft_engine::presets::apply_preset_to_photo(p, s, None, 1.0, &foto.info);
    // One improvement of each kind: the one that came takes the place of the photo's own.
    let nuove = n.masks.len().min(s.masks.len());
    let venute: Vec<usize> = n.masks[nuove..]
        .iter()
        .filter_map(migliora::quale)
        .collect();
    let mut k = 0;
    n.masks.retain(|m| {
        k += 1;
        k > nuove || migliora::quale(m).is_none_or(|i| !venute.contains(&i))
    });
    n
}

/// Whether [`applica`] left masks that have to look at the photo.
#[must_use]
pub fn da_completare(nuove: &DevelopSettings, prima: &DevelopSettings) -> bool {
    intelligenti::da_ritrovare(nuove, prima)
}

/// Finds on `foto` what the masks that came with a preset cover. Slow: call it on a worker.
pub fn completa(nuove: &mut DevelopSettings, prima: &DevelopSettings, foto: &Foto) {
    intelligenti::ritrova(foto, nuove, prima);
}

/// Gives the masks of `nuove` that have yet to look at the photo what those of the same name in
/// `trovate` found on it.
pub fn riporta(nuove: &mut DevelopSettings, trovate: &DevelopSettings) {
    for c in nuove.masks.iter_mut().flat_map(|m| &mut m.components) {
        if let MaskShape::DepthRange {
            depth: d @ None, ..
        } = &mut c.shape
        {
            // (a photo has one map, whatever asked for it)
            *d = trovate
                .masks
                .iter()
                .flat_map(|m| &m.components)
                .find_map(|t| match &t.shape {
                    MaskShape::DepthRange { depth, .. } => depth.clone(),
                    _ => None,
                });
            continue;
        }
        let vuota =
            matches!(&c.shape, MaskShape::Prompt { seg: None, detail, .. } if detail.is_empty());
        let cosa = Cosa::di(&c.shape);
        let stessa = trovate
            .masks
            .iter()
            .flat_map(|m| &m.components)
            .rfind(|t| cosa.is_some() && Cosa::di(&t.shape) == cosa);
        if let Some(t) = stessa.filter(|_| vuota) {
            c.shape.clone_from(&t.shape);
        }
    }
    if nuove.lens_blur.depth == Some(da_misurare()) {
        nuove.lens_blur.clone_from(&trovate.lens_blur);
    }
}

/// `nuove` without the masks that have yet to look at the photo: what can be shown at once.
#[must_use]
pub fn subito(nuove: &DevelopSettings, prima: &DevelopSettings) -> DevelopSettings {
    let mut s = nuove.clone();
    s.masks.retain(|m| prima.masks.contains(m));
    if s.lens_blur.depth == Some(da_misurare()) {
        s.lens_blur.clone_from(&prima.lens_blur);
    }
    s
}

/// What Copy takes from a photo's settings.
#[must_use]
pub fn copia(s: &DevelopSettings) -> Preset {
    let (s, groups) = parte(s);
    Preset::from_settings("kroma.copia", "Copy", "Kroma", &s, &groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightcraft_develop::LensBlur;
    use std::sync::Arc;

    #[test]
    fn a_copied_blur_leaves_its_distances_behind() {
        let base = DevelopSettings::default();
        let mut s = base.clone();
        s.lens_blur = LensBlur {
            enabled: true,
            amount: 70.0,
            depth: Some(SegMask::from_logits(4, &[9.0; 16])),
            ..Default::default()
        };
        let foto = foto();
        let n = applica(&copia(&s), &base, &foto);
        assert_eq!(n.lens_blur.amount, 70.0);
        assert!(da_completare(&n, &base));
        assert_ne!(n.lens_blur.depth, s.lens_blur.depth);
        assert_eq!(subito(&n, &base).lens_blur, base.lens_blur);
        let (mut fatte, mut m) = (n.clone(), n);
        fatte.lens_blur.depth = s.lens_blur.depth;
        riporta(&mut m, &fatte);
        assert_eq!(m.lens_blur, fatte.lens_blur);
    }

    fn foto() -> Foto {
        Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(lightcraft_raster::Rgb32f {
                width: 4,
                height: 4,
                data: vec![[0.2; 3]; 16],
            }),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn copy_paste_carries_the_look_but_not_the_crop() {
        let f = foto();
        let mut a = DevelopSettings::default();
        a.light.exposure = 1.2;
        a.color.vibrance = 30.0;
        a.crop.geometry.angle = 5.0;
        let mut b = DevelopSettings::default();
        b.crop.geometry.angle = -3.0;
        let c = applica(&copia(&a), &b, &f);
        assert_eq!(c.light.exposure, 1.2);
        assert_eq!(c.color.vibrance, 30.0);
        assert_eq!(c.crop.geometry.angle, -3.0, "the crop is the photo's own");
    }

    #[test]
    fn built_ins_apply_and_user_presets_round_trip() {
        let f = foto();
        let base = DevelopSettings::default();
        let p = predefiniti();
        assert!(p.len() >= 10, "{} built-in presets", p.len());
        let bw = p
            .iter()
            .find(|p| p.name.contains("B&W"))
            .expect("a B&W preset");
        assert_eq!(
            applica(bw, &base, &f).treatment,
            lightcraft_develop::Treatment::Bw
        );
        let mut s = base.clone();
        s.light.contrast = 25.0;
        let mio = crea("Mio contrasto", &s);
        assert_eq!(applica(&mio, &base, &f).light.contrast, 25.0);
    }

    #[test]
    fn looks_find_the_subject_of_each_photo() {
        let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto");
        let apri = |n: &str| crate::carica(&d.join(n), 1200).expect("photo");
        let (volto, cielo) = (apri("astronauta.jpg"), apri("razzo.jpg"));
        let tutti = predefiniti();
        let trova = |n: &str| tutti.iter().find(|p| p.name == n).expect("preset").clone();
        let prende = |s: &DevelopSettings, i: usize| {
            let MaskShape::Prompt { seg, detail, .. } = &s.masks[i].components[0].shape else {
                panic!("not looked for");
            };
            let g = seg.as_ref().or(detail.first()).expect("looked for");
            let l = g.logits().expect("grid");
            l.iter().filter(|v| **v > 0.0).count() as f64 / l.len() as f64
        };
        let mut base = DevelopSettings::default();
        base.light.exposure = 0.7;
        base.light.contrast = 3.0;
        // On a photo it finds its sky, and leaves alone what it does not name.
        let p = trova("Dramatic Sky");
        let mut s = applica(&p, &base, &cielo);
        assert!(da_completare(&s, &base));
        assert!(subito(&s, &base).masks.is_empty());
        completa(&mut s, &base, &cielo);
        assert_eq!((s.light.exposure, s.light.contrast), (0.7, 8.0));
        assert!((0.2..0.9).contains(&prende(&s, 0)), "{}", prende(&s, 0));
        // Again: one sky, not two.
        assert_eq!(applica(&p, &s, &cielo).masks.len(), 1);
        // Copied to a photo without one, it takes nothing there.
        let c = copia(&s);
        assert!(serde_json::to_string(&c.settings).expect("text").len() < 40_000);
        let mut n = applica(&trova("Natural Portrait"), &base, &volto);
        completa(&mut n, &base, &volto);
        assert!(prende(&n, 0) > 0.0, "a face");
        // A mask drawn by hand stays on its photo.
        crate::maschere::aggiungi(
            &mut s,
            MaskShape::LuminanceRange {
                lo: 0.0,
                hi: 0.3,
                lo_feather: 0.0,
                hi_feather: 0.1,
            },
        );
        assert_eq!(applica(&copia(&s), &base, &volto).masks.len(), 1);
    }
}
