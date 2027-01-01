//! What LightCraft works out by looking at the photo (tone, perspective) and the tools that start
//! from a spot of it: a colour to change on its own, and where the background blur is in focus.

use crate::develop::{FocusArea, FocusShape, PointColor, Treatment, Upright};
use crate::inquadratura::Inquadratura;
use crate::{DevelopSettings, Foto, controls};
use lightcraft_color::perceptual::oklab_to_2020;
use lightcraft_geom::Point;
use lightcraft_pipeline::colorops::{ColorInput, sample};

/// Colours that can be changed on their own in one photo.
pub const PUNTI: usize = 8;

/// The size of the fixed focus shape: percent of its usual one.
pub const FUOCO_MISURA: controls::ControlSpec = controls::ControlSpec {
    id: "fuoco.misura",
    label: "Focus size",
    section: controls::Section::LensBlur,
    min: 20.0,
    max: 300.0,
    default: 100.0,
    step: 1.0,
    decimals: 0,
    track: controls::Track::Plain,
};

/// Light and colour strength as the photo asks for; the grey mix too, on a black and white one.
pub fn tono(s: &mut DevelopSettings, foto: &Foto) {
    let t = lightcraft_pipeline::auto::auto_tone(&foto.sorgente, &foto.info, s);
    for (id, v) in [
        ("light.exposure", t.exposure),
        ("light.contrast", t.contrast),
        ("light.highlights", t.highlights),
        ("light.shadows", t.shadows),
        ("light.whites", t.whites),
        ("light.blacks", t.blacks),
        ("color.vibrance", t.vibrance),
        ("color.saturation", t.saturation),
    ] {
        controls::set(s, id, v);
    }
    if s.treatment == Treatment::Bw {
        let mix = lightcraft_pipeline::auto::auto_bw_mix(&foto.sorgente, &foto.info, s);
        let bande = [
            "red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta",
        ];
        for (b, v) in bande.iter().zip(mix) {
            controls::set(s, &format!("bw.{b}"), v);
        }
    }
}

/// Lines that can be drawn along what should be upright or level.
pub const GUIDE: usize = 4;

/// The perspective corrections, in the panel's order.
const MODI: [Upright; 6] = [
    Upright::Off,
    Upright::Auto,
    Upright::Level,
    Upright::Vertical,
    Upright::Full,
    Upright::Guided,
];

/// Straightens the photo's lines: 0 not at all, 1 automatic, 2 the horizon, 3 the verticals too,
/// 4 both directions, 5 by the lines drawn. `false` when the photo has no lines to go by.
pub fn raddrizza(s: &mut DevelopSettings, foto: &Foto, modo: usize) -> bool {
    use lightcraft_pipeline::upright::{analyze_source, shortfall, solve};
    let modo = MODI.get(modo).copied().unwrap_or(Upright::Off);
    let (t, trovata) = if matches!(modo, Upright::Off | Upright::Guided) {
        (None, true)
    } else {
        let a = analyze_source(&foto.sorgente, &foto.info, s);
        (Some(solve(modo, &a)), shortfall(modo, &a).is_none())
    };
    s.geometry.upright = modo;
    s.geometry.upright_transform = t;
    trovata
}

/// Which of [`raddrizza`]'s corrections is on.
#[must_use]
pub fn raddrizzata(s: &DevelopSettings) -> usize {
    MODI.iter()
        .position(|m| *m == s.geometry.upright)
        .unwrap_or(0)
}

/// Whether a correction was asked for on another photo and this one's lines are still to be found.
#[must_use]
pub fn da_raddrizzare(s: &DevelopSettings) -> bool {
    !matches!(s.geometry.upright, Upright::Off | Upright::Guided)
        && s.geometry.upright_transform.is_none()
}

/// How many lines are drawn.
#[must_use]
pub fn quante_guide(s: &DevelopSettings) -> usize {
    if s.geometry.upright == Upright::Guided {
        s.geometry.guides.len().min(GUIDE)
    } else {
        0
    }
}

/// The lines drawn, as `q` shows them.
#[must_use]
pub fn guide(s: &DevelopSettings, q: &Inquadratura) -> Vec<[(f64, f64); 2]> {
    s.geometry.guides[..quante_guide(s)]
        .iter()
        .map(|(a, b)| [q.da_dritta(*a), q.da_dritta(*b)])
        .collect()
}

/// Puts a line between two shown points, in place of `quale` or as a new one, and turns the photo
/// by it. Which line it is; `None` when there are too many.
pub fn metti_guida(
    s: &mut DevelopSettings,
    q: &Inquadratura,
    quale: Option<usize>,
    a: (f64, f64),
    b: (f64, f64),
) -> Option<usize> {
    let g = &mut s.geometry;
    if g.upright != Upright::Guided {
        g.upright = Upright::Guided;
        g.upright_transform = None;
        g.guides.clear();
    }
    let linea = (q.a_dritta(a.0, a.1), q.a_dritta(b.0, b.1));
    // Straightened, the photo leaves empty corners: they are cut away.
    g.constrain_crop = true;
    match quale {
        Some(i) if i < g.guides.len() => {
            g.guides[i] = linea;
            Some(i)
        }
        _ if g.guides.len() < GUIDE => {
            g.guides.push(linea);
            Some(g.guides.len() - 1)
        }
        _ => None,
    }
}

/// Takes away a line, or the last one.
pub fn togli_guida(s: &mut DevelopSettings, quale: Option<usize>) {
    let g = &mut s.geometry.guides;
    match quale {
        Some(i) if i < g.len() => {
            g.remove(i);
        }
        _ => {
            g.pop();
        }
    }
}

/// Adds the colour at (`x`, `y`) of the shown picture to those changed on their own, and says
/// which it is; one picked already is chosen again.
pub fn pizzica(s: &mut DevelopSettings, foto: &Foto, x: f64, y: f64) -> Option<usize> {
    let p = Inquadratura::nuova(foto, s).a_macchie(x, y);
    let [l, c, h] = sample(&foto.sorgente, &foto.info, s, p, ColorInput::Point).ok()?;
    let nuovo = PointColor {
        lum: f64::from(l),
        chroma: f64::from(c),
        hue: f64::from(h).to_degrees().rem_euclid(360.0),
        ..PointColor::default()
    };
    if s.point_colors.len() >= PUNTI {
        return None;
    }
    s.point_colors.push(nuovo);
    Some(s.point_colors.len() - 1)
}

/// A picked colour as the screen shows it, moved by its own controls or not (sRGB).
#[must_use]
pub fn tinta(p: &PointColor, mosso: bool) -> [u8; 3] {
    let (dh, ks, dl) = if mosso {
        (
            (p.hue_shift * 0.005).to_degrees(),
            1.0 + p.sat_shift / 100.0,
            p.lum_shift * 0.002,
        )
    } else {
        (0.0, 1.0, 0.0)
    };
    let h = (p.hue + dh).to_radians();
    let c = (p.chroma * ks).max(0.0);
    let lab = [
        (p.lum + dl).clamp(0.0, 1.0) as f32,
        (c * h.cos()) as f32,
        (c * h.sin()) as f32,
    ];
    let rgb = oklab_to_2020(lab).map(|v| f64::from(v.max(0.0)));
    let m = [
        [1.6605, -0.5876, -0.0728],
        [-0.1246, 1.1329, -0.0083],
        [-0.0182, -0.1006, 1.1187],
    ];
    m.map(|r| {
        let l = (r[0] * rgb[0] + r[1] * rgb[1] + r[2] * rgb[2]).clamp(0.0, 1.0);
        lightcraft_color::transfer::encode_srgb8(l as f32)
    })
}

/// What stays sharp: 0 what is at a distance, 1 the subject (or a mask), 2 a circle, 3 a wide
/// oval, 4 a tall one.
#[must_use]
pub fn fuoco(s: &DevelopSettings) -> usize {
    let b = &s.lens_blur;
    match b.shape {
        _ if b.depth.is_some() => 0,
        _ if b.focus_mask.is_some() => 1,
        // (a blur made before there were distances follows the subject)
        FocusShape::Auto => usize::from(b.amount > 0.0),
        FocusShape::Round => 2,
        FocusShape::Wide => 3,
        FocusShape::Tall => 4,
    }
}

/// Keeps a shape sharp (see [`fuoco`]) where it was; 0 and 1 leave the choice to what is found.
pub fn metti_fuoco(s: &mut DevelopSettings, su: usize) {
    let misura = misura(s);
    let centro = s.lens_blur.area.map(|a| a.center);
    lascia(s);
    s.lens_blur.area = None;
    s.lens_blur.depth = None;
    s.lens_blur.shape = match su {
        2 => FocusShape::Round,
        3 => FocusShape::Wide,
        4 => FocusShape::Tall,
        _ => FocusShape::Auto,
    };
    if let Some(c) = centro {
        area(s, Some(c), misura);
    }
}

/// Lets go of the mask kept sharp: it goes too, unless it was given something else to do.
pub fn lascia(s: &mut DevelopSettings) {
    if let Some(id) = s.lens_blur.focus_mask.take() {
        s.masks
            .retain(|m| m.id != id || !crate::maschere::neutra(m));
    }
}

/// Keeps `forma` sharp: a mask of the photo with nothing else to do.
pub fn fuoco_su(s: &mut DevelopSettings, forma: crate::maschere::MaskShape) {
    lascia(s);
    s.lens_blur.shape = FocusShape::Auto;
    s.lens_blur.area = None;
    s.lens_blur.depth = None;
    let i = crate::maschere::aggiungi(s, forma);
    s.lens_blur.focus_mask = Some(s.masks[i].id);
}

/// No blur, as before it was asked for.
pub fn togli_sfocatura(s: &mut DevelopSettings, iniziali: &DevelopSettings) {
    lascia(s);
    s.lens_blur = iniziali.lens_blur.clone();
}

/// Where the focus shape is shown: its middle in fractions of the picture, its radii in
/// fractions of the picture's width. `None` when a subject is in focus instead.
#[must_use]
pub fn dove_fuoco(s: &DevelopSettings, foto: &Foto) -> Option<(f64, f64, f64, f64)> {
    let a = s.lens_blur.focus_area(mezzo(s))?;
    let q = Inquadratura::nuova(foto, s);
    let (x, y) = q.da_maschere(a.center);
    Some((x, y, q.larghezza(a.rx), q.larghezza(a.ry)))
}

fn mezzo(s: &DevelopSettings) -> Point {
    let r = s.crop.geometry.rect;
    Point::new((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

fn area(s: &mut DevelopSettings, centro: Option<Point>, misura: f64) {
    let Some((rx, ry)) = s.lens_blur.shape.radii() else {
        return;
    };
    let ora = s.lens_blur.focus_area(mezzo(s)).map(|a| a.center);
    let k = misura / 100.0;
    s.lens_blur.area = Some(
        FocusArea {
            center: centro.or(ora).unwrap_or_else(|| mezzo(s)),
            rx: rx * k,
            ry: ry * k,
        }
        .sanitized(),
    );
}

/// The focus shape's size, percent of its usual one.
#[must_use]
pub fn misura(s: &DevelopSettings) -> f64 {
    match (s.lens_blur.area, s.lens_blur.shape.radii()) {
        (Some(a), Some((rx, _))) => (a.rx / rx * 100.0).round(),
        _ => FUOCO_MISURA.default,
    }
}

/// Sets [`misura`].
pub fn imposta_misura(s: &mut DevelopSettings, v: f64) {
    area(s, None, FUOCO_MISURA.clamp(v));
}

/// Puts the focus shape around (`x`, `y`) of the shown picture; a circle, when there was none.
pub fn fuoco_qui(s: &mut DevelopSettings, foto: &Foto, x: f64, y: f64) {
    let p = Inquadratura::nuova(foto, s).a_maschere(x, y);
    if fuoco(s) < 2 {
        metti_fuoco(s, 2);
    }
    let m = misura(s);
    area(s, Some(p), m);
}

#[cfg(test)]
mod prove {
    use super::*;
    use std::sync::Arc;

    fn foto(px: impl Fn(usize, usize) -> [f32; 3]) -> Foto {
        let mut img = crate::Rgb32f::filled(120, 80, [0.0; 3]);
        for y in 0..80 {
            for x in 0..120 {
                img.data[y * 120 + x] = px(x, y);
            }
        }
        Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(img),
            info: crate::SourceInfo::default(),
            meta: lightcraft_meta::Metadata::default(),
            profilo: String::new(),
            pulita: None,
        }
    }

    #[test]
    fn a_dark_photo_is_brightened() {
        let f = foto(|x, _| [0.01 + x as f32 * 0.0002; 3]);
        let mut s = DevelopSettings::default();
        tono(&mut s, &f);
        assert!(s.light.exposure > 0.3, "{}", s.light.exposure);
    }

    #[test]
    fn a_picked_colour_moves_alone() {
        let f = foto(|x, _| {
            if x < 60 {
                [0.4, 0.15, 0.04]
            } else {
                [0.03, 0.06, 0.35]
            }
        });
        let mut s = DevelopSettings::default();
        let i = pizzica(&mut s, &f, 0.2, 0.5).expect("a colour");
        let prima = crate::sulla_cpu(&f, &s, &crate::RenderRequest::fit(120, 80));
        assert!(controls::set(
            &mut s,
            &format!("pointColor.{i}.hueShift"),
            80.0
        ));
        let dopo = crate::sulla_cpu(&f, &s, &crate::RenderRequest::fit(120, 80));
        let px = |r: &crate::Rgba8, x: usize| r.data[40 * 120 + x];
        assert!(px(&prima, 20)[1].abs_diff(px(&dopo, 20)[1]) > 10);
        assert_eq!(px(&prima, 100), px(&dopo, 100));
    }

    #[test]
    fn the_focus_goes_where_it_is_put_and_keeps_its_size() {
        let f = foto(|_, _| [0.2; 3]);
        let mut s = DevelopSettings::default();
        fuoco_qui(&mut s, &f, 0.25, 0.75);
        assert_eq!(fuoco(&s), 2);
        imposta_misura(&mut s, 150.0);
        let a = s.lens_blur.area.expect("placed");
        assert!((a.center.x - 0.25).abs() < 0.01 && (a.center.y - 0.75).abs() < 0.01);
        metti_fuoco(&mut s, 4);
        assert_eq!((fuoco(&s), misura(&s)), (4, 150.0));
        metti_fuoco(&mut s, 0);
        assert_eq!((fuoco(&s), s.lens_blur.area), (0, None));
    }

    /// Blurs away from the focus, and only there.
    #[test]
    fn the_background_blurs() {
        let f = foto(|x, y| [if (x / 4 + y / 4) % 2 == 0 { 0.4 } else { 0.05 }; 3]);
        let mut s = DevelopSettings::default();
        fuoco_qui(&mut s, &f, 0.5, 0.5);
        imposta_misura(&mut s, 60.0);
        crate::imposta(&mut s, &f, "lensBlur.amount", 100.0);
        assert!(s.lens_blur.enabled);
        let r = crate::sulla_cpu(&f, &s, &crate::RenderRequest::fit(120, 80));
        let forte = |x0: usize, y0: usize| {
            let v: Vec<u8> = (0..8).map(|i| r.data[y0 * 120 + x0 + i][0]).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            forte(2, 2) + 40 < forte(56, 40),
            "{} {}",
            forte(2, 2),
            forte(56, 40)
        );
    }

    #[test]
    fn leaning_lines_are_straightened() {
        // Posts that lean together towards the top.
        let f = foto(|x, y| {
            let t = 1.0 - y as f32 / 80.0;
            let u = (x as f32 - 60.0) / (1.0 - 0.35 * t) + 60.0;
            [if (u / 12.0).floor() as i32 % 2 == 0 {
                0.5
            } else {
                0.05
            }; 3]
        });
        let mut s = DevelopSettings::default();
        raddrizza(&mut s, &f, 3);
        assert_eq!(raddrizzata(&s), 3);
        assert!(s.geometry.upright_transform.is_some());
        raddrizza(&mut s, &f, 0);
        assert!(s.geometry.is_identity());
    }

    #[test]
    fn lines_drawn_on_a_leaning_photo_become_upright_and_level() {
        let f = foto(|x, _| [x as f32 / 120.0; 3]);
        let mut s = DevelopSettings::default();
        let linee = [
            ((0.25, 0.9), (0.32, 0.1)),
            ((0.8, 0.9), (0.7, 0.1)),
            ((0.2, 0.3), (0.8, 0.36)),
            ((0.2, 0.8), (0.8, 0.83)),
        ];
        let com_era = Inquadratura::nuova(&f, &s);
        for (i, (a, b)) in linee.into_iter().enumerate() {
            // Each drawn on the photo as it then stands.
            let q = Inquadratura::nuova(&f, &s);
            let ora = |p: (f64, f64)| q.da_dritta(com_era.a_dritta(p.0, p.1));
            assert_eq!(metti_guida(&mut s, &q, None, ora(a), ora(b)), Some(i));
        }
        assert_eq!(quante_guide(&s), 4);
        assert_eq!(raddrizzata(&s), 5);
        assert!(!da_raddrizzare(&s));
        let q = Inquadratura::nuova(&f, &s);
        let v = guide(&s, &q);
        // The verticals stand (lines at once upright and level ask for a camera there may not be).
        for [a, b] in &v[..2] {
            assert!((a.0 - b.0).abs() < 0.01, "{v:?}");
        }
        for [a, b] in &v[2..] {
            assert!((a.1 - b.1).abs() < 0.05, "{v:?}");
        }
        assert_eq!(metti_guida(&mut s, &q, None, (0.1, 0.1), (0.9, 0.9)), None);
        togli_guida(&mut s, Some(0));
        assert_eq!(quante_guide(&s), 3);
    }
}
