//! Light in the air: glow, golden hour, rays from the sun. The engine's copy of LightCraft renders
//! it (`vendor/lightcraft-gpu/KROMA.md`); here is where the sun is.

use crate::inquadratura::Inquadratura;
use crate::intelligenti::Vista;
use crate::{DevelopSettings, Foto};

/// Where the light comes from in the photo, normalized: the middle of its brightest part, looked
/// for above all in the upper half. `None` when nothing stands out.
#[must_use]
pub fn sole(v: &Vista) -> Option<(f64, f64)> {
    const N: usize = 48;
    let l: Vec<f32> = v
        .piccola(N)
        .iter()
        .map(|p| 0.25 * p[0] + 0.6 * p[1] + 0.15 * p[2])
        .collect();
    let peso = |i: usize| l[i] * (1.0 - 0.45 * (i / N) as f32 / N as f32);
    let cima = (0..l.len()).map(peso).fold(0f32, f32::max);
    let media = l.iter().sum::<f32>() / l.len() as f32;
    if cima < media * 1.15 + 0.05 {
        return None;
    }
    // The first bright patch around the highest point.
    let da = (0..l.len()).max_by(|a, b| peso(*a).total_cmp(&peso(*b)))?;
    let (cx, cy) = ((da % N) as f64, (da / N) as f64);
    let (mut sx, mut sy, mut t) = (0.0, 0.0, 0.0);
    for i in 0..l.len() {
        let (x, y) = ((i % N) as f64, (i / N) as f64);
        if peso(i) > cima * 0.93 && (x - cx).hypot(y - cy) < N as f64 * 0.2 {
            let k = f64::from(peso(i));
            (sx, sy, t) = (sx + k * (x + 0.5), sy + k * (y + 0.5), t + k);
        }
    }
    Some((sx / t / N as f64, sy / t / N as f64))
}

/// Whether the sun was never put anywhere.
#[must_use]
pub fn sole_fermo(s: &DevelopSettings) -> bool {
    let fermo = crate::develop::Atmosphere::default();
    s.atmosphere.sun_x == fermo.sun_x && s.atmosphere.sun_y == fermo.sun_y
}

/// Where the sun is on the shown picture, in fractions of it.
#[must_use]
pub fn dove(s: &DevelopSettings, foto: &Foto) -> (f64, f64) {
    let p = lightcraft_geom::Point::new(s.atmosphere.sun_x, s.atmosphere.sun_y);
    Inquadratura::nuova(foto, s).da_macchie(p)
}

/// Puts the sun at (`x`, `y`) of the shown picture.
pub fn qui(s: &mut DevelopSettings, foto: &Foto, x: f64, y: f64) {
    let p = Inquadratura::nuova(foto, s).a_macchie(x, y);
    (s.atmosphere.sun_x, s.atmosphere.sun_y) = (p.x, p.y);
}

/// Puts the sun where the photo's light comes from, unless it was already moved.
pub fn metti_sole(s: &mut DevelopSettings, v: &Vista) {
    if sole_fermo(s)
        && let Some((x, y)) = sole(v)
    {
        (s.atmosphere.sun_x, s.atmosphere.sun_y) = (x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RenderRequest, Rgba8, intelligenti, migliora};
    use std::path::Path;

    fn rendi(foto: &crate::Foto, s: &DevelopSettings, req: &RenderRequest) -> Rgba8 {
        crate::immagine(&foto.sorgente, &foto.info, s, req)
    }

    fn salva(nome: &str, i: &Rgba8) {
        if let Ok(d) = std::env::var("KROMA_VEDI") {
            let b: Vec<u8> = i.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            let f = std::fs::File::create(Path::new(&d).join(nome)).expect("file");
            let mut e = png::Encoder::new(f, i.width as u32, i.height as u32);
            e.set_color(png::ColorType::Rgb);
            let mut w = e.write_header().expect("header");
            w.write_image_data(&b).expect("image");
        }
    }

    fn luce(i: &Rgba8) -> f64 {
        i.data
            .iter()
            .map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2]))
            .sum::<f64>()
            / (3 * i.data.len()) as f64
    }

    #[test]
    fn light_spreads_and_a_window_has_the_same_as_the_whole() {
        let foto = crate::carica(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/razzo.jpg"),
            1024,
        )
        .expect("opens");
        if lightcraft_gpu::render(
            &foto.sorgente,
            &foto.info,
            &DevelopSettings::default(),
            &RenderRequest::fit(64, 64),
            None,
        )
        .is_none()
        {
            eprintln!("no GPU here");
            return;
        }
        let v = intelligenti::vista(&foto, &DevelopSettings::default());
        let intera = RenderRequest::fit(640, 640);
        let base = DevelopSettings::default();
        let prima = rendi(&foto, &base, &intera);
        salva("aria-0.png", &prima);
        let con = |f: &dyn Fn(&mut DevelopSettings)| {
            let mut s = base.clone();
            f(&mut s);
            s
        };
        let bagliore = con(&|s| s.atmosphere.glow = 80.0);
        let oro = con(&|s| s.atmosphere.golden = 100.0);
        let raggi = con(&|s| {
            s.atmosphere.rays = 80.0;
            metti_sole(s, &v);
        });
        eprintln!("MIS sun {:?}", sole(&v));
        // Put in an empty sky by hand, it still shines.
        let messo = con(&|s| {
            s.atmosphere.rays = 80.0;
            (s.atmosphere.sun_x, s.atmosphere.sun_y) = (0.2, 0.15);
        });
        for (nome, s) in [
            ("bagliore", &bagliore),
            ("oro", &oro),
            ("raggi", &raggi),
            ("messo", &messo),
        ] {
            let i = rendi(&foto, s, &intera);
            salva(&format!("aria-{nome}.png"), &i);
            eprintln!("MIS {nome}: {:.2} from {:.2}", luce(&i), luce(&prima));
            assert_ne!(i.data, prima.data, "{nome}");
            // A part of the photo, as a zoomed view asks for it.
            let mut parte = RenderRequest::exact(i.width, i.height);
            let f = lightcraft_pipeline::PixelWindow {
                x: 200,
                y: 150,
                w: 160,
                h: 160,
            };
            parte.window = Some(f);
            let p = rendi(&foto, s, &parte);
            let scarto = (0..p.data.len())
                .map(|k| {
                    let (x, y) = (f.x + k % p.width, f.y + k / p.width);
                    (0..3)
                        .map(|c| {
                            i32::from(i.data[y * i.width + x][c]).abs_diff(p.data[k][c].into())
                        })
                        .max()
                        .unwrap_or(0)
                })
                .max()
                .unwrap_or(0);
            assert!(scarto <= 4, "{nome}: {scarto} levels apart");
        }
        // Copied with the effects, left out of the file when at rest.
        assert!(!base.to_json().to_string().contains("atmosphere"));
        let letta = DevelopSettings::from_json(&raggi.to_json());
        assert_eq!(letta.map(|s| s.atmosphere).ok(), Some(raggi.atmosphere));
    }

    #[test]
    fn near_is_not_far() {
        let foto = crate::carica(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg"),
            1024,
        )
        .expect("opens");
        let base = DevelopSettings::default();
        let v = intelligenti::vista(&foto, &base);
        let intera = RenderRequest::fit(512, 512);
        let prima = rendi(&foto, &base, &intera);
        let media = |i: &Rgba8, x: usize, y: usize| {
            let mut t = 0i32;
            for dy in 0..16 {
                for dx in 0..16 {
                    let p = i.data[(y + dy) * i.width + x + dx];
                    t += i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
                }
            }
            t / 768
        };
        for i in [
            migliora::NEBBIA,
            migliora::LUCE_VICINA,
            migliora::LUCE_LONTANA,
        ] {
            let mut s = base.clone();
            migliora::metti(&mut s, i, migliora::cerca(&v, i).expect("has depth"));
            migliora::imposta(&mut s, i, 100.0);
            let r = rendi(&foto, &s, &intera);
            salva(&format!("profondita-{i}.png"), &r);
            // The suit in front, the wall behind.
            let k = r.width / 512;
            let (tuta, muro) = ((150 * k, 330 * k), (330 * k, 60 * k));
            let di = |p: (usize, usize)| (media(&r, p.0, p.1) - media(&prima, p.0, p.1)).abs();
            eprintln!("MIS {i}: suit {} wall {}", di(tuta), di(muro));
            if i == migliora::LUCE_VICINA {
                assert!(di(tuta) > di(muro) + 8);
            }
            if i == migliora::LUCE_LONTANA {
                assert!(di(muro) > di(tuta) + 8);
            }
        }
    }
}
