//! Masks on the graphics card must be the masks of the CPU, the brush above all: its kernel is
//! Kroma's. Run with `LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` where there is no graphics card (Mesa's
//! lavapipe); skipped when there is no Vulkan at all.

use kroma_motore::gpu::{self, wgpu};
use kroma_motore::maschere::{self, BrushStroke, Mask, MaskOp, MaskShape, Punta};
use kroma_motore::{
    DevelopSettings, Foto, RenderRequest, Rgb32f, Risultato, SourceInfo, StageCache, Velo,
};
use std::sync::Arc;

/// Hills of grey and colour, so that ranges and Auto Mask have something to tell apart.
fn paesaggio(w: usize, h: usize) -> Foto {
    let data = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            let v = 0.05 + 0.5 * x * y + if x > 0.55 { 0.25 } else { 0.0 };
            [v, v * (0.6 + 0.4 * y), v * (1.2 - 0.7 * x)]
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

fn pt((x, y): (f64, f64)) -> maschere::Point {
    maschere::Point::new(x, y)
}

fn tratto(da: (f64, f64), a: (f64, f64), n: usize, punta: Punta, cancella: bool) -> BrushStroke {
    let p = |k: usize| {
        let t = k as f64 / n as f64;
        (
            da.0 + (a.0 - da.0) * t,
            da.1 + (a.1 - da.1) * t + 0.06 * (t * 19.0).sin(),
        )
    };
    let mut t = punta.tratto(pt(p(0)), cancella);
    for k in 1..=n {
        maschere::continua(&mut t, pt(p(k)));
    }
    t
}

fn con(forme: Vec<(MaskOp, MaskShape)>) -> DevelopSettings {
    let mut s = DevelopSettings::default();
    let mut forme = forme.into_iter();
    let i = maschere::aggiungi(&mut s, forme.next().expect("a shape").1);
    for (op, f) in forme {
        maschere::aggiungi_parte(&mut s.masks[i], op, f);
    }
    maschere::imposta(&mut s.masks[i], "mask.exposure", 1.5);
    maschere::imposta(&mut s.masks[i], "mask.saturation", -60.0);
    s
}

#[test]
fn masks_are_the_same_on_the_gpu() {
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
    if let Err(e) = gpu::adopt_window_device(device.clone(), queue.clone(), info) {
        eprintln!("{e}, skipping");
        return;
    }
    let foto = paesaggio(900, 600);
    let fine = Punta {
        misura: 0.004,
        ..Punta::default()
    };
    let larga = Punta {
        misura: 0.09,
        flusso: 35.0,
        densita: 70.0,
        ..Punta::default()
    };
    let attenta = Punta {
        automatica: true,
        ..Punta::default()
    };
    let lineare = MaskShape::Linear {
        start: pt((0.2, 0.2)),
        end: pt((0.7, 0.8)),
    };
    let casi: Vec<(&str, DevelopSettings)> = vec![
        (
            "a thin long stroke and a wide one, with an eraser",
            con(vec![(
                MaskOp::Add,
                MaskShape::Brush {
                    strokes: vec![
                        tratto((0.05, 0.3), (0.95, 0.35), 900, fine, false),
                        tratto((0.1, 0.7), (0.9, 0.6), 200, larga, false),
                        tratto((0.4, 0.1), (0.5, 0.9), 200, Punta::default(), true),
                    ],
                },
            )]),
        ),
        (
            "auto mask",
            con(vec![(
                MaskOp::Add,
                MaskShape::Brush {
                    strokes: vec![tratto((0.2, 0.4), (0.8, 0.5), 200, attenta, false)],
                },
            )]),
        ),
        (
            "a gradient less a brush, crossed with a brightness range",
            con(vec![
                (MaskOp::Add, lineare),
                (
                    MaskOp::Subtract,
                    MaskShape::Brush {
                        strokes: vec![tratto((0.1, 0.4), (0.9, 0.4), 100, larga, false)],
                    },
                ),
                (
                    MaskOp::Intersect,
                    MaskShape::LuminanceRange {
                        lo: 0.45,
                        hi: 0.6,
                        lo_feather: 0.1,
                        hi_feather: 0.1,
                    },
                ),
            ]),
        ),
    ];
    let req = RenderRequest::fit(900, 900);
    for (nome, s) in &casi {
        let cpu = kroma_motore::sulla_cpu(&foto, s, &req);
        let su_gpu = gpu::render(&foto.sorgente, &foto.info, s, &req, None).expect("render");
        let senza = kroma_motore::sulla_cpu(&foto, &DevelopSettings::default(), &req);
        let diff = |a: &[[u8; 4]], b: &[[u8; 4]]| -> Vec<u8> {
            a.iter()
                .zip(b)
                .map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0))
                .collect()
        };
        let d = diff(&cpu.data, &su_gpu.image.data);
        let (peggio, media) = (
            *d.iter().max().expect("pixels"),
            d.iter().map(|&v| f64::from(v)).sum::<f64>() / d.len() as f64,
        );
        let effetto = diff(&cpu.data, &senza.data)
            .iter()
            .filter(|&&v| v > 8)
            .count();
        assert!(effetto > 5000, "{nome}: the mask does nothing");
        assert!(
            peggio <= 3 && media < 0.2,
            "{nome}: worst {peggio}, mean {media:.3}"
        );
    }

    // The veil comes beside an untouched photo, and is the mask.
    let s = &casi[0].1;
    let velo = Velo {
        maschera: s.masks[0].id,
        colore: [220, 40, 30],
    };
    let cache = StageCache::default();
    let Risultato::Texture { texture, velo, .. } = kroma_motore::sviluppa_con_velo(
        &foto,
        s,
        (900, 900),
        None,
        kroma_motore::Sopra {
            velo: Some(velo),
            prova: None,
            ..Default::default()
        },
        &cache,
    ) else {
        panic!("the preview left the GPU");
    };
    let velo = velo.expect("a veil");
    assert_eq!(velo.size(), texture.size());
    // A hidden mask has none.
    let mut nascosta = s.clone();
    nascosta.masks[0] = Mask {
        visible: false,
        ..nascosta.masks[0].clone()
    };
    let r = kroma_motore::sviluppa_con_velo(
        &foto,
        &nascosta,
        (900, 900),
        None,
        kroma_motore::Sopra {
            velo: Some(Velo {
                maschera: 1,
                colore: [220, 40, 30],
            }),
            prova: None,
            ..Default::default()
        },
        &cache,
    );
    assert!(matches!(r, Risultato::Texture { velo: None, .. }));
}
