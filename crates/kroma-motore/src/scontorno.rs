//! The subject alone, on a transparent background: what an exported file keeps of the photo.
//! The subject is the one the masks find ([`crate::intelligenti`]), its edge follows the photo's,
//! and the colour of the background is taken off the pixels they share.

use crate::intelligenti::{self, Cosa};
use crate::{DevelopSettings, Foto, RenderRequest};
use lightcraft_develop::{Mask, MaskComponent};
use lightcraft_pipeline::{DeepSamples, MaskView, Overlay, Rendered};

/// How much the edge follows the photo's own: more, and a veil of the background stays around it.
const BORDO: f64 = 4.0;

/// How much of each pixel of the developed photo (`w` × `h`) is subject. An error when there is
/// none to be found.
pub(crate) fn soggetto(
    foto: &Foto,
    s: &DevelopSettings,
    w: usize,
    h: usize,
) -> Result<Vec<u8>, String> {
    let forma = intelligenti::trova(&intelligenti::vista(foto, s), Cosa::Soggetto)
        .ok_or("no subject to keep in this photo")?;
    // Framed like the photo; its adjustments do not count.
    let mut n = foto.impostazioni_iniziali();
    n.orientation = s.orientation;
    n.crop = s.crop;
    n.optics = s.optics;
    n.geometry = s.geometry.clone();
    n.masks = vec![Mask {
        id: 1,
        components: vec![MaskComponent {
            name: None,
            shape: forma,
            op: lightcraft_develop::MaskOp::Add,
            invert: false,
        }],
        refine: BORDO,
        ..Mask::default()
    }];
    let mut req = RenderRequest::exact(w, h);
    req.overlay = Overlay::Mask {
        id: 1,
        view: MaskView::WhiteOnBlack,
        color: [255; 3],
        opacity: 100,
    };
    let velo = crate::immagine(&foto.sorgente, &foto.info, &n, &req);
    if (velo.width, velo.height) != (w, h) {
        return Err("the subject's shape has another size".into());
    }
    let alfa: Vec<u8> = velo.data.iter().map(|p| netto(p[0])).collect();
    if alfa.iter().filter(|a| **a > 127).count() * 2000 < alfa.len() {
        return Err("no subject to keep in this photo".into());
    }
    Ok(alfa)
}

/// The faint veil far from the edge, on both sides of it, is nothing or all.
fn netto(a: u8) -> u8 {
    let t = ((f32::from(a) / 255.0 - 0.06) / 0.88).clamp(0.0, 1.0);
    (t * 255.0 + 0.5) as u8
}

/// The samples of `r` with `alfa` beside them: red, green, blue, how much.
pub(crate) enum Scontornata {
    /// 8 bits.
    Otto(Vec<u8>),
    /// 16 bits.
    Sedici(Vec<u16>),
}

/// Puts `alfa` in the developed picture.
pub(crate) fn applica(r: &Rendered, alfa: &[u8]) -> Scontornata {
    let (w, h) = (r.image.width, r.image.height);
    match r.deep.as_ref().map(|d| &d.samples) {
        Some(DeepSamples::U16(v)) => Scontornata::Sedici(pulisci(w, h, alfa, 257, |i| {
            [v[3 * i], v[3 * i + 1], v[3 * i + 2]].map(f32::from)
        })),
        _ => Scontornata::Otto(pulisci(w, h, alfa, 1, |i| {
            let p = r.image.data[i];
            [p[0], p[1], p[2]].map(f32::from)
        })),
    }
}

/// On the edge a pixel has some of the background's colour: there it takes the one of the
/// subject beside it, the more the less of it is subject.
fn pulisci<T: Copy + Default + TryFrom<u32>>(
    w: usize,
    h: usize,
    alfa: &[u8],
    unita: u32,
    px: impl Fn(usize) -> [f32; 3],
) -> Vec<T> {
    let n = |v: f32| T::try_from((v + 0.5) as u32).unwrap_or_default();
    let raggio = (w.max(h) as f32 / 260.0).max(4.0);
    let giro: Vec<(i64, i64)> = (0..40)
        .map(|k| {
            // A spiral: near ones and far ones in every direction.
            let (s, c) = (k as f32 * 2.399_963).sin_cos();
            let r = raggio * ((k as f32 + 0.5) / 40.0).sqrt();
            ((r * c).round() as i64, (r * s).round() as i64)
        })
        .collect();
    let mut out = vec![T::default(); w * h * 4];
    for (i, o) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let a = alfa[i];
        if a == 0 {
            continue;
        }
        let mut c = px(i);
        if a < 250 {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            let (mut somma, mut peso) = ([0f32; 3], 0f32);
            for (dx, dy) in &giro {
                let (qx, qy) = (x + dx, y + dy);
                if qx < 0 || qy < 0 || qx >= w as i64 || qy >= h as i64 {
                    continue;
                }
                let k = qy as usize * w + qx as usize;
                let p = (f32::from(alfa[k]) / 255.0).powi(6);
                if p > 0.01 {
                    let q = px(k);
                    for (s, v) in somma.iter_mut().zip(q) {
                        *s += p * v;
                    }
                    peso += p;
                }
            }
            if peso > 0.3 {
                let quanto = (1.0 - f32::from(a) / 255.0).min(1.0) * (peso / 2.0).min(1.0);
                for (v, s) in c.iter_mut().zip(somma) {
                    *v += (s / peso - *v) * quanto;
                }
            }
        }
        *o = [
            n(c[0]),
            n(c[1]),
            n(c[2]),
            T::try_from(u32::from(a) * unita).unwrap_or_default(),
        ];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_leaves_the_edge() {
        // A red disc on green, with a soft edge.
        let (w, h) = (200usize, 200usize);
        let quanto = |i: usize| {
            let d = ((i % w) as f32 - 100.0).hypot((i / w) as f32 - 100.0);
            ((62.0 - d) / 4.0).clamp(0.0, 1.0)
        };
        let alfa: Vec<u8> = (0..w * h).map(|i| (quanto(i) * 255.0) as u8).collect();
        let v: Vec<u8> = pulisci(w, h, &alfa, 1, |i| {
            [200.0 * quanto(i), 200.0 * (1.0 - quanto(i)), 20.0]
        });
        let mut orlo = 0;
        for (i, p) in v.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(p[3], alfa[i]);
            if p[3] == 0 {
                assert_eq!(*p, [0; 4]);
            } else if (40..200).contains(&p[3]) {
                orlo += 1;
                assert!(p[0] / 2 > p[1], "green on the edge: {p:?}");
            }
        }
        assert!(orlo > 100);
    }
}
