//! Exposure must be able to take a photo to white in SDR, on the CPU and on the graphics card
//! alike. Run with `LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` where there is no graphics card (Mesa's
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
    let instance = wgpu::Instance::default();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        eprintln!("no GPU adapter, skipping");
        return;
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
