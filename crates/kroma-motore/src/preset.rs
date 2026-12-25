//! Develop presets (LightCraft's built-in looks and the user's own) and copy/paste of
//! settings between photos. A preset or a copy is a partial settings object: applying it
//! changes only what it names.

use crate::{DevelopSettings, Foto};
pub use lightcraft_develop::presets::{Preset, SettingsGroup};

/// What a preset made from a photo, and a copy, carry: everything but what belongs to that
/// photo alone (its crop and turns, retouching spots, masks drawn on it, red eye).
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

/// LightCraft's built-in looks (Warm Glow, Teal & Orange, Faded Matte, High Contrast B&W…).
#[must_use]
pub fn predefiniti() -> Vec<Preset> {
    lightcraft_engine::presets::builtin()
}

/// A preset named `nome` from `s` (white balance included, as Lightroom's default).
#[must_use]
pub fn crea(nome: &str, s: &DevelopSettings) -> Preset {
    let id = format!("kroma.{}", lightcraft_engine::presets::slug(nome));
    let mut groups: Vec<SettingsGroup> = GRUPPI.to_vec();
    // A look should not carry the photo's white balance: it would tint every other photo.
    groups.retain(|g| *g != SettingsGroup::WhiteBalance);
    Preset::from_settings(&id, nome, "Kroma", s, &groups)
}

/// `p` applied to a photo with settings `s`, at full strength.
#[must_use]
pub fn applica(p: &Preset, s: &DevelopSettings, foto: &Foto) -> DevelopSettings {
    lightcraft_engine::presets::apply_preset_to_photo(p, s, None, 1.0, &foto.info)
}

/// What Copy takes from a photo's settings.
#[must_use]
pub fn copia(s: &DevelopSettings) -> Preset {
    Preset::from_settings("kroma.copia", "Copy", "Kroma", s, GRUPPI)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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
}
