//! Headless mode: time the develop kernel and dump its output, without any window.

use crate::pipeline::{DevelopParams, DevelopPipeline};
use slint::wgpu_30::wgpu;
use std::time::Instant;

fn headless_device()
-> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("kroma.bench"),
        required_limits: adapter.limits(),
        ..Default::default()
    }))?;
    Ok((adapter, device, queue))
}

/// Times the develop pass at each `(width, height)`; prints ms per pass and passes/s.
pub fn run(sizes: &[(u32, u32)], iterations: u32) -> Result<(), Box<dyn std::error::Error>> {
    let (adapter, device, queue) = headless_device()?;
    let info = adapter.get_info();
    println!(
        "adapter: {} ({:?}, {:?})",
        info.name, info.backend, info.device_type
    );

    for &(w, h) in sizes {
        let t0 = Instant::now();
        let pipe = DevelopPipeline::new(&device, &queue, w, h);
        device.poll(wgpu::PollType::wait_indefinitely())?;
        let setup_ms = t0.elapsed().as_secs_f64() * 1e3;

        let mut params = DevelopParams::default();
        // Warm-up: shader compilation and first-use costs.
        for _ in 0..3 {
            pipe.run(&device, &queue, &params);
        }
        device.poll(wgpu::PollType::wait_indefinitely())?;

        let t = Instant::now();
        for i in 0..iterations {
            params.exposure_ev = (i as f32 * 0.05).sin();
            pipe.run(&device, &queue, &params);
            device.poll(wgpu::PollType::wait_indefinitely())?;
        }
        let per = t.elapsed().as_secs_f64() * 1e3 / f64::from(iterations);
        println!(
            "{w}x{h} ({:.1} MP): {per:.2} ms/pass, {:.0} passes/s  [scene upload {setup_ms:.0} ms]",
            f64::from(w * h) / 1e6,
            1000.0 / per
        );
    }
    Ok(())
}

/// Renders one frame with `params` and writes it as an 8-bit sRGB PNG.
pub fn dump(
    path: &str,
    w: u32,
    h: u32,
    params: DevelopParams,
) -> Result<(), Box<dyn std::error::Error>> {
    let (_adapter, device, queue) = headless_device()?;
    let pipe = DevelopPipeline::new(&device, &queue, w, h);
    pipe.run(&device, &queue, &params);

    let padded =
        (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kroma.readback"),
        size: u64::from(padded * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        pipe.output().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(enc.finish()));
    buf.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("readback map failed"));
    device.poll(wgpu::PollType::wait_indefinitely())?;

    let data = buf.slice(..).get_mapped_range()?;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * padded) as usize;
        rgba.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba)?;
    println!("wrote {path} ({w}x{h})");
    Ok(())
}
