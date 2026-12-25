//! Taking a measure from the photo: the white balance eyedropper, automatic white balance and
//! which of the mixer's colours a spot belongs to, with LightCraft's own rules.

use crate::{DevelopSettings, Foto, WbMode};
use lightcraft_color::perceptual::{lab_to_lch, oklab_from_2020};
use lightcraft_geom::Point;
use lightcraft_pipeline::{geometry::Frame, local, mixer_stage};

/// Below this OkLab chroma a spot is a grey: it belongs to no colour of the mixer.
const CROMA_MINIMA: f32 = 0.012;

/// The mean of the 5 × 5 source pixels under the point (`x`, `y`) of the photo as shown with
/// `s` (fractions of the cropped, straightened picture).
fn campione(foto: &Foto, s: &DevelopSettings, x: f64, y: f64) -> [f32; 3] {
    let src = foto.sorgente.oriented(s.orientation);
    let cornice = Frame::with_lens(
        foto.sorgente.width,
        foto.sorgente.height,
        s,
        true,
        foto.info.lens.as_ref(),
    );
    // A unit output: fractions of the shown picture in, fractions of the oriented source out.
    let p = cornice
        .out_to_norm(1, 1)
        .apply(Point::new(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
    let p = cornice.norm_to_mask(p);
    let (cx, cy) = (
        (p.x * src.width as f64) as isize,
        (p.y * src.height as f64) as isize,
    );
    let mut somma = [0.0f32; 3];
    for dy in -2..=2 {
        for dx in -2..=2 {
            let c = src.get_clamped(cx + dx, cy + dy);
            for (a, v) in somma.iter_mut().zip(c) {
                *a += v / 25.0;
            }
        }
    }
    somma
}

fn bianco(s: &mut DevelopSettings, foto: &Foto, src: &crate::Rgb32f) {
    let (temp, tint) = lightcraft_pipeline::auto::auto_wb(src, &foto.info);
    local::normalize_wb(s, &foto.info);
    s.wb.mode = WbMode::Custom;
    s.wb.temp = temp.clamp(2000.0, 50000.0);
    s.wb.tint = tint.clamp(-150.0, 150.0);
}

/// The colour the photo's greys have, or `None` when it has next to none.
///
/// The mean of everything takes a blue sky or a lawn for a cast. This one starts from what the
/// camera called white and moves to the nearest crowd of almost grey spots, in narrowing steps
/// and never far from it: strong colours, blown and black areas do not count.
fn grigio(src: &crate::Rgb32f) -> Option<[f32; 3]> {
    const CAMPIONI: usize = 60_000;
    // How far from the camera's white, in OkLab, a spot still counts as a likely grey.
    const FIDUCIA: f32 = 0.03;
    // Every spot at the same brightness, as OkLab (a, b).
    let passo = (src.data.len() / CAMPIONI).max(1);
    let punti: Vec<([f32; 3], [f32; 2])> = src
        .data
        .iter()
        .step_by(passo)
        .filter_map(|c| {
            let luce = 0.2627 * c[0] + 0.678 * c[1] + 0.0593 * c[2];
            let massimo = c[0].max(c[1]).max(c[2]);
            if !(0.01..0.9).contains(&luce) || massimo > 0.95 || c.iter().any(|v| *v <= 0.0) {
                return None;
            }
            let n = c.map(|v| v * 0.18 / luce);
            let lab = oklab_from_2020(n);
            Some((n, [lab[1], lab[2]]))
        })
        .collect();
    let mut centro = [0.0f32; 2];
    let mut media = None;
    for raggio in [0.04f32, 0.03, 0.02, 0.02, 0.02] {
        let (mut peso, mut somma, mut ab) = (0.0f32, [0.0f32; 3], [0.0f32; 2]);
        for (c, p) in &punti {
            let d = (p[0] - centro[0]).powi(2) + (p[1] - centro[1]).powi(2);
            let dal_bianco = p[0] * p[0] + p[1] * p[1];
            let w = (-d / (2.0 * raggio * raggio) - dal_bianco / (2.0 * FIDUCIA * FIDUCIA)).exp();
            peso += w;
            for k in 0..3 {
                somma[k] += w * c[k];
            }
            ab[0] += w * p[0];
            ab[1] += w * p[1];
        }
        if peso < punti.len() as f32 * 0.02 || peso < 8.0 {
            return None;
        }
        centro = ab.map(|v| v / peso);
        media = Some(somma.map(|v| v / peso));
    }
    media
}

/// White balance measured on the photo's greys; the camera's own when there are none.
pub fn bianco_automatico(s: &mut DevelopSettings, foto: &Foto) {
    match grigio(&foto.sorgente) {
        Some(c) => bianco(s, foto, &crate::Rgb32f::filled(4, 4, c)),
        None => s.wb = DevelopSettings::default().wb,
    }
}

/// White balance that makes the spot (`x`, `y`) of the shown picture neutral.
pub fn bianco_da(s: &mut DevelopSettings, foto: &Foto, x: f64, y: f64) {
    let c = campione(foto, s, x, y);
    bianco(s, foto, &crate::Rgb32f::filled(4, 4, c));
}

/// The mixer colour (0 red … 7 magenta) that moves the spot (`x`, `y`) of the shown picture
/// most; `None` on a grey.
#[must_use]
pub fn colore_da(s: &DevelopSettings, foto: &Foto, x: f64, y: f64) -> Option<usize> {
    let c = campione(foto, s, x, y);
    let c = local::wb_matrix_for(&foto.info, s)
        .map_or(c, |m| m.map(|r| r[0] * c[0] + r[1] * c[1] + r[2] * c[2]));
    // The chroma of a colour grows with its brightness: judge it at a middle grey's.
    let luce = (0.2627 * c[0] + 0.678 * c[1] + 0.0593 * c[2]).max(1e-6);
    let [_, croma, tinta] = lab_to_lch(oklab_from_2020(c.map(|v| v.max(0.0) * 0.18 / luce)));
    if croma < CROMA_MINIMA {
        return None;
    }
    mixer_stage::band_weights(tinta)
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Four vertical stripes, linear Rec.2020: grey with a warm cast, red, green, blue.
    fn foto() -> Foto {
        let mut img = crate::Rgb32f::filled(80, 40, [0.0; 3]);
        for y in 0..40 {
            for x in 0..80 {
                img.data[y * 80 + x] = [
                    [0.30, 0.22, 0.14],
                    [0.30, 0.04, 0.02],
                    [0.06, 0.25, 0.04],
                    [0.03, 0.06, 0.40],
                ][x / 20];
            }
        }
        Foto {
            percorso: "prova.jpg".into(),
            nome: "prova.jpg".into(),
            sorgente: Arc::new(img),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn a_spot_names_its_colour_through_crop_and_flip() {
        let f = foto();
        let mut s = DevelopSettings::default();
        assert_eq!(colore_da(&s, &f, 0.375, 0.5), Some(0));
        assert_eq!(colore_da(&s, &f, 0.625, 0.5), Some(3));
        assert_eq!(colore_da(&s, &f, 0.875, 0.5), Some(5));
        // The right half only: its first quarter is now the green stripe.
        s.crop.geometry.rect.x0 = 0.5;
        assert_eq!(colore_da(&s, &f, 0.25, 0.5), Some(3));
        s.crop.geometry.rect.x0 = 0.0;
        crate::ritaglio::rifletti(&mut s);
        assert_eq!(colore_da(&s, &f, 0.125, 0.5), Some(5));
    }

    #[test]
    fn automatic_white_balance_looks_at_the_greys_and_not_at_the_sky() {
        let mut f = foto();
        // Three fifths of blue sky over greys with a slight warm cast.
        let mut img = crate::Rgb32f::filled(80, 80, [0.12, 0.22, 0.48]);
        for (i, c) in img.data[80 * 48..].iter_mut().enumerate() {
            let l = 0.5 + (i % 7) as f32 * 0.2;
            *c = [0.215 * l, 0.2 * l, 0.18 * l];
        }
        f.sorgente = Arc::new(img);
        let neutro = |s: &DevelopSettings| {
            let r = crate::sviluppa(&f, s, 80, 80, &crate::StageCache::default());
            let crate::Risultato::Pixel { immagine, .. } = r else {
                panic!("no window device here")
            };
            let p = immagine.data[70 * immagine.width + 40];
            i32::from(p[0]) - i32::from(p[2])
        };
        let mut s = DevelopSettings::default();
        assert!(neutro(&s) > 8, "the cast is there");
        bianco_automatico(&mut s, &f);
        assert!(neutro(&s).abs() <= 4, "{} {:?}", neutro(&s), s.wb);
    }

    #[test]
    fn the_eyedropper_makes_the_spot_neutral() {
        let f = foto();
        let mut s = DevelopSettings::default();
        bianco_da(&mut s, &f, 0.125, 0.5);
        assert_eq!(s.wb.mode, WbMode::Custom);
        assert_eq!(colore_da(&s, &f, 0.125, 0.5), None, "{:?}", s.wb);
        let r = crate::sviluppa(&f, &s, 80, 40, &crate::StageCache::default());
        let crate::Risultato::Pixel { immagine, .. } = r else {
            panic!("no window device here")
        };
        let p = immagine.data[20 * immagine.width + 8];
        let (a, b) = (p[..3].iter().min().unwrap(), p[..3].iter().max().unwrap());
        assert!(b - a <= 4, "{p:?}");
    }
}
