//! Through a monitor's profile the photo must be the same from the CPU and from the graphics
//! card, and what is kept or exported must not change. Alone in its file: the profile in use is
//! one for the whole process.

use kroma_motore::gpu::{self, wgpu};
use kroma_motore::schermo::{self, Schermo};
use kroma_motore::{DevelopSettings, Rgba8, Risultato, Sopra, StageCache, sviluppa_con_velo};
use std::path::Path;
use std::sync::Arc;

/// An ICC profile of a monitor with these primaries (chromaticities) and a pure power curve.
fn profilo(gamma: f32) -> Vec<u8> {
    lightcraft_codecs::icc::write_matrix_trc(
        &lightcraft_color::DISPLAY_P3,
        &lightcraft_codecs::space::Trc::Gamma(gamma),
    )
}

/// A profile that tells the same kind of monitor by tables instead.
fn profilo_a_tabelle() -> Vec<u8> {
    use craft_cms::pipeline::Stage;
    use craft_cms::profile::{Lut, LutKind};
    use craft_cms::{Builtin, Curve};
    let xyz = lightcraft_color::bradford(lightcraft_color::D65, lightcraft_color::D50)
        .mul(&lightcraft_color::DISPLAY_P3.to_xyz());
    let tavola = |m: lightcraft_color::Mat3, k: f64, prima: Curve, dopo: Curve| Lut {
        kind: LutKind::Ab,
        inputs: 3,
        outputs: 3,
        stages: vec![
            Stage::Curves(vec![prima.clone(), prima.clone(), prima]),
            Stage::Matrix {
                rows: 3,
                cols: 3,
                m: m.0.iter().flatten().map(|v| v * k).collect(),
                offset: vec![0.0; 3],
            },
            Stage::Curves(vec![dopo.clone(), dopo.clone(), dopo]),
        ],
    };
    let k = 32768.0 / 65535.0;
    let a = tavola(xyz, k, Curve::Gamma(1.8), Curve::Identity);
    let b = tavola(
        xyz.inverse().expect("invertible"),
        1.0 / k,
        Curve::Identity,
        Curve::Gamma(1.0 / 1.8),
    );
    let mut p = Builtin::Srgb.profile().clone();
    p.class = craft_cms::ProfileClass::Display;
    p.matrix = None;
    p.trc = None;
    p.a2b[0] = Some(a.clone());
    p.a2b[1] = Some(a);
    p.b2a[0] = Some(b.clone());
    p.b2a[1] = Some(b);
    p.with_encoded_bytes().to_bytes().to_vec()
}

fn leggi(d: &wgpu::Device, q: &wgpu::Queue, t: &wgpu::Texture) -> Vec<[u8; 4]> {
    let (w, h) = (t.width(), t.height());
    let riga = (w * 4).next_multiple_of(256);
    let b = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(riga * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = d.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &b,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(riga),
                rows_per_image: None,
            },
        },
        t.size(),
    );
    q.submit(Some(e.finish()));
    b.map_async(wgpu::MapMode::Read, .., |r| r.expect("mapped"));
    d.poll(wgpu::PollType::wait_indefinitely()).expect("polled");
    let v = b.get_mapped_range(..).expect("mapped");
    (0..h)
        .flat_map(|y| {
            let da = (y * riga) as usize;
            v[da..da + (w * 4) as usize].as_chunks::<4>().0.to_vec()
        })
        .collect()
}

#[test]
fn photos_go_through_the_monitor_profile() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
    let foto = kroma_motore::carica(&p, 400).expect("opens");
    let s = DevelopSettings::default();
    // The processor, until the window's device is there.
    gpu::set_enabled(false);
    let fai = || {
        sviluppa_con_velo(
            &foto,
            &s,
            (256, 256),
            None,
            Sopra::default(),
            &StageCache::default(),
        )
    };
    let pixel = |r: Risultato| match r {
        Risultato::Pixel { immagine, .. } => immagine,
        Risultato::Texture { .. } => unreachable!("no window yet"),
    };
    let normale = pixel(fai());
    schermo::usa(Some(Arc::new(
        Schermo::da_byte(&profilo(1.8)).expect("a profile"),
    )));
    let sul_monitor = pixel(fai());
    // Through the usual way, from sRGB: the same but for the colours sRGB does not hold.
    let mut attesa: Rgba8 = normale.clone();
    schermo::adatta(&mut attesa);
    let lontani = |a: &[[u8; 4]], b: &[[u8; 4]], piu_di: u8| {
        a.iter()
            .zip(b)
            .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > piu_di))
            .count()
    };
    let n = normale.data.len();
    assert!(
        lontani(&normale.data, &sul_monitor.data, 6) > n / 2,
        "it changes"
    );
    let l = lontani(&attesa.data, &sul_monitor.data, 4);
    assert!(l < n / 25, "{l} of {n} are not what the profile says");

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
    gpu::set_enabled(true);
    if let Err(e) = gpu::adopt_window_device(device.clone(), queue.clone(), info) {
        eprintln!("{e}, skipping");
        return;
    }
    let Risultato::Texture { texture, .. } = fai() else {
        panic!("developed on the window's GPU");
    };
    let sulla_scheda = leggi(&device, &queue, &texture);
    let l = lontani(&sulla_scheda, &sul_monitor.data, 3);
    assert!(l < n / 200, "{l} of {n} differ between CPU and GPU");

    schermo::usa(Some(Arc::new(
        Schermo::da_byte(&profilo_a_tabelle()).expect("a profile"),
    )));
    let Risultato::Texture { texture, .. } = fai() else {
        panic!("developed on the window's GPU");
    };
    let l = lontani(&leggi(&device, &queue, &texture), &sul_monitor.data, 4);
    assert!(l < n / 50, "{l} of {n} differ through the tables");
}
