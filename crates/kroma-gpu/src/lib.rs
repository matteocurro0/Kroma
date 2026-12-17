//! Kroma's GPU develop pipeline: compute passes from a linear image to a display texture.
//!
//! The output texture is created with `TEXTURE_BINDING`, so a UI renderer on the same
//! device can sample it in place (zero copy). The app hands it to Slint; headless code
//! reads it back with [`DevelopPipeline::read_rgba8`].
//!
//! Status: one kernel (`develop.wgsl`) covers white balance, exposure, contrast,
//! highlights, shadows and saturation. Whites, blacks, texture, clarity, dehaze and
//! vibrance are stored by `kroma-edit` but not rendered yet. [`HaloPipeline`] makes the
//! soft halo the UI shows around the photo.

mod halo;
mod raw;

pub use halo::{HALO_WIDTH, HaloMode, HaloPipeline};
use kroma_edit::{DevelopSettings, Param};
use kroma_raw::LinearImage;
pub use raw::RawPipeline;

pub use wgpu;

/// Uniform block of the develop kernel. Layout matches `Params` in `develop.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[allow(missing_docs)]
pub struct DevelopParams {
    pub exposure_ev: f32,
    pub temperature: f32,
    pub tint: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    pub _pad: f32,
}

impl From<&DevelopSettings> for DevelopParams {
    fn from(s: &DevelopSettings) -> Self {
        Self {
            exposure_ev: s.get(Param::Exposure),
            temperature: s.get(Param::Temperature),
            tint: s.get(Param::Tint),
            contrast: s.get(Param::Contrast),
            highlights: s.get(Param::Highlights),
            shadows: s.get(Param::Shadows),
            saturation: s.get(Param::Saturation),
            _pad: 0.0,
        }
    }
}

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

/// Compute pipeline plus the textures of one image.
pub struct DevelopPipeline {
    // Kept alive: the scene-linear input the bind group reads.
    _input: wgpu::Texture,
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    params_buf: wgpu::Buffer,
    output: wgpu::Texture,
    width: u32,
    height: u32,
}

const WORKGROUP: u32 = 16;

impl DevelopPipeline {
    /// Uploads `image` and builds the compute pipeline.
    #[must_use]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, image: &LinearImage) -> Self {
        let (width, height) = (image.width, image.height);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let input = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.scene_linear"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &input,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&image.rgba_f16),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 8),
                rows_per_image: Some(height),
            },
            size,
        );
        Self::con_ingresso(device, input)
    }

    /// Builds the develop pass over an existing scene-linear Rec.709 texture (`Rgba16Float`,
    /// `TEXTURE_BINDING`), such as [`RawPipeline::output`]. The output has its size.
    #[must_use]
    pub fn con_ingresso(device: &wgpu::Device, input: wgpu::Texture) -> Self {
        let (width, height) = (input.width(), input.height());
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.preview_display"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.develop_params"),
            size: std::mem::size_of::<DevelopParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("develop.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kroma.develop_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kroma.develop_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("kroma.develop_pipeline"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let in_view = input.create_view(&wgpu::TextureViewDescriptor::default());
        let out_view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kroma.develop_bind_group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&in_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params_buf.as_entire_binding(),
                },
            ],
        });

        Self {
            _input: input,
            pipeline,
            bind_group,
            params_buf,
            output,
            width,
            height,
        }
    }

    /// The display texture; clone it to hand it to the UI.
    #[must_use]
    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Output size in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Records and submits one develop pass. Returns once submitted, not once finished.
    pub fn run(&self, device: &wgpu::Device, queue: &wgpu::Queue, params: &DevelopParams) {
        queue.write_buffer(&self.params_buf, 0, bytemuck::bytes_of(params));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.develop_encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.develop_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.dispatch_workgroups(
                self.width.div_ceil(WORKGROUP),
                self.height.div_ceil(WORKGROUP),
                1,
            );
        }
        queue.submit(Some(encoder.finish()));
    }

    /// Copies the output texture back to the CPU as tightly packed RGBA8 (sRGB encoded).
    /// For tests, export and headless tools; the UI never needs this.
    pub fn read_rgba8(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        read_texture_rgba8(device, queue, &self.output)
    }
}

/// Copies an RGBA8 texture (with `COPY_SRC`) back to the CPU, tightly packed.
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

    /// A uniform linear grey image.
    fn flat(value: f32) -> LinearImage {
        let px = [value, value, value, 1.0].map(|v| half::f16::from_f32(v).to_bits());
        LinearImage {
            width: 32,
            height: 16,
            rgba_f16: px.repeat(32 * 16),
        }
    }

    fn render(image: &LinearImage, settings: &DevelopSettings) -> Option<Vec<u8>> {
        // CI machines may have no GPU and no software Vulkan: skip rather than fail.
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return None;
        };
        let pipe = DevelopPipeline::new(&device, &queue, image);
        pipe.run(&device, &queue, &DevelopParams::from(settings));
        Some(pipe.read_rgba8(&device, &queue).expect("readback"))
    }

    #[test]
    fn neutral_stays_neutral_and_exposure_brightens() {
        let img = flat(0.18);
        let Some(base) = render(&img, &DevelopSettings::default()) else {
            return;
        };
        let (r, g, b) = (base[0], base[1], base[2]);
        assert!(
            r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
            "grey drifted: {r} {g} {b}"
        );
        assert!((60..200).contains(&g), "mid grey rendered as {g}");

        let mut brighter = DevelopSettings::default();
        brighter.set(Param::Exposure, 1.0);
        let Some(up) = render(&img, &brighter) else {
            return;
        };
        assert!(up[1] > g + 10, "+1 EV did not brighten: {g} -> {}", up[1]);
    }

    /// Left half red, right half blue.
    fn split() -> LinearImage {
        let (w, h) = (192, 128);
        let mut px = Vec::with_capacity(w * h * 4);
        for _ in 0..h {
            for x in 0..w {
                let c = if x < w / 2 {
                    [0.6, 0.02, 0.02, 1.0]
                } else {
                    [0.02, 0.02, 0.6, 1.0]
                };
                px.extend(c.map(|v: f32| half::f16::from_f32(v).to_bits()));
            }
        }
        LinearImage {
            width: w as u32,
            height: h as u32,
            rgba_f16: px,
        }
    }

    #[test]
    fn halo_keeps_the_colours_where_they_are() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let pipe = DevelopPipeline::new(&device, &queue, &split());
        pipe.run(&device, &queue, &DevelopParams::default());
        let halo = HaloPipeline::new(&device, pipe.output());
        let (w, h) = halo.size();
        assert_eq!((w, h), (HALO_WIDTH, HALO_WIDTH * 2 / 3));
        for mode in [HaloMode::Blurred, HaloMode::Dominant] {
            halo.run(&device, &queue, mode, 0.5);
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

    /// The real Canon EOS 200D CR2 (see kroma-raw's tests), when KROMA_RAW_SAMPLES is set:
    /// demosaiced and developed; saved as PNG when KROMA_SAVE_PNG names a file.
    #[test]
    fn canon_200d_develops_to_a_plausible_picture() {
        let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
            eprintln!("KROMA_RAW_SAMPLES not set, skipping");
            return;
        };
        let Ok(bytes) = std::fs::read(std::path::Path::new(&dir).join("IMG_1813.CR2")) else {
            return;
        };
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let img = kroma_raw::decodifica(&bytes).expect("decode");
        let lato: u32 = std::env::var("KROMA_RAW_LATO")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1500);
        let raw = RawPipeline::new(&device, &queue, &img, lato).expect("raw pass");
        let (w, h) = (raw.output().width(), raw.output().height());
        assert!(w.max(h) <= lato && w.max(h) > lato / 4, "{w}x{h}");
        let pipe = DevelopPipeline::con_ingresso(&device, raw.into_output());
        pipe.run(&device, &queue, &DevelopParams::default());
        let px = pipe.read_rgba8(&device, &queue).expect("readback");
        if let Some(out) = std::env::var_os("KROMA_SAVE_PNG") {
            let f = std::fs::File::create(out).expect("png file");
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .expect("header")
                .write_image_data(&px)
                .expect("png");
        }
        // Not black, not blown, and no strong colour cast over the whole frame.
        let n = (w * h) as f64;
        let media = |c: usize| px.chunks(4).map(|p| f64::from(p[c])).sum::<f64>() / n;
        let (r, g, b) = (media(0), media(1), media(2));
        assert!((20.0..235.0).contains(&g), "mean green {g}");
        assert!(
            (r - g).abs() < 40.0 && (b - g).abs() < 40.0,
            "cast: r{r:.0} g{g:.0} b{b:.0}"
        );
    }

    /// The raw pass turns each of the eight EXIF orientations upright: two
    /// markers on a black frame land where the EXIF definition puts them.
    #[test]
    fn raw_pass_applies_every_exif_orientation() {
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let (w, h) = (5u32, 3u32);
        let mut dati = vec![0.0f32; (w * h * 3) as usize];
        dati[..3].fill(1.0); // A at (0, 0)
        dati[3..6].fill(0.25); // B at (1, 0)
        let mut img = kroma_raw::SensorImage {
            width: w,
            height: h,
            canali: 3,
            dati,
            cfa: Vec::new(),
            cfa_w: 0,
            cfa_h: 0,
            bilanciamento: [1.0; 3],
            camera_a_709: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            origine_colore: kroma_raw::OrigineColore::Generica,
            orientamento: 1,
            esposizione_base: 0.0,
            fotocamera: String::new(),
        };
        // Where source pixel (x, y) is shown, per the EXIF definition.
        let dove = |o: u8, x: u32, y: u32| match o {
            2 => (w - 1 - x, y),
            3 => (w - 1 - x, h - 1 - y),
            4 => (x, h - 1 - y),
            5 => (y, x),
            6 => (h - 1 - y, x),
            7 => (h - 1 - y, w - 1 - x),
            8 => (y, w - 1 - x),
            _ => (x, y),
        };
        for o in 1..=8u8 {
            img.orientamento = o;
            let raw = RawPipeline::new(&device, &queue, &img, 64).expect("raw pass");
            let (ow, oh) = (raw.output().width(), raw.output().height());
            assert_eq!(
                (ow, oh),
                if o >= 5 { (h, w) } else { (w, h) },
                "size, orientation {o}"
            );
            let pipe = DevelopPipeline::con_ingresso(&device, raw.into_output());
            pipe.run(&device, &queue, &DevelopParams::default());
            let px = pipe.read_rgba8(&device, &queue).expect("readback");
            let g = |(x, y): (u32, u32)| px[((y * ow + x) * 4 + 1) as usize];
            let (a, b) = (dove(o, 0, 0), dove(o, 1, 0));
            let mut resto = 0u8;
            for y in 0..oh {
                for x in 0..ow {
                    if (x, y) != a && (x, y) != b {
                        resto = resto.max(g((x, y)));
                    }
                }
            }
            assert!(
                g(a) > g(b) && g(b) > resto,
                "orientation {o}: A {} B {} rest {resto}",
                g(a),
                g(b)
            );
        }
    }

    /// Every RAW file in KROMA_RAW_SAMPLES decodes and develops; previews go to
    /// KROMA_SAVE_DIR when set.
    #[test]
    fn every_sample_develops() {
        let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
            eprintln!("KROMA_RAW_SAMPLES not set, skipping");
            return;
        };
        let Ok((_, device, queue)) = headless_device() else {
            eprintln!("no wgpu adapter available, skipping GPU test");
            return;
        };
        let mut file: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        file.sort();
        for path in file {
            let bytes = std::fs::read(&path).expect("read");
            if !kroma_raw::e_raw(&bytes) {
                continue;
            }
            let nome = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let img = kroma_raw::decodifica(&bytes).unwrap_or_else(|e| panic!("{nome}: {e}"));
            let lato = std::env::var("KROMA_RAW_LATO")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1200);
            let raw = RawPipeline::new(&device, &queue, &img, lato).expect("raw pass");
            let (w, h) = (raw.output().width(), raw.output().height());
            let pipe = DevelopPipeline::con_ingresso(&device, raw.into_output());
            pipe.run(&device, &queue, &DevelopParams::default());
            let px = pipe.read_rgba8(&device, &queue).expect("readback");
            let n = f64::from(w * h);
            let g = px.chunks(4).map(|p| f64::from(p[1])).sum::<f64>() / n;
            eprintln!(
                "{nome}: {} {}x{} cfa {}x{} wb {:?} colour {:?} orientation {} -> {w}x{h}, mean green {g:.0}",
                img.fotocamera,
                img.width,
                img.height,
                img.cfa_w,
                img.cfa_h,
                img.bilanciamento,
                img.origine_colore,
                img.orientamento
            );
            assert!((5.0..250.0).contains(&g), "{nome}: mean green {g}");
            // The CPU-binned path (sensors beyond the GPU limit) renders the same picture.
            let ridotta = img.ridotta(img.width.max(img.height) / 2).expect("binned");
            let raw = RawPipeline::new(&device, &queue, &ridotta, lato).expect("raw pass");
            let (bw, bh) = (raw.output().width(), raw.output().height());
            let pipe = DevelopPipeline::con_ingresso(&device, raw.into_output());
            pipe.run(&device, &queue, &DevelopParams::default());
            let bpx = pipe.read_rgba8(&device, &queue).expect("readback");
            let medie = |px: &[u8], n: f64| -> [f64; 3] {
                [0, 1, 2].map(|c| px.chunks(4).map(|p| f64::from(p[c])).sum::<f64>() / n)
            };
            let (a, b) = (medie(&px, n), medie(&bpx, f64::from(bw * bh)));
            eprintln!("  binned {bw}x{bh}: {b:.0?} vs {a:.0?}");
            assert!(
                (0..3).all(|c| (a[c] - b[c]).abs() < 4.0),
                "{nome}: binned {b:?} vs {a:?}"
            );
            if let Some(out) = std::env::var_os("KROMA_SAVE_DIR") {
                let f =
                    std::fs::File::create(std::path::Path::new(&out).join(format!("{nome}.png")))
                        .expect("png");
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header()
                    .expect("header")
                    .write_image_data(&px)
                    .expect("png");
            }
        }
    }

    #[test]
    fn warmer_temperature_raises_red_over_blue() {
        let mut warm = DevelopSettings::default();
        warm.set(Param::Temperature, 0.8);
        let Some(px) = render(&flat(0.18), &warm) else {
            return;
        };
        assert!(px[0] > px[2] + 5, "expected red > blue, got {:?}", &px[..3]);
    }
}
