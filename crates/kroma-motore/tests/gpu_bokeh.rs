//! The blur by depth (`lightcraft_pipeline::bokeh`) must look the same on the CPU and on the
//! graphics card, whole or through a window, and do what a lens does.
//! Run with `LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` where there is no graphics card; the GPU half is
//! skipped when there is no Vulkan at all. `KROMA_VEDI` names a folder to keep the pictures in.

use kroma_motore::gpu::{self, wgpu};
use kroma_motore::{DevelopSettings, Foto, RenderRequest, Rgb32f, SourceInfo, sulla_cpu};
use lightcraft_develop::{Iris, LensBlur, SegMask};
use lightcraft_pipeline::PixelWindow;
use std::sync::Arc;

const W: usize = 360;
const H: usize = 240;

/// What each place shows, 0 behind, 1 in the middle, 2 in front.
fn piano(x: f32, y: f32) -> usize {
    if x < 0.22 {
        2
    } else if ((x - 0.58) * 1.5).hypot(y - 0.5) < 0.28 {
        1
    } else {
        0
    }
}

/// A dark wall with small lights, a striped disc in the middle, a green pole in front at the left.
fn scena(w: usize, h: usize) -> Foto {
    let data = (0..w * h)
        .map(|i| {
            let (x, y) = (
                ((i % w) as f32 + 0.5) / w as f32,
                ((i / w) as f32 + 0.5) / h as f32,
            );
            match piano(x, y) {
                2 => [0.03, 0.3, 0.05],
                1 if (x * 40.0) as i32 % 2 == 0 => [0.7, 0.35, 0.2],
                1 => [0.1, 0.05, 0.03],
                _ => {
                    let (u, v) = ((x * 9.0).fract() - 0.5, (y * 6.0).fract() - 0.5);
                    if u.hypot(v) < 0.07 {
                        [3.0, 2.4, 1.5]
                    } else {
                        [0.02, 0.03, 0.06]
                    }
                }
            }
        })
        .collect();
    Foto {
        percorso: "x.jpg".into(),
        nome: "x.jpg".into(),
        sorgente: Arc::new(Rgb32f {
            width: w,
            height: h,
            data,
        }),
        info: SourceInfo::default(),
        meta: Default::default(),
        profilo: String::new(),
        pulita: None,
    }
}

/// The map of [`scena`].
fn mappa() -> SegMask {
    let n = 128;
    let l: Vec<f32> = (0..n * n)
        .map(|i| {
            let p = piano(
                ((i % n) as f32 + 0.5) / n as f32,
                ((i / n) as f32 + 0.5) / n as f32,
            );
            [-LensBlur::NEAR, 0.0, LensBlur::NEAR][p]
        })
        .collect();
    SegMask::from_logits(n, &l)
}

fn sfocata(fuoco: f64) -> DevelopSettings {
    DevelopSettings {
        lens_blur: LensBlur {
            enabled: true,
            amount: 100.0,
            focal_distance: fuoco,
            focal_range: 10.0,
            boost: 50.0,
            depth: Some(mappa()),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn scheda_pronta() -> bool {
    static PRONTA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PRONTA.get_or_init(|| {
        let instance = wgpu::Instance::default();
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            eprintln!("no GPU adapter, skipping");
            return false;
        };
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() - wgpu::Features::all_experimental_mask(),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .expect("device");
        if let Err(e) = gpu::adopt_window_device(device, queue, info) {
            eprintln!("{e}, skipping");
            return false;
        }
        true
    })
}

fn tieni(nome: &str, img: &kroma_motore::Rgba8) {
    let Some(d) = std::env::var_os("KROMA_VEDI").map(std::path::PathBuf::from) else {
        return;
    };
    let mut o = format!("P6 {} {} 255\n", img.width, img.height).into_bytes();
    o.extend(img.data.iter().flat_map(|p| [p[0], p[1], p[2]]));
    std::fs::write(d.join(format!("{nome}.ppm")), o).expect("writes");
}

fn tutta() -> RenderRequest {
    RenderRequest::fit(W, H)
}

/// How much neighbours differ inside a region (x0, y0, x1, y1).
fn dettaglio(i: &kroma_motore::Rgba8, r: [usize; 4]) -> f32 {
    let (mut s, mut n) = (0.0, 0.0);
    for y in r[1]..r[3] {
        for x in r[0]..r[2] {
            let (a, b) = (i.data[y * i.width + x], i.data[y * i.width + x + 1]);
            s += (f32::from(a[0]) - f32::from(b[0])).powi(2);
            n += 1.0;
        }
    }
    s / n
}

#[test]
fn it_blurs_what_is_far_from_the_focus_and_nothing_else() {
    let f = scena(W, H);
    let prima = sulla_cpu(&f, &DevelopSettings::default(), &tutta());
    let medio = sulla_cpu(&f, &sfocata(50.0), &tutta());
    tieni("prima", &prima);
    tieni("medio", &medio);
    // The disc in the middle, its lights behind.
    let (disco, dietro) = ([180, 100, 235, 140], [280, 8, 350, 60]);
    assert!(dettaglio(&medio, disco) > 0.97 * dettaglio(&prima, disco));
    assert!(dettaglio(&medio, dietro) < 0.4 * dettaglio(&prima, dietro));
    // No light of the disc leaks on the wall beside it: a halo.
    let (mut peggio, mut n) = (0i32, 0);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = ((x as f32 + 0.5) / W as f32, (y as f32 + 0.5) / H as f32);
            let d = ((u - 0.58) * 1.5).hypot(v - 0.5);
            if d > 0.30 && d < 0.34 && u > 0.5 {
                let p = medio.data[y * W + x];
                peggio = peggio.max(i32::from(p[0]) - i32::from(p[2]) - 40);
                n += 1;
            }
        }
    }
    assert!(n > 100 && peggio < 40, "a halo of {peggio}");
    // The focus on the wall: its lights are sharp, the disc is not.
    let lontano = sulla_cpu(&f, &sfocata(0.0), &tutta());
    tieni("lontano", &lontano);
    assert!(dettaglio(&lontano, dietro) > 0.97 * dettaglio(&prima, dietro));
    assert!(dettaglio(&lontano, disco) < 0.4 * dettaglio(&prima, disco));
    // What is in front spreads over what is sharp behind it.
    let (x, y) = (W * 22 / 100 + 4, H / 2);
    let verde = |i: &kroma_motore::Rgba8| i32::from(i.data[y * W + x][1]);
    assert!(verde(&lontano) > verde(&prima) + 20);
}

#[test]
fn the_shapes_are_different_and_keep_the_light() {
    let f = scena(W, H);
    let mut viste: Vec<Vec<[u8; 4]>> = Vec::new();
    for iris in Iris::ALL {
        let mut s = sfocata(50.0);
        s.lens_blur.iris = iris;
        let i = sulla_cpu(&f, &s, &tutta());
        tieni(&format!("iris-{iris:?}"), &i);
        assert!(!viste.contains(&i.data), "{iris:?}");
        viste.push(i.data);
    }
    for (nome, rim, gatto) in [
        ("crema", -100.0, 0.0),
        ("bolle", 100.0, 0.0),
        ("gatto", 0.0, 100.0),
    ] {
        let mut s = sfocata(50.0);
        (s.lens_blur.rim, s.lens_blur.cat_eye) = (rim, gatto);
        let i = sulla_cpu(&f, &s, &tutta());
        tieni(nome, &i);
        assert!(!viste.contains(&i.data), "{nome}");
        viste.push(i.data);
    }
}

#[test]
fn a_mask_by_distance_takes_what_is_there() {
    use lightcraft_develop::{LocalAdjustments, Mask, MaskComponent, MaskOp, MaskShape};
    let f = scena(W, H);
    let fatta = |lo: f64, hi: f64| DevelopSettings {
        masks: vec![Mask {
            id: 1,
            on_photo: true,
            components: vec![MaskComponent {
                name: None,
                op: MaskOp::Add,
                invert: false,
                shape: MaskShape::DepthRange {
                    lo,
                    hi,
                    feather: 0.1,
                    hi_feather: 0.1,
                    depth: Some(mappa()),
                },
            }],
            adjust: LocalAdjustments {
                exposure: 2.0,
                ..LocalAdjustments::default()
            },
            ..Mask::default()
        }],
        ..DevelopSettings::default()
    };
    let prima = sulla_cpu(&f, &DevelopSettings::default(), &tutta());
    // The pole in front, the disc in the middle, the wall behind.
    let punti = [(20, 120), (208, 120), (340, 80)];
    let scheda = scheda_pronta();
    for (k, (lo, hi)) in [(0.8, 1.0), (0.4, 0.6), (0.0, 0.2)].into_iter().enumerate() {
        let s = fatta(lo, hi);
        let a = sulla_cpu(&f, &s, &tutta());
        for (j, (x, y)) in punti.into_iter().enumerate() {
            let somma = |i: &kroma_motore::Rgba8| {
                i.data[y * W + x][..3]
                    .iter()
                    .map(|v| i32::from(*v))
                    .sum::<i32>()
            };
            let piu = somma(&a) - somma(&prima);
            assert_eq!(piu > 20, j == k, "{lo}-{hi} at {j}: {piu}");
        }
        if scheda {
            let b = gpu::try_render(&f.sorgente, &f.info, &s, &tutta(), None)
                .expect("the GPU renders it")
                .image;
            let d = a
                .data
                .iter()
                .zip(&b.data)
                .flat_map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])))
                .max();
            assert!(d <= Some(3), "{lo}-{hi}: {d:?} levels apart");
        }
    }
}

/// A zoomed view renders only what is on the screen: it must be the same blur.
#[test]
fn a_window_shows_what_the_whole_photo_shows() {
    let f = scena(W, H);
    let (w, h) = (W * 2, H * 2);
    let grande = |window| RenderRequest {
        window,
        ..RenderRequest::fit(w, h)
    };
    let scheda = scheda_pronta();
    for (x, y) in [(0, 0), (203, 117), (w - 200, h - 150)] {
        let taglio = grande(Some(PixelWindow {
            x,
            y,
            w: 200,
            h: 150,
        }));
        let mut s = sfocata(50.0);
        s.lens_blur.cat_eye = 60.0;
        let confronta = |tutta: &kroma_motore::Rgba8, parte: &kroma_motore::Rgba8| {
            let mut peggio = 0;
            for j in 0..parte.height {
                for i in 0..parte.width {
                    let (a, b) = (
                        tutta.data[(y + j) * w + x + i],
                        parte.data[j * parte.width + i],
                    );
                    peggio = (0..3).map(|c| a[c].abs_diff(b[c])).fold(peggio, u8::max);
                }
            }
            assert!(peggio <= 4, "{x},{y}: {peggio} levels apart");
        };
        confronta(
            &sulla_cpu(&f, &s, &grande(None)),
            &sulla_cpu(&f, &s, &taglio),
        );
        if scheda {
            let g = |r: &RenderRequest| {
                gpu::try_render(&f.sorgente, &f.info, &s, r, None)
                    .expect("the GPU renders it")
                    .image
            };
            confronta(&g(&grande(None)), &g(&taglio));
        }
    }
}

#[test]
fn the_gpu_gives_what_the_processor_gives() {
    if !scheda_pronta() {
        return;
    }
    let f = scena(W, H);
    for (k, fuoco) in [0.0, 50.0, 100.0].into_iter().enumerate() {
        let mut s = sfocata(fuoco);
        s.lens_blur.iris = [Iris::Circle, Iris::Hexagon, Iris::Ring][k];
        s.lens_blur.cat_eye = 50.0 * k as f64;
        s.lens_blur.rim = 60.0 * (k as f64 - 1.0);
        let a = sulla_cpu(&f, &s, &tutta());
        let b = gpu::try_render(&f.sorgente, &f.info, &s, &tutta(), None)
            .expect("the GPU renders it")
            .image;
        tieni(&format!("gpu-{k}"), &b);
        let d = a
            .data
            .iter()
            .zip(&b.data)
            .flat_map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])))
            .max();
        assert!(d <= Some(3), "focus {fuoco}: {d:?} levels apart");
    }
}
