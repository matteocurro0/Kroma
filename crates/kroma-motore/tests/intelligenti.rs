//! The masks that find what they cover, on real photos. With `KROMA_VEDI=<folder>` each result is
//! also written there as a picture, and with `KROMA_FOTO=<folder>` the photos of that folder are
//! looked at too.

use kroma_motore::intelligenti::{self, Cosa, tocca, trova, vista};
use kroma_motore::maschere::{self, MaskShape, Point};
use kroma_motore::{DevelopSettings, Foto, RenderRequest};
use std::path::Path;

fn apri(nome: &str) -> Foto {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/foto")
        .join(nome);
    kroma_motore::carica(&p, 2000).expect("photo")
}

/// How much of each point `forma` takes, 0…1, as the photo is developed (512 px).
fn quanto(foto: &Foto, forma: MaskShape, nome: &str) -> (usize, usize, Vec<f32>) {
    let mut s = DevelopSettings::default();
    let i = maschere::aggiungi(&mut s, forma);
    // A mask that takes everything to black shows where it is.
    s.masks[i].adjust.exposure = -4.0;
    s.masks[i].adjust.amount = 200.0;
    let req = RenderRequest::fit(512, 512);
    let a = kroma_motore::sulla_cpu(foto, &DevelopSettings::default(), &req);
    let b = kroma_motore::sulla_cpu(foto, &s, &req);
    let luce = |p: &[u8; 4]| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2]) + 1.0;
    let v = a
        .data
        .iter()
        .zip(&b.data)
        .map(|(a, b)| (1.15 * (1.0 - luce(b) / luce(a))).clamp(0.0, 1.0))
        .collect::<Vec<_>>();
    if let Some(d) = std::env::var_os("KROMA_VEDI") {
        let mut px = Vec::new();
        for (p, k) in a.data.iter().zip(&v) {
            for v in &p[..3] {
                px.push((f32::from(*v) * (0.15 + 0.85 * k)) as u8);
            }
        }
        let f = std::fs::File::create(Path::new(&d).join(format!("{nome}.png"))).expect("file");
        let mut e = png::Encoder::new(f, a.width as u32, a.height as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header()
            .expect("png")
            .write_image_data(&px)
            .expect("png");
    }
    (a.width, a.height, v)
}

struct Presa(usize, usize, Vec<f32>);

impl Presa {
    fn di(foto: &Foto, cosa: Cosa, nome: &str) -> Self {
        let t = std::time::Instant::now();
        let v = vista(foto, &DevelopSettings::default());
        let prima = t.elapsed();
        let f = trova(&v, cosa).unwrap_or_else(|| panic!("{nome}: no {}", cosa.id()));
        eprintln!(
            "{nome}: look {prima:?}, {} {:?}",
            cosa.id(),
            t.elapsed() - prima
        );
        let (w, h, q) = quanto(foto, f, &format!("{nome}-{}", cosa.id().replace(' ', "-")));
        Self(w, h, q)
    }

    /// At a point given in fractions.
    fn a(&self, x: f64, y: f64) -> f32 {
        self.2[(y * self.1 as f64) as usize * self.0 + (x * self.0 as f64) as usize]
    }

    fn quota(&self) -> f32 {
        self.2.iter().sum::<f32>() / self.2.len() as f32
    }
}

#[test]
fn the_subject_and_the_rest() {
    let foto = apri("astronauta.jpg");
    let s = Presa::di(&foto, Cosa::Soggetto, "astronauta");
    // Face and suit in; wall and flag out.
    assert!(s.a(0.43, 0.25) > 0.9 && s.a(0.35, 0.7) > 0.9);
    assert!(s.a(0.62, 0.1) < 0.1 && s.a(0.06, 0.2) < 0.1);
    let r = Presa::di(&foto, Cosa::Sfondo, "astronauta");
    assert!(r.a(0.43, 0.25) < 0.1 && r.a(0.62, 0.1) > 0.9);
}

#[test]
fn people_part_by_part() {
    let foto = apri("astronauta.jpg");
    let v = |c| Presa::di(&foto, c, "astronauta");
    let p = v(Cosa::Persone);
    assert!(p.a(0.43, 0.25) > 0.9 && p.a(0.62, 0.1) < 0.1);
    let c = v(Cosa::Capelli);
    assert!(
        c.a(0.43, 0.06) > 0.8 && c.a(0.43, 0.25) < 0.1,
        "{}",
        c.a(0.43, 0.06)
    );
    let f = v(Cosa::Viso);
    // The forehead is skin, eyes and lips are not.
    assert!(f.a(0.43, 0.19) > 0.8 && f.a(0.43, 0.06) < 0.2);
    let o = v(Cosa::Occhi);
    let l = v(Cosa::Labbra);
    assert!(o.quota() < 0.01 && l.quota() < 0.01);
    // Inside the eyes, past the pixel their edge shares with the skin.
    let mut occhi = 0;
    for i in f.0..f.2.len() - f.0 {
        if [i - f.0, i - 1, i, i + 1, i + f.0]
            .iter()
            .all(|i| o.2[*i] >= 0.95)
        {
            occhi += 1;
            assert!(f.2[i] < 0.5, "skin {} at {}, {}", f.2[i], i % f.0, i / f.0);
        }
    }
    assert!(occhi > 40, "{occhi}");
    let t = v(Cosa::Vestiti);
    assert!(t.a(0.35, 0.7) > 0.8 && t.a(0.43, 0.25) < 0.1);
    v(Cosa::Denti);
    v(Cosa::Sopracciglia);
}

#[test]
fn the_sky_behind_a_tower() {
    let foto = apri("razzo.jpg");
    let c = Presa::di(&foto, Cosa::Cielo, "razzo");
    assert!(c.a(0.3, 0.1) > 0.9 && c.a(0.8, 0.4) > 0.9);
    // The rocket and the ground are not.
    assert!(c.a(0.503, 0.5) < 0.2 && c.a(0.3, 0.97) < 0.1);
    let v = vista(&foto, &DevelopSettings::default());
    assert!(trova(&v, Cosa::Persone).is_none() && trova(&v, Cosa::Occhi).is_none());
}

#[test]
fn a_touch_takes_the_thing_under_it() {
    let foto = apri("razzo.jpg");
    let v = vista(&foto, &DevelopSettings::default());
    let f = tocca(&v, &[Point::new(0.503, 0.5)], &[]).expect("the rocket");
    let (w, h, q) = quanto(&foto, f, "razzo-tocco");
    let r = Presa(w, h, q);
    assert!(r.a(0.503, 0.5) > 0.9 && r.a(0.3, 0.2) < 0.1);
    assert!(r.quota() < 0.12, "{}", r.quota());
}

/// A line drawn loosely around something takes the thing, not what is around it.
#[test]
fn a_line_around_a_thing_takes_it() {
    let foto = apri("razzo.jpg");
    let v = vista(&foto, &DevelopSettings::default());
    // Around the top half of the rocket, by hand.
    let linea: Vec<Point> = (0..60)
        .map(|i| {
            let a = f64::from(i) * std::f64::consts::TAU / 60.0;
            Point::new(
                0.503 + 0.05 * a.cos() + 0.004 * (a * 7.0).sin(),
                0.47 + 0.2 * a.sin(),
            )
        })
        .collect();
    let c = intelligenti::contorno(&linea).expect("a line");
    assert_eq!(c.len(), intelligenti::CONTORNO);
    let f = tocca(&v, &c, &[]).expect("the rocket");
    let (w, h, q) = quanto(&foto, f, "razzo-contorno");
    let r = Presa(w, h, q);
    assert!(r.a(0.503, 0.5) > 0.9, "the rocket");
    assert!(r.a(0.465, 0.47) < 0.2, "the sky inside the line");
    assert!(r.a(0.503, 0.8) < 0.1, "the rocket below the line");
    // Around a patch of plain sky: what is inside, as drawn.
    let cielo: Vec<Point> = linea
        .iter()
        .map(|p| Point::new(p.x - 0.3, p.y - 0.25))
        .collect();
    let c = intelligenti::contorno(&cielo).expect("a line");
    let f = tocca(&v, &c, &[]).expect("the sky");
    let (w, h, q) = quanto(&foto, f, "razzo-contorno-cielo");
    let r = Presa(w, h, q);
    assert!(r.a(0.203, 0.22) > 0.8 && r.a(0.35, 0.22) < 0.1);
    // Nothing is inside a straight line.
    assert!(intelligenti::contorno(&[Point::new(0.1, 0.1), Point::new(0.5, 0.5)]).is_none());
}

/// The mask stays on its subject when the photo is turned: the grid is of the photo as shot.
#[test]
fn a_found_mask_is_on_a_turned_photo_too() {
    let foto = apri("astronauta.jpg");
    let mut s = DevelopSettings::default();
    s.orientation = s.orientation.rotated(true);
    let v = vista(&foto, &s);
    let f = trova(&v, Cosa::Soggetto).expect("subject");
    let i = maschere::aggiungi(&mut s, f);
    let req = RenderRequest::fit(300, 300);
    let a = kroma_motore::sulla_cpu(&foto, &s, &req);
    s.masks[i].adjust.exposure = -4.0;
    let b = kroma_motore::sulla_cpu(&foto, &s, &req);
    // Turned right, the face is at (0.75, 0.43): it went dark, the wall did not.
    let p = |r: &kroma_motore::Rgba8, x: f64, y: f64| {
        i32::from(
            r.data[(y * r.height as f64) as usize * r.width + (x * r.width as f64) as usize][0],
        )
    };
    assert!(p(&a, 0.75, 0.43) - p(&b, 0.75, 0.43) > 60);
    assert!((p(&a, 0.9, 0.62) - p(&b, 0.9, 0.62)).abs() < 12);
}

#[test]
fn other_photos_to_look_at() {
    let Some(d) = std::env::var_os("KROMA_FOTO") else {
        return;
    };
    for f in std::fs::read_dir(d).expect("folder").flatten() {
        let nome = f.file_name().to_string_lossy().into_owned();
        let Ok(foto) = kroma_motore::carica(&f.path(), 2000) else {
            continue;
        };
        let v = vista(&foto, &DevelopSettings::default());
        for c in [Cosa::Soggetto, Cosa::Cielo, Cosa::Persone] {
            let t = std::time::Instant::now();
            let r = trova(&v, c);
            eprintln!("{nome} {}: {} {:?}", c.id(), r.is_some(), t.elapsed());
            if let Some(r) = r {
                quanto(&foto, r, &format!("{nome}-{}", c.id()));
            }
        }
    }
}
