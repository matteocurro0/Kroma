//! The HDR preview that stays on the window's GPU must be the picture a readback gives. Run with
//! `LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` where there is no graphics card (Mesa's lavapipe); skipped
//! when there is no Vulkan at all or no `KROMA_RAW_SAMPLES`.

use kroma_motore::gpu::{self, wgpu};
use kroma_motore::{FotoHdr, Risultato, StageCache, carica, develop, imposta, imposta_opzione};
use std::time::Instant;

fn leggi(device: &wgpu::Device, queue: &wgpu::Queue, t: &wgpu::Texture, bpp: u32) -> Vec<u8> {
    let (w, h) = (t.width(), t.height());
    let riga = (w * bpp).next_multiple_of(256);
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(riga * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(riga),
                rows_per_image: Some(h),
            },
        },
        t.size(),
    );
    queue.submit(Some(enc.finish()));
    buf.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let dati = buf.slice(..).get_mapped_range().expect("range");
    dati.chunks(riga as usize)
        .flat_map(|r| r[..(w * bpp) as usize].to_vec())
        .collect()
}

#[test]
fn hdr_on_the_gpu_equals_a_readback() {
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        eprintln!("KROMA_RAW_SAMPLES not set, skipping");
        return;
    };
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
    let foto = carica(&std::path::Path::new(&dir).join("IMG_1813.CR2"), 3600).expect("open");
    let mut s = foto.impostazioni_iniziali();
    imposta_opzione(&mut s, "hdr.enabled", true);
    let lato: u32 = std::env::var("KROMA_LATO")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(901);
    // One cache each: the second render must not profit from the first's stages.
    let (cache, cache_letto) = (StageCache::default(), StageCache::default());
    let mut req = kroma_motore::RenderRequest::fit(lato as usize, lato as usize);
    req.depth = kroma_motore::Profondita::F32Hdr;
    // As while dragging the exposure: the same photo, one setting moving.
    let muovi = |s: &mut develop::DevelopSettings, i: usize| {
        imposta(s, &foto, "light.exposure", 1.0 + i as f64 * 0.05);
    };
    let (mut su_gpu, mut letto) = (Vec::new(), Vec::new());
    for i in 0..5 {
        muovi(&mut s, i);
        let t = Instant::now();
        let r = kroma_motore::sviluppa_hdr(&foto, &s, lato, lato, None, Default::default(), &cache);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        su_gpu.push(t.elapsed().as_secs_f64() * 1e3);
        let (Risultato::Texture { texture, .. }, Some(FotoHdr::Texture(hdr))) = r else {
            panic!("the HDR preview left the GPU");
        };
        let t = Instant::now();
        let r =
            gpu::render(&foto.sorgente, &foto.info, &s, &req, Some(&cache_letto)).expect("render");
        letto.push(t.elapsed().as_secs_f64() * 1e3);
        if i > 0 {
            continue;
        }
        let kroma_motore::Campioni::F32(attesi) = r.deep.expect("float").samples else {
            panic!("no floats");
        };
        let mezzi = leggi(&device, &queue, &hdr, 8);
        assert_eq!(hdr.format(), wgpu::TextureFormat::Rgba16Float);
        assert_eq!(mezzi.len() / 8, attesi.len() / 3);
        let (mut massimo, mut peggio) = (0.0f32, 0.0f32);
        for (px, a) in mezzi
            .as_chunks::<8>()
            .0
            .iter()
            .zip(attesi.as_chunks::<3>().0)
        {
            for (k, a) in a.iter().enumerate() {
                let v = half::f16::from_le_bytes([px[2 * k], px[2 * k + 1]]).to_f32();
                massimo = massimo.max(v);
                peggio = peggio.max((v - a).abs() / a.max(0.01));
            }
        }
        assert!(peggio < 0.002, "a pixel differs by {peggio}");
        assert!(massimo > 1.05, "no highlight above SDR white: {massimo}");
        let otto = leggi(&device, &queue, &texture, 4);
        let diff = otto
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&r.image.data)
            .flat_map(|(a, b)| (0..4).map(move |k| a[k].abs_diff(b[k])))
            .max();
        assert!(diff <= Some(1), "the 8-bit copy differs by {diff:?}");
    }
    su_gpu.remove(0);
    letto.remove(0);
    let media = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    eprintln!(
        "{lato}px: on the GPU {:.0} ms, with readback {:.0} ms",
        media(&su_gpu),
        media(&letto)
    );
}
