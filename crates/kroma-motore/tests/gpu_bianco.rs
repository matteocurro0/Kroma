//! What Kroma adds to LightCraft's renderers must look the same on the CPU and on the graphics
//! card: Exposure reaching white in SDR, moiré, halo protection, the three zones, harmony.
//! Run with `LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` where there is no graphics card (Mesa's
//! lavapipe); the GPU half is skipped when there is no Vulkan at all.

use kroma_motore::gpu::{self, wgpu};
use kroma_motore::{DevelopSettings, Foto, RenderRequest, Rgb32f, SourceInfo, sulla_cpu};
use std::sync::Arc;

/// Greys and strong colours, from deep shadow (left) to white (right).
fn scala(raw: bool) -> Foto {
    const TINTE: [[f32; 3]; 4] = [
        [1.0, 1.0, 1.0],
        [0.35, 0.6, 1.0],
        [1.0, 0.45, 0.15],
        [0.3, 0.9, 0.4],
    ];
    let (width, height) = (96, 64);
    let data = (0..width * height)
        .map(|i| {
            let v = 0.02 * 50f32.powf((i % width) as f32 / (width - 1) as f32);
            TINTE[i / width / 16].map(|k| k * v)
        })
        .collect();
    Foto {
        percorso: "x.jpg".into(),
        nome: "x.jpg".into(),
        sorgente: Arc::new(Rgb32f {
            width,
            height,
            data,
        }),
        info: SourceInfo {
            raw,
            ..Default::default()
        },
        meta: Default::default(),
        profilo: String::new(),
        pulita: None,
    }
}

fn richiesta() -> RenderRequest {
    RenderRequest::fit(96, 64)
}

fn esposta(ev: f64) -> DevelopSettings {
    let mut s = DevelopSettings::default();
    s.light.exposure = ev;
    s
}

/// Gives the renderer a device, once for all the tests; `false` where there is none.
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

/// The darkest channel of a pixel: 255 only when the pixel is white.
fn bianco(p: &[u8; 4]) -> u8 {
    p[0].min(p[1]).min(p[2])
}

#[test]
fn exposure_reaches_white_on_the_cpu() {
    for raw in [false, true] {
        let foto = scala(raw);
        let mut prima: Option<Vec<[u8; 4]>> = None;
        for passo in 0..=10 {
            let ev = f64::from(passo) * 0.5;
            let img = sulla_cpu(&foto, &esposta(ev), &richiesta());
            if let Some(p) = &prima {
                let giu = p
                    .iter()
                    .zip(&img.data)
                    .any(|(a, b)| (0..3).any(|k| i16::from(a[k]) > i16::from(b[k]) + 2));
                assert!(!giu, "raw {raw}: {ev} darkens a pixel");
            }
            prima = Some(img.data);
        }
        let fine = prima.expect("rendered");
        for riga in [8, 24, 40, 56] {
            let ultimi = &fine[riga * 96 + 60..riga * 96 + 96];
            assert!(
                ultimi.iter().all(|p| bianco(p) == 255),
                "raw {raw}, row {riga}: {:?}",
                ultimi[0]
            );
        }

        // Highlights still brings back what Exposure pushed out
        let mut s = esposta(2.0);
        let senza = sulla_cpu(&foto, &s, &richiesta());
        s.light.highlights = -100.0;
        let con = sulla_cpu(&foto, &s, &richiesta());
        let i = 24 * 96 + 80;
        assert!(
            bianco(&con.data[i]) + 10 < bianco(&senza.data[i]),
            "raw {raw}: {:?} {:?}",
            con.data[i],
            senza.data[i]
        );
    }
}

#[test]
fn exposure_reaches_white_the_same_on_the_gpu() {
    if !scheda_pronta() {
        return;
    }
    for raw in [false, true] {
        let foto = scala(raw);
        for ev in [-2.0, 0.0, 1.0, 2.5, 5.0] {
            let s = esposta(ev);
            let Some(g) = gpu::render(&foto.sorgente, &foto.info, &s, &richiesta(), None) else {
                panic!("the GPU gave up: {:?}", gpu::last_fallback());
            };
            let c = sulla_cpu(&foto, &s, &richiesta());
            let peggio = g
                .image
                .data
                .iter()
                .zip(&c.data)
                .flat_map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])))
                .max();
            assert!(peggio <= Some(2), "raw {raw}, {ev}: {peggio:?}");
        }
    }
}

/// A photo of `f(x, y)`, linear Rec.2020.
fn dipinta(f: impl Fn(usize, usize) -> [f32; 3]) -> Foto {
    let mut foto = scala(true);
    let (width, height) = (96, 64);
    foto.sorgente = Arc::new(Rgb32f {
        width,
        height,
        data: (0..width * height)
            .map(|i| f(i % width, i / width))
            .collect(),
    });
    foto
}

fn con(f: impl FnOnce(&mut DevelopSettings)) -> DevelopSettings {
    let mut s = DevelopSettings::default();
    f(&mut s);
    s
}

/// The same photo on the CPU, after checking that the graphics card draws it alike.
fn sviluppa(foto: &Foto, s: &DevelopSettings) -> Vec<[u8; 4]> {
    let c = sulla_cpu(foto, s, &richiesta()).data;
    if scheda_pronta() {
        let Some(g) = gpu::render(&foto.sorgente, &foto.info, s, &richiesta(), None) else {
            panic!("the GPU gave up: {:?}", gpu::last_fallback());
        };
        let peggio = g
            .image
            .data
            .iter()
            .zip(&c)
            .flat_map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])))
            .max();
        assert!(peggio <= Some(3), "CPU and GPU differ by {peggio:?}");
    }
    c
}

/// How far apart the channels of a pixel are.
fn colore(p: &[u8; 4]) -> i32 {
    i32::from(p[0].max(p[1]).max(p[2])) - i32::from(p[0].min(p[1]).min(p[2]))
}

#[test]
fn moire_goes_and_coloured_things_stay() {
    // Left, a pattern of faint red and green lines on grey; right, a red thing beside a grey one.
    let foto = dipinta(|x, _| match x {
        0..48 if x % 2 == 0 => [0.22, 0.18, 0.2],
        0..48 => [0.18, 0.22, 0.2],
        48..72 => [0.2, 0.2, 0.2],
        _ => [0.5, 0.05, 0.05],
    });
    let senza = sviluppa(&foto, &con(|_| ()));
    let via = sviluppa(&foto, &con(|s| s.refine.moire = 100.0));
    let riga = 32 * 96;
    // (this small the blur is barely wider than the lines: on a real photo it takes them all)
    let (prima, dopo) = (colore(&senza[riga + 20]), colore(&via[riga + 20]));
    assert!(dopo * 3 < prima, "{prima} {dopo}");
    for x in [71, 72, 80] {
        let (a, b) = (senza[riga + x], via[riga + x]);
        assert!(colore(&a).abs_diff(colore(&b)) < 4, "{x}: {a:?} {b:?}");
    }
}

#[test]
fn halo_protection_steepens_an_edge_without_lines_beside_it() {
    let foto = dipinta(|x, _| {
        let t = ((x as f32 - 45.0) / 6.0).clamp(0.0, 1.0);
        [0.08 + 0.25 * t; 3]
    });
    let nitida = |guardia: f64| {
        let s = con(|s| {
            s.detail.sharpen_amount = 150.0;
            s.detail.sharpen_radius = 3.0;
            s.detail.sharpen_detail = 100.0;
            s.refine.halo_guard = guardia;
        });
        sviluppa(&foto, &s)[32 * 96..33 * 96]
            .iter()
            .map(|p| i32::from(p[1]))
            .collect::<Vec<_>>()
    };
    let liscia: Vec<i32> = sviluppa(&foto, &con(|_| ()))[32 * 96..33 * 96]
        .iter()
        .map(|p| i32::from(p[1]))
        .collect();
    let (scura, chiara) = (liscia[10], liscia[85]);
    let oltre = |v: &[i32]| {
        v.iter()
            .map(|&p| (scura - p).max(p - chiara))
            .max()
            .unwrap_or(0)
    };
    let ripida = |v: &[i32]| v.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0);
    let (aperta, protetta) = (nitida(0.0), nitida(100.0));
    assert!(oltre(&aperta) > 5, "no halo to begin with: {aperta:?}");
    assert!(oltre(&protetta) <= 1, "{protetta:?}");
    assert!(ripida(&protetta) > ripida(&liscia), "not sharper");
}

#[test]
fn each_zone_moves_its_own_light() {
    // Wide bands, each with a fine pattern on it.
    let luci = [0.006f32, 0.12, 1.6];
    let foto =
        dipinta(|x, y| [luci[x / 32] * if (x / 2 + y / 2) % 2 == 0 { 1.12 } else { 0.9 }; 3]);
    let misura = |s: &DevelopSettings| {
        let img = sviluppa(&foto, s);
        [16, 48, 80].map(|cx: usize| {
            let v: Vec<f32> = (24..40)
                .flat_map(|y| (cx - 6..cx + 6).map(move |x| y * 96 + x))
                .map(|i| f32::from(img[i][1]))
                .collect();
            let media = v.iter().sum::<f32>() / v.len() as f32;
            let salto = v.iter().map(|p| (p - media).abs()).sum::<f32>() / v.len() as f32;
            (media, salto)
        })
    };
    let ferma = misura(&con(|_| ()));
    let ombre = misura(&con(|s| s.zones.shadows = 100.0));
    let mezzi = misura(&con(|s| s.zones.midtones = 100.0));
    let alte = misura(&con(|s| s.zones.highlights = 100.0));
    eprintln!("{ferma:?}\n{ombre:?}\n{mezzi:?}\n{alte:?}");
    assert!(ombre[0].0 > ferma[0].0 + 6.0 && ombre[0].1 > ferma[0].1 * 1.2);
    assert!((ombre[2].0 - ferma[2].0).abs() < 1.5);
    assert!(mezzi[1].1 > ferma[1].1 * 1.2 && (mezzi[1].0 - ferma[1].0).abs() < 12.0);
    assert!(alte[2].0 < ferma[2].0 - 6.0 && alte[2].1 > ferma[2].1 * 1.2);
    assert!((alte[0].0 - ferma[0].0).abs() < 1.5);
}

#[test]
fn harmony_draws_colours_together_and_leaves_greys() {
    // Every hue from left to right, at the same strength; the last rows are grey.
    let foto = dipinta(|x, y| {
        let h = x as f32 / 96.0 * std::f32::consts::TAU;
        if y > 56 {
            [0.02 + x as f32 / 200.0; 3]
        } else {
            [0.0, 2.094, 4.189].map(|f| 0.2 + 0.1 * (h - f).cos())
        }
    });
    let ferma = sviluppa(&foto, &con(|_| ()));
    for schema in 0..5 {
        let s = con(|s| {
            s.harmony.amount = 100.0;
            s.harmony.scheme = f64::from(schema);
            s.harmony.hue = 50.0;
        });
        let insieme = sviluppa(&foto, &s);
        // How gathered the hues are: the squares of how many fall in each twelfth of the wheel.
        let raccolte = |img: &[[u8; 4]]| {
            let mut tinte = [0u32; 12];
            for p in &img[32 * 96..33 * 96] {
                let v = [p[0], p[1], p[2]].map(f32::from);
                let (a, b) = (v[0] - 0.5 * (v[1] + v[2]), 0.866 * (v[1] - v[2]));
                let h = b.atan2(a).to_degrees().rem_euclid(360.0);
                tinte[(h / 30.0) as usize % 12] += 1;
            }
            tinte.map(|n| n * n).iter().sum::<u32>()
        };
        assert!(
            raccolte(&insieme) > raccolte(&ferma) * 5 / 4,
            "scheme {schema}: {} of {}",
            raccolte(&insieme),
            raccolte(&ferma)
        );
        assert_eq!(insieme[60 * 96 + 40], ferma[60 * 96 + 40]);
    }
}
