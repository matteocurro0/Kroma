//! Colours that go together: which harmony's main colour suits a photo best, and how a hue looks.
//! The harmony itself is applied by `lightcraft-pipeline` and `lightcraft-gpu`.

use crate::develop::Harmony;
use crate::{DevelopSettings, Foto, RenderRequest};
use lightcraft_color::perceptual::{oklab_from_2020, oklab_to_2020};
use lightcraft_color::transfer::{decode_srgb8, encode_srgb8};

/// Linear sRGB in linear Rec.2020, and back.
const A_2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];
const DA_2020: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_850],
    [-0.124_550, 1.132_900, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_730],
];

fn per(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// The sRGB colour at an Oklab hue (degrees), chroma and lightness.
#[must_use]
pub fn tinta(gradi: f32, croma: f32, luce: f32) -> [u8; 3] {
    let h = gradi.to_radians();
    let c = oklab_to_2020([luce, croma * h.cos(), croma * h.sin()]);
    per(&DA_2020, c).map(encode_srgb8)
}

/// Hues are weighed every these many degrees.
const PASSO: usize = 5;
const FETTE: usize = 360 / PASSO;

/// The main colour (degrees) that `schema` ([`Harmony::SCHEMES`]) has to have to change `foto`,
/// edited as `s`, the least: the one nearest to the colours it is already made of. `None` for a
/// photo with no colours to speak of.
#[must_use]
pub fn dalla_foto(foto: &Foto, s: &DevelopSettings, schema: usize) -> Option<f64> {
    let mut s = s.clone();
    s.harmony = Harmony::default();
    s.hdr.enabled = false;
    let img = crate::sulla_cpu(foto, &s, &RenderRequest::fit(192, 192));
    let mut pesi = [0f32; FETTE];
    for p in &img.data {
        let lab = oklab_from_2020(per(&A_2020, [p[0], p[1], p[2]].map(decode_srgb8)));
        let croma = lab[1].hypot(lab[2]);
        // Near greys have a hue by chance.
        if croma > 0.025 {
            let h = lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0);
            pesi[(h / PASSO as f32) as usize % FETTE] += croma;
        }
    }
    let tutto: f32 = pesi.iter().sum();
    if tutto < img.data.len() as f32 * 0.002 {
        return None;
    }
    let assi = Harmony::SCHEMES.get(schema)?;
    let voto = |h: usize| -> f32 {
        let vicino = |fetta: usize, asse: f32| {
            let d = (fetta as f32 - h as f32) * PASSO as f32 - asse;
            (4.0 * (d.to_radians().cos() - 1.0)).exp()
        };
        // The main colour is the one most of the photo has.
        pesi.iter()
            .enumerate()
            .map(|(i, p)| {
                let k = assi.iter().map(|a| vicino(i, *a)).fold(0.0, f32::max);
                p * (k + 0.5 * vicino(i, 0.0))
            })
            .sum()
    };
    let h = (0..FETTE).max_by(|a, b| voto(*a).total_cmp(&voto(*b)))?;
    Some((h * PASSO + PASSO / 2) as f64 % 360.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_colour_is_the_photo_s() {
        let prova = |colori: [[u8; 3]; 2], schema: usize| {
            let foto = Foto {
                percorso: "a.jpg".into(),
                nome: "a.jpg".into(),
                sorgente: std::sync::Arc::new(crate::Rgb32f {
                    width: 90,
                    height: 60,
                    data: (0..90 * 60)
                        .map(|i| {
                            let c = colori[usize::from(i % 90 >= 60)];
                            per(&A_2020, c.map(decode_srgb8))
                        })
                        .collect(),
                }),
                info: crate::SourceInfo::default(),
                meta: crate::Metadati::default(),
                profilo: String::new(),
                pulita: None,
            };
            dalla_foto(&foto, &DevelopSettings::default(), schema)
        };
        let vicino = |a: Option<f64>, b: f64| {
            let d = (a.expect("coloured") - b + 540.0).rem_euclid(360.0) - 180.0;
            assert!(d.abs() < 22.0, "{a:?} is not {b}");
        };
        // Orange (Oklab 55°) for two thirds, blue (255°) for the rest.
        let (arancio, blu) = (tinta(55.0, 0.12, 0.7), tinta(255.0, 0.12, 0.6));
        vicino(prova([arancio, blu], 0), 55.0);
        vicino(prova([blu, arancio], 0), 255.0);
        assert_eq!(prova([[120; 3], [60; 3]], 0), None);
    }
}
