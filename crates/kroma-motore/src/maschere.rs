//! Masks: where an adjustment acts. A mask is made of parts (brush, gradients, ranges of colour or
//! brightness), each added to the ones before, taken from them or crossed with them, and carries its
//! own adjustments. The calculation is LightCraft's; this is what an interface needs around it.

use crate::develop::controls::{ControlSpec, Section, Track};
use crate::intelligenti::Cosa;
use crate::{DevelopSettings, Foto, RenderRequest};
use lightcraft_color::perceptual::{oklab_from_2020, oklab_to_2020};

pub use crate::develop::{BrushStroke, LocalAdjustments, Mask, MaskComponent, MaskOp, MaskShape};
pub use lightcraft_geom::Point;

/// What a part of a mask is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    /// Painted strokes.
    Pennello,
    /// A straight gradient.
    Lineare,
    /// An ellipse.
    Radiale,
    /// The colours near some samples.
    Colore,
    /// A range of brightness.
    Luminanza,
    /// A range of distances.
    Distanza,
    /// The object under some touches.
    Oggetto,
    /// Something found by itself.
    Trovata(Cosa),
}

impl Tipo {
    /// Those drawn or measured by hand, in the order the interface shows them.
    pub const TUTTI: [Self; 5] = [
        Self::Pennello,
        Self::Lineare,
        Self::Radiale,
        Self::Colore,
        Self::Luminanza,
    ];

    /// The type of `forma`; `None` for those only an imported edit can have.
    #[must_use]
    pub fn di(forma: &MaskShape) -> Option<Self> {
        Some(match forma {
            MaskShape::Brush { .. } => Self::Pennello,
            MaskShape::Linear { .. } => Self::Lineare,
            MaskShape::Radial { .. } => Self::Radiale,
            MaskShape::ColorRange { .. } => Self::Colore,
            MaskShape::LuminanceRange { .. } => Self::Luminanza,
            MaskShape::DepthRange { .. } => Self::Distanza,
            MaskShape::Object { .. } => Self::Oggetto,
            f => Self::Trovata(Cosa::di(f)?),
        })
    }
}

/// Most colours one part keeps, as in Lightroom.
pub const CAMPIONI: usize = 5;

/// The brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Punta {
    /// Radius, in long edges.
    pub misura: f64,
    /// 0…100.
    pub sfumatura: f64,
    /// How much each pass lays down, 0…100.
    pub flusso: f64,
    /// The most a stroke reaches, 0…100.
    pub densita: f64,
    /// Stay within what looks like the point under the brush.
    pub automatica: bool,
}

/// The brush radius: smallest and largest.
pub const MISURA: (f64, f64) = (0.002, 0.25);

impl Default for Punta {
    fn default() -> Self {
        Self {
            misura: 0.04,
            sfumatura: 60.0,
            flusso: 100.0,
            densita: 100.0,
            automatica: false,
        }
    }
}

impl Punta {
    /// A stroke that starts at `p`.
    #[must_use]
    pub fn tratto(&self, p: Point, cancella: bool) -> BrushStroke {
        BrushStroke {
            points: vec![p],
            size: self.misura,
            feather: self.sfumatura,
            flow: self.flusso,
            density: self.densita,
            erase: cancella,
            auto_mask: self.automatica,
            pressure: Vec::new(),
        }
    }
}

fn parte(op: MaskOp, shape: MaskShape) -> MaskComponent {
    MaskComponent {
        name: None,
        op,
        invert: false,
        shape,
    }
}

/// Adds a mask made of `forma`, and says where it is in the list.
pub fn aggiungi(s: &mut DevelopSettings, forma: MaskShape) -> usize {
    let id = s.masks.iter().map(|m| m.id).max().unwrap_or(0) + 1;
    s.masks.push(Mask {
        id,
        name: format!("Mask {id}"),
        components: vec![parte(MaskOp::Add, forma)],
        ..Mask::default()
    });
    s.masks.len() - 1
}

/// Adds `forma` to a mask, and says which part it is.
pub fn aggiungi_parte(m: &mut Mask, op: MaskOp, forma: MaskShape) -> usize {
    m.components.push(parte(op, forma));
    m.components.len() - 1
}

/// Takes part `i` away. The part that becomes the first counts as added: with nothing before it,
/// it would have nothing to be taken from.
pub fn togli_parte(m: &mut Mask, i: usize) {
    if i < m.components.len() {
        m.components.remove(i);
    }
    if let Some(c) = m.components.first_mut() {
        c.op = MaskOp::Add;
    }
}

/// A copy of mask `i`, right after it.
pub fn duplica(s: &mut DevelopSettings, i: usize) -> Option<usize> {
    let id = s.masks.iter().map(|m| m.id).max()? + 1;
    let copia = Mask {
        id,
        name: format!("Mask {id}"),
        ..s.masks.get(i)?.clone()
    };
    s.masks.insert(i + 1, copia);
    Some(i + 1)
}

const fn regola(id: &'static str, label: &'static str, min: f64, max: f64) -> ControlSpec {
    ControlSpec {
        id,
        label,
        section: Section::Effects,
        min,
        max,
        default: 0.0,
        step: 1.0,
        decimals: 0,
        track: Track::Plain,
    }
}

/// The adjustments a mask can carry.
pub const REGOLE: &[ControlSpec] = &[
    ControlSpec {
        step: 0.01,
        decimals: 2,
        ..regola("mask.exposure", "Exposure", -4.0, 4.0)
    },
    regola("mask.contrast", "Contrast", -100.0, 100.0),
    regola("mask.highlights", "Highlights", -100.0, 100.0),
    regola("mask.shadows", "Shadows", -100.0, 100.0),
    regola("mask.whites", "Whites", -100.0, 100.0),
    regola("mask.blacks", "Blacks", -100.0, 100.0),
    regola("mask.temp", "Temp", -100.0, 100.0),
    regola("mask.tint", "Tint", -100.0, 100.0),
    regola("mask.hue", "Hue", -100.0, 100.0),
    regola("mask.saturation", "Saturation", -100.0, 100.0),
    regola("mask.color_hue", "Color", 0.0, 360.0),
    regola("mask.color_sat", "Color", 0.0, 100.0),
    regola("mask.texture", "Texture", -100.0, 100.0),
    regola("mask.clarity", "Clarity", -100.0, 100.0),
    regola("mask.dehaze", "Dehaze", -100.0, 100.0),
    regola("mask.sharpness", "Sharpness", -100.0, 100.0),
    regola("mask.noise", "Noise", -100.0, 100.0),
    regola("mask.moire", "Moire", -100.0, 100.0),
    // Lightroom's scale; below zero there is nothing to do.
    regola("mask.defringe", "Defringe", 0.0, 100.0),
    ControlSpec {
        default: 100.0,
        ..regola("mask.amount", "Amount", 0.0, 200.0)
    },
    regola("mask.refine", "Refine edges", 0.0, 100.0),
];

/// The range of adjustment `id`.
#[must_use]
pub fn specifica(id: &str) -> Option<&'static ControlSpec> {
    REGOLE.iter().find(|r| r.id == id)
}

fn campo<'a>(m: &'a mut Mask, id: &str) -> Option<&'a mut f64> {
    let a = &mut m.adjust;
    Some(match id {
        "mask.exposure" => &mut a.exposure,
        "mask.contrast" => &mut a.contrast,
        "mask.highlights" => &mut a.highlights,
        "mask.shadows" => &mut a.shadows,
        "mask.whites" => &mut a.whites,
        "mask.blacks" => &mut a.blacks,
        "mask.temp" => &mut a.temp,
        "mask.tint" => &mut a.tint,
        "mask.hue" => &mut a.hue,
        "mask.saturation" => &mut a.saturation,
        "mask.color_hue" => &mut a.color_hue,
        "mask.color_sat" => &mut a.color_sat,
        "mask.texture" => &mut a.texture,
        "mask.clarity" => &mut a.clarity,
        "mask.dehaze" => &mut a.dehaze,
        "mask.sharpness" => &mut a.sharpness,
        "mask.noise" => &mut a.noise,
        "mask.moire" => &mut a.moire,
        "mask.defringe" => &mut a.defringe,
        "mask.amount" => &mut a.amount,
        "mask.refine" => &mut m.refine,
        _ => return None,
    })
}

/// The value of adjustment `id` in `m`.
#[must_use]
pub fn valore(m: &Mask, id: &str) -> Option<f64> {
    // The one list of fields is `campo`; a mask's adjustments are a handful of numbers to copy.
    let mut solo = Mask {
        adjust: m.adjust,
        refine: m.refine,
        ..Mask::default()
    };
    campo(&mut solo, id).copied()
}

/// Sets adjustment `id` of `m`, within its range. `false` for unknown ids.
pub fn imposta(m: &mut Mask, id: &str, v: f64) -> bool {
    let (Some(spec), Some(c)) = (specifica(id), campo(m, id)) else {
        return false;
    };
    *c = spec.clamp(v);
    true
}

/// Whether the mask does nothing yet: every adjustment at rest.
#[must_use]
pub fn neutra(m: &Mask) -> bool {
    m.adjust
        == LocalAdjustments {
            amount: m.adjust.amount,
            ..LocalAdjustments::default()
        }
}

/// What is under a point of the shown photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Campione {
    /// For a colour range: OkLab, as LightCraft compares it.
    pub colore: [f64; 3],
    /// For a brightness range: 0…1 over the twelve stops from −8 to +4.
    pub luminanza: f64,
}

/// Samples the developed photo at (`x`, `y`), fractions of the shown picture. Reads a reduced
/// render: a few tens of milliseconds.
#[must_use]
pub fn campiona(foto: &Foto, s: &DevelopSettings, x: f64, y: f64) -> Option<Campione> {
    let q = crate::inquadratura::Inquadratura::nuova(foto, s);
    let req = RenderRequest::fit(700, 700);
    let colore = lightcraft_pipeline::color_range_sample(
        &foto.sorgente,
        &foto.info,
        s,
        &req,
        q.a_macchie(x, y),
    )?;
    // The sample is of the picture squeezed under 1 (`v / (1 + v)`): undone, it is light again.
    let rgb = oklab_to_2020(colore.map(|v| v as f32)).map(|v| {
        let v = f64::from(v).clamp(0.0, 0.9995);
        v / (1.0 - v)
    });
    let l = 0.2627 * rgb[0] + 0.678 * rgb[1] + 0.0593 * rgb[2];
    Some(Campione {
        colore,
        luminanza: ((l.max(1e-6).log2() + 8.0) / 12.0).clamp(0.0, 1.0),
    })
}

/// A sampled colour as the screen shows it (sRGB).
#[must_use]
pub fn in_srgb(colore: [f64; 3]) -> [u8; 3] {
    let c = oklab_to_2020(colore.map(|v| v as f32));
    let v = c.map(|v| {
        let v = f64::from(v).clamp(0.0, 0.9995);
        // Out of the squeeze, then white where the photo clips.
        (v / (1.0 - v)).min(1.0)
    });
    // Rec.2020 to Rec.709.
    let m = [
        [1.6605, -0.5876, -0.0728],
        [-0.1246, 1.1329, -0.0083],
        [-0.0182, -0.1006, 1.1187],
    ];
    m.map(|r| {
        let l = (r[0] * v[0] + r[1] * v[1] + r[2] * v[2]).clamp(0.0, 1.0);
        lightcraft_color::transfer::encode_srgb8(l as f32)
    })
}

/// The OkLab colour a linear Rec.2020 one is sampled as.
#[must_use]
pub fn da_2020(c: [f32; 3]) -> [f64; 3] {
    oklab_from_2020(c.map(|v| v / (1.0 + v))).map(f64::from)
}

/// The brightness range around a sample: what is near it whole, the rest fading out.
#[must_use]
pub fn attorno(luminanza: f64) -> MaskShape {
    let (lo, hi) = ((luminanza - 0.05).max(0.0), (luminanza + 0.05).min(1.0));
    MaskShape::LuminanceRange {
        lo,
        hi,
        lo_feather: 0.08_f64.min(lo),
        hi_feather: 0.08_f64.min(1.0 - hi),
    }
}

/// The distances around `vicinanza` (0 the farthest, 1 the nearest), by the map `mappa`.
#[must_use]
pub fn a_distanza(vicinanza: f64, mappa: Option<lightcraft_develop::SegMask>) -> MaskShape {
    let (lo, hi) = ((vicinanza - 0.08).max(0.0), (vicinanza + 0.08).min(1.0));
    MaskShape::DepthRange {
        lo,
        hi,
        feather: 0.1_f64.min(lo),
        hi_feather: 0.1_f64.min(1.0 - hi),
        depth: mappa,
    }
}

/// Paints: adds `p` to the stroke being drawn when it is far enough from the last point to matter.
pub fn continua(t: &mut BrushStroke, p: Point) -> bool {
    let lontano = t
        .points
        .last()
        .is_none_or(|u| (u.x - p.x).hypot(u.y - p.y) > t.size * 0.08);
    if lontano {
        t.points.push(p);
    }
    lontano
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uniforme(v: f32) -> Foto {
        Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: std::sync::Arc::new(crate::Rgb32f {
                width: 64,
                height: 48,
                data: vec![[v; 3]; 64 * 48],
            }),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn every_adjustment_reads_back_what_was_set() {
        let mut m = Mask::default();
        for r in REGOLE {
            assert_eq!(valore(&m, r.id), Some(r.default), "{}", r.id);
            assert!(imposta(&mut m, r.id, r.max + 1.0));
            assert_eq!(valore(&m, r.id), Some(r.max), "{}", r.id);
        }
        assert!(!imposta(&mut m, "mask.nothing", 1.0));
        assert!(!neutra(&m));
        assert!(neutra(&Mask {
            refine: 20.0,
            ..Mask::default()
        }));
    }

    #[test]
    fn a_new_first_part_is_always_added() {
        let mut s = DevelopSettings::default();
        let i = aggiungi(&mut s, attorno(0.5));
        let m = &mut s.masks[i];
        aggiungi_parte(m, MaskOp::Subtract, attorno(0.2));
        togli_parte(m, 0);
        assert_eq!(m.components.len(), 1);
        assert_eq!(m.components[0].op, MaskOp::Add);
        let j = duplica(&mut s, 0).expect("a mask");
        assert_eq!((j, s.masks[1].id), (1, 2));
    }

    #[test]
    fn a_grey_sample_gives_back_its_light() {
        // Middle grey is 0.18: two and a half stops under white.
        let foto = uniforme(0.18);
        let c = campiona(&foto, &DevelopSettings::default(), 0.5, 0.5).expect("inside");
        assert!((c.luminanza - (0.18f64.log2() + 8.0) / 12.0).abs() < 0.01);
        let [r, g, b] = in_srgb(c.colore);
        assert!((117..=120).contains(&g) && r.abs_diff(g) < 2 && b.abs_diff(g) < 2);
    }
}
