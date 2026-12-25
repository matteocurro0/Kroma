//! One-slider improvements of what is in the photo: the sky, the subject, a face's skin, eyes,
//! teeth. Each is a mask like the others, found on the photo and carrying its adjustments: it can
//! be opened with the masks tool and corrected there, and it is found again on the photos it is
//! copied to.

use crate::DevelopSettings;
use crate::intelligenti::{self, Cosa, Vista};
use crate::maschere::{self, Mask, MaskShape};

/// What there is to improve, in the order the interface shows it, with what a full slider does.
pub const TUTTI: [(Cosa, &[(&str, f64)]); 11] = [
    (
        Cosa::Cielo,
        &[
            ("mask.exposure", -0.3),
            ("mask.highlights", -45.0),
            ("mask.dehaze", 28.0),
            ("mask.saturation", 18.0),
            ("mask.clarity", 14.0),
        ],
    ),
    (
        Cosa::Soggetto,
        &[
            ("mask.exposure", 0.4),
            ("mask.shadows", 25.0),
            ("mask.clarity", 14.0),
            ("mask.texture", 10.0),
        ],
    ),
    (
        Cosa::Sfondo,
        &[
            ("mask.exposure", -0.6),
            ("mask.saturation", -22.0),
            ("mask.clarity", -12.0),
        ],
    ),
    (
        Cosa::Viso,
        &[
            ("mask.texture", -48.0),
            ("mask.clarity", -16.0),
            ("mask.exposure", 0.12),
            ("mask.shadows", 12.0),
        ],
    ),
    (
        Cosa::Occhi,
        &[
            ("mask.exposure", 0.55),
            ("mask.contrast", 14.0),
            ("mask.clarity", 28.0),
            ("mask.saturation", 14.0),
        ],
    ),
    (
        Cosa::Labbra,
        &[("mask.saturation", 32.0), ("mask.contrast", 12.0)],
    ),
    (
        Cosa::Denti,
        &[("mask.saturation", -62.0), ("mask.exposure", 0.35)],
    ),
    (
        Cosa::Capelli,
        &[
            ("mask.texture", 32.0),
            ("mask.clarity", 14.0),
            ("mask.shadows", 18.0),
            ("mask.highlights", 14.0),
        ],
    ),
    // In the air of the photo, by how far things are.
    (
        Cosa::Lontano,
        &[
            ("mask.dehaze", -62.0),
            ("mask.saturation", -24.0),
            ("mask.contrast", -22.0),
            ("mask.exposure", 0.25),
        ],
    ),
    (
        Cosa::Vicino,
        &[
            ("mask.exposure", 1.3),
            ("mask.shadows", 34.0),
            ("mask.contrast", 6.0),
        ],
    ),
    (
        Cosa::Lontano,
        &[("mask.exposure", 1.1), ("mask.shadows", 18.0)],
    ),
];

/// The improvements that are in the air: fog that grows with the distance, light on what is near
/// and on what is far.
pub const NEBBIA: usize = 8;
/// See [`NEBBIA`].
pub const LUCE_VICINA: usize = 9;
/// See [`NEBBIA`].
pub const LUCE_LONTANA: usize = 10;

/// What the masks made here are called, before what they are for.
const NOME: &str = "Enhance ";

fn nome(i: usize) -> String {
    let di = TUTTI.get(i).map_or("", |(c, _)| c.id());
    match i {
        NEBBIA => format!("{NOME}fog"),
        LUCE_VICINA | LUCE_LONTANA => format!("{NOME}light {di}"),
        _ => format!("{NOME}{di}"),
    }
}

/// Which improvement a mask is, by its place in [`TUTTI`].
#[must_use]
pub fn quale(m: &Mask) -> Option<usize> {
    m.name.strip_prefix(NOME)?;
    (0..TUTTI.len()).find(|i| nome(*i) == m.name)
}

/// How much improvement `i` is on, 0…100.
#[must_use]
pub fn valore(s: &DevelopSettings, i: usize) -> f64 {
    s.masks
        .iter()
        .find(|m| quale(m) == Some(i))
        .and_then(|m| maschere::valore(m, "mask.amount"))
        .unwrap_or(0.0)
}

/// Whether the place improvement `i` works on has been found on the photo already.
#[must_use]
pub fn trovato(s: &DevelopSettings, i: usize) -> bool {
    s.masks.iter().any(|m| quale(m) == Some(i))
}

/// Finds what improvement `i` works on. `None` when the photo has none.
#[must_use]
pub fn cerca(v: &Vista, i: usize) -> Option<MaskShape> {
    intelligenti::trova(v, TUTTI.get(i)?.0)
}

/// Puts improvement `i` on the photo, where `forma` says, at rest until [`imposta`].
pub fn metti(s: &mut DevelopSettings, i: usize, forma: MaskShape) {
    let Some((_, regole)) = TUTTI.get(i) else {
        return;
    };
    if trovato(s, i) {
        return;
    }
    let k = maschere::aggiungi(s, forma);
    let m = &mut s.masks[k];
    m.name = nome(i);
    for (id, v) in *regole {
        maschere::imposta(m, id, *v);
    }
    maschere::imposta(m, "mask.amount", 0.0);
}

/// Sets how much improvement `i` is on, 0…100. `false` when its place has yet to be found.
pub fn imposta(s: &mut DevelopSettings, i: usize, v: f64) -> bool {
    s.masks
        .iter_mut()
        .find(|m| quale(m) == Some(i))
        .is_some_and(|m| maschere::imposta(m, "mask.amount", v.clamp(0.0, 100.0)))
}

/// Takes the improvements left at zero off the photo.
pub fn togli(s: &mut DevelopSettings) {
    s.masks
        .retain(|m| quale(m).is_none() || m.adjust.amount > 0.0);
}

/// Takes all of them off the photo: those in the air ([`NEBBIA`] on), or the others.
pub fn togli_tutti(s: &mut DevelopSettings, aria: bool) {
    s.masks
        .retain(|m| quale(m).is_none_or(|i| (i >= NEBBIA) != aria));
}

/// Whether the photo has some of them ([`togli_tutti`]).
#[must_use]
pub fn ce_ne(s: &DevelopSettings, aria: bool) -> bool {
    s.masks
        .iter()
        .filter_map(quale)
        .any(|i| (i >= NEBBIA) == aria)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RenderRequest, StageCache};
    use std::path::Path;

    #[test]
    fn eyes_brighten_and_a_landscape_has_no_teeth() {
        let apri = |n: &str| {
            let p = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/foto")
                .join(n);
            crate::carica(&p, 1024).expect("opens")
        };
        let foto = apri("astronauta.jpg");
        let mut s = DevelopSettings::default();
        let v = intelligenti::vista(&foto, &s);
        let forma = cerca(&v, 4).expect("she has eyes");
        assert!(!imposta(&mut s, 4, 50.0), "nothing to set yet");
        metti(&mut s, 4, forma);
        assert_eq!(valore(&s, 4), 0.0);
        let luce = |s: &DevelopSettings| {
            let i = lightcraft_pipeline::render_cached(
                &foto.sorgente,
                &foto.info,
                s,
                &RenderRequest::fit(512, 512),
                &StageCache::default(),
            )
            .image;
            // Her left eye, and the wall beside her.
            let k = i.width as f64 / 512.0;
            let media = |x: f64, y: f64| {
                let mut t = 0;
                for dy in -3..=3 {
                    for dx in -6..=6 {
                        let (px, py) = ((x * k) as i32 + dx, (y * k) as i32 + dy);
                        let p = i.data[py as usize * i.width + px as usize];
                        t += i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
                    }
                }
                t / (3 * 91)
            };
            (media(204.0, 101.5), media(40.0, 60.0))
        };
        let prima = luce(&s);
        assert!(imposta(&mut s, 4, 100.0));
        let dopo = luce(&s);
        assert!(dopo.0 > prima.0 + 6, "{prima:?} then {dopo:?}");
        assert_eq!(prima.1, dopo.1, "only the eyes");
        imposta(&mut s, 4, 0.0);
        togli(&mut s);
        assert!(s.masks.is_empty());

        let razzo = apri("razzo.jpg");
        let v = intelligenti::vista(&razzo, &DevelopSettings::default());
        assert!(cerca(&v, 6).is_none(), "no teeth on a rocket");
        assert!(cerca(&v, 0).is_some(), "but a sky");
    }
}
