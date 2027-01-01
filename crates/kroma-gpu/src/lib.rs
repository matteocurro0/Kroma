//! Kroma's own GPU passes, beside LightCraft's develop pipeline: the soft halo the UI shows
//! around the photo ([`HaloPipeline`]), the clipping warning ([`TagliPipeline`]) and the dust view
//! ([`PolverePipeline`]), the vectorscope ([`VettoriPipeline`]), all computed from the developed preview texture.

#[cfg(any(target_os = "android", target_os = "linux"))]
mod coda;
mod halo;
mod polvere;
pub mod programmi;
mod tagli;
mod vettori;

#[cfg(any(target_os = "android", target_os = "linux"))]
pub use coda::istanza_ordinata;
pub use halo::{HALO_WIDTH, HaloMode, HaloPipeline};
pub use polvere::PolverePipeline;
pub use tagli::TagliPipeline;
pub use vettori::{VETTORI_LATO, VettoriPipeline};

pub use wgpu;

/// Requests a device with the WebGPU baseline limits the kernels need (storage textures).
/// Use it for headless work; the app uses the UI's device instead.
pub fn headless_device()
-> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("kroma.headless"),
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))?;
    Ok((adapter, device, queue))
}

/// Reads an `Rgba8Unorm` texture back to memory (tests and headless checks).
pub fn read_texture_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let (w, h) = (texture.width(), texture.height());
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = (w * 4).div_ceil(align) * align;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kroma.readback"),
        size: u64::from(padded * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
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
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = buf.slice(..).get_mapped_range()?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * padded) as usize;
        out.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A preview texture: left half red, right half blue (sRGB-encoded, like LightCraft's).
    fn split(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
        let (w, h) = (192u32, 128u32);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                px.extend_from_slice(if x < w / 2 {
                    &[200, 20, 20, 255]
                } else {
                    &[20, 20, 200, 255]
                });
            }
        }
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test.preview"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            t.as_image_copy(),
            &px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            size,
        );
        t
    }

    #[test]
    fn halo_keeps_the_colours_where_they_are() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let preview = split(&device, &queue);
        let halo = HaloPipeline::new(&device, &preview);
        let (w, h) = halo.size();
        assert_eq!((w, h), (HALO_WIDTH, HALO_WIDTH * 2 / 3));
        for mode in [HaloMode::Blurred, HaloMode::Dominant] {
            halo.run(&device, &queue, mode, 0.5, false);
            let px = read_texture_rgba8(&device, &queue, halo.output()).expect("readback");
            let at = |x: u32| {
                let i = ((h / 2 * w + x) * 4) as usize;
                (px[i], px[i + 2])
            };
            let (lr, lb) = at(2);
            let (rr, rb) = at(w - 3);
            assert!(
                lr > lb + 20,
                "{mode:?}: left should be red, got r{lr} b{lb}"
            );
            assert!(
                rb > rr + 20,
                "{mode:?}: right should be blue, got r{rr} b{rb}"
            );
            // Darker than the photo: intensity 0.5.
            assert!(lr < 200, "{mode:?}: halo not darkened ({lr})");
        }
    }

    /// A new preview of the same shape reuses the pipelines; another shape asks for new ones.
    #[test]
    fn halo_switches_source_only_for_the_same_shape() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let a = split(&device, &queue);
        let mut halo = HaloPipeline::new(&device, &a);
        assert!(halo.cambia_sorgente(&device, &split(&device, &queue)));
        let quadrata = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        assert!(!halo.cambia_sorgente(&device, &quadrata));
    }

    /// Another photo's halo starts as the one before and ends as its own.
    #[test]
    fn halo_goes_from_one_photo_to_the_next() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let mut halo = HaloPipeline::new(&device, &split(&device, &queue));
        let leggi = |halo: &HaloPipeline| {
            halo.run(&device, &queue, HaloMode::Blurred, 0.5, false);
            read_texture_rgba8(&device, &queue, halo.output()).expect("readback")
        };
        let prima = leggi(&halo);
        let nera = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 60,
                height: 40,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mut altra = halo.per(&device, &nera);
        assert!(halo.cambia_sorgente(&device, &nera));
        halo.da_ora(&device, &queue);
        altra.sfuma(1.0);
        for h in [&mut altra, &mut halo] {
            assert!(leggi(h).iter().zip(&prima).all(|(a, b)| a.abs_diff(*b) < 2));
            h.sfuma(0.5);
            assert!(
                leggi(h)
                    .chunks(4)
                    .zip(prima.chunks(4))
                    .all(|(a, b)| a[0].abs_diff(b[0] / 2) < 3)
            );
            h.sfuma(0.0);
            assert!(leggi(h).chunks(4).all(|p| p[..3] == [0, 0, 0]));
        }
    }

    /// Clipped highlights turn red, clipped shadows blue, the rest stays transparent.
    #[test]
    fn clipping_marks_only_the_clipped_pixels() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let px: [u8; 12] = [255, 128, 20, 255, 0, 0, 0, 255, 120, 120, 120, 255];
        let size = wgpu::Extent3d {
            width: 3,
            height: 1,
            depth_or_array_layers: 1,
        };
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            t.as_image_copy(),
            &px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(12),
                rows_per_image: Some(1),
            },
            size,
        );
        let out = TagliPipeline::new(&device).run(&device, &queue, &t);
        let o = read_texture_rgba8(&device, &queue, &out).expect("readback");
        assert!(
            o[0] > 200 && o[3] == 255,
            "highlight not red: {:?}",
            &o[..4]
        );
        assert!(o[6] > 200 && o[7] == 255, "shadow not blue: {:?}", &o[4..8]);
        assert_eq!(o[11], 0, "mid grey marked: {:?}", &o[8..12]);
    }
}
