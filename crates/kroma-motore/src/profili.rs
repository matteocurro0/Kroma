//! Colour profiles: the base looks a photo's edit starts from, and small prints of a photo in
//! each of them to choose by eye.

use crate::{DevelopSettings, Foto, RenderRequest, Rgba8, StageCache};
use lightcraft_engine::presets::{PROFILES, profile_groups};
use std::sync::Arc;

/// The profiles as (id, index of the group), in the order they are shown.
#[must_use]
pub fn elenco() -> Vec<(&'static str, usize)> {
    let gruppi = profile_groups();
    PROFILES
        .iter()
        .map(|p| {
            let g = gruppi.iter().position(|g| *g == p.group).unwrap_or(0);
            (p.id, g)
        })
        .collect()
}

/// Whether the photo comes out in black and white, by its treatment or its profile.
#[must_use]
pub fn in_grigi(s: &DevelopSettings) -> bool {
    s.treatment == lightcraft_develop::Treatment::Bw
        || s.profile.id == "lc.mono"
        || s.profile.id.starts_with("lc.bw.")
}

/// The photo with a source just big enough for prints of `lato` pixels.
#[must_use]
pub fn ridotta(foto: &Foto, lato: usize) -> Foto {
    let o = &foto.sorgente;
    let f = (o.width.max(o.height) / lato.max(1)).max(1);
    if f == 1 {
        return foto.clone();
    }
    let (w, h) = ((o.width / f).max(1), (o.height / f).max(1));
    let n = (f * f) as f32;
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut s = [0.0f32; 3];
            for r in 0..f {
                let da = (y * f + r) * o.width + x * f;
                for p in &o.data[da..da + f] {
                    for k in 0..3 {
                        s[k] += p[k];
                    }
                }
            }
            data.push(s.map(|v| v / n));
        }
    }
    Foto {
        sorgente: Arc::new(crate::Rgb32f {
            width: w,
            height: h,
            data,
        }),
        pulita: None,
        ..foto.clone()
    }
}

/// `piccola` (from [`ridotta`]) with settings `s` in profile `id`, fitted within `lato`. What is
/// drawn on the photo is left out: too small to see, and slow.
#[must_use]
pub fn provino(piccola: &Foto, s: &DevelopSettings, id: &str, lato: usize) -> Rgba8 {
    let mut s = s.clone();
    s.masks.clear();
    s.spots.clear();
    s.profile.id = id.to_owned();
    s.profile.amount = 100.0;
    lightcraft_pipeline::render_cached(
        &piccola.sorgente,
        &piccola.info,
        &s,
        &RenderRequest::fit(lato, lato),
        &StageCache::default(),
    )
    .image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_gives_a_print_of_its_own() {
        let mut data = Vec::new();
        for y in 0..60 {
            for x in 0..90 {
                let (a, b) = (x as f32 / 90.0, y as f32 / 60.0);
                data.push([0.05 + 0.6 * a, 0.05 + 0.5 * b, 0.05 + 0.5 * (1.0 - a)]);
            }
        }
        let foto = Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(crate::Rgb32f {
                width: 90,
                height: 60,
                data,
            }),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        };
        let piccola = ridotta(&foto, 45);
        assert_eq!((piccola.sorgente.width, piccola.sorgente.height), (45, 30));
        let s = DevelopSettings::default();
        let stampe: Vec<_> = elenco()
            .iter()
            .map(|(id, _)| (*id, provino(&piccola, &s, id, 45).data))
            .collect();
        for (i, (a, pa)) in stampe.iter().enumerate() {
            for (b, pb) in &stampe[i + 1..] {
                assert_ne!(pa, pb, "{a} and {b} look the same");
            }
        }
        for (id, p) in &stampe {
            let mut s = DevelopSettings::default();
            s.profile.id = (*id).into();
            let grigia = p
                .iter()
                .all(|p| p[0].abs_diff(p[1]) < 3 && p[1].abs_diff(p[2]) < 3);
            // Sepia is a black and white with a tone.
            assert_eq!(grigia || *id == "lc.bw.sepia", in_grigi(&s), "{id}");
        }
    }
}
