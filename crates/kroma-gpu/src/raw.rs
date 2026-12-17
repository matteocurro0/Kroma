//! From a RAW file's sensor data to scene-linear Rec.709 on the GPU, once per opened
//! photo (see `raw.wgsl`). The result feeds [`crate::DevelopPipeline::con_ingresso`].

use kroma_raw::SensorImage;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    cfa_w: u32,
    cfa_h: u32,
    scala: u32,
    orientamento: u32,
    bayer: u32,
    _pad: [u32; 3],
    bilanciamento: [f32; 4],
    m0: [f32; 4],
    m1: [f32; 4],
    m2: [f32; 4],
    cfa: [u32; 36],
}

const WG: u32 = 16;

/// The scene-linear image of one RAW file, at preview size.
pub struct RawPipeline {
    output: wgpu::Texture,
}

impl RawPipeline {
    /// Uploads `img`, demosaics and converts it, oriented, so that its long edge is at most
    /// `lato_max` (full resolution when the sensor is smaller). Submits the work and returns;
    /// the output is ready for any pass submitted after it.
    ///
    /// # Errors
    /// Never at present; kept for device failures the caller should show.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        img: &SensorImage,
        lato_max: u32,
    ) -> Result<Self, String> {
        let limite = device.limits().max_texture_dimension_2d;
        // Bigger than the GPU can hold (medium format on an 8192 px limit): bin on the
        // CPU first. The preview never needs those photosites anyway.
        if let Some(ridotta) = img.ridotta(limite) {
            return Self::new(device, queue, &ridotta, lato_max);
        }
        let lineare = img.canali == 3;
        let bayer = img.cfa_w == 2 && img.cfa_h == 2 && {
            let mut n = [0; 3];
            img.cfa.iter().for_each(|&c| n[usize::from(c.min(2))] += 1);
            n == [1, 2, 1]
        };

        // Photosites per output pixel: 1 at full resolution; for Bayer a multiple of the
        // pattern so every block holds each colour.
        let lato = img.width.max(img.height);
        let mut scala = lato.div_ceil(lato_max.max(1)).max(1);
        if scala > 1 && !lineare {
            let periodo = img.cfa_w.max(img.cfa_h).max(1);
            if bayer {
                scala = scala.div_ceil(2) * 2;
            } else if scala < periodo.min(3) {
                scala = periodo.min(3);
            }
        }
        let (gw, gh) = (img.width / scala, img.height / scala);
        let ruotata = img.orientamento >= 5;
        let (dst_w, dst_h) = if ruotata { (gh, gw) } else { (gw, gh) };

        let size = wgpu::Extent3d {
            width: img.width,
            height: img.height,
            depth_or_array_layers: 1,
        };
        let (formato, byte_per_px, dati): (_, u32, Vec<f32>) = if lineare {
            let rgba = img
                .dati
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 1.0])
                .collect();
            (wgpu::TextureFormat::Rgba32Float, 16, rgba)
        } else {
            (wgpu::TextureFormat::R32Float, 4, Vec::new())
        };
        let sensore = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.sensor"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: formato,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            sensore.as_image_copy(),
            if lineare {
                bytemuck::cast_slice(&dati)
            } else {
                bytemuck::cast_slice(&img.dati)
            },
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(img.width * byte_per_px),
                rows_per_image: Some(img.height),
            },
            size,
        );

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.scene_linear_raw"),
            size: wgpu::Extent3d {
                width: dst_w.max(1),
                height: dst_h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let mut cfa = [1u32; 36];
        for (i, c) in img.cfa.iter().take(36).enumerate() {
            cfa[i] = u32::from(*c);
        }
        let m = img.camera_a_709;
        let params = Params {
            src_w: img.width,
            src_h: img.height,
            dst_w,
            dst_h,
            cfa_w: img.cfa_w.max(1),
            cfa_h: img.cfa_h.max(1),
            scala,
            orientamento: u32::from(img.orientamento),
            bayer: u32::from(bayer),
            _pad: [0; 3],
            bilanciamento: [
                img.bilanciamento[0],
                img.bilanciamento[1],
                img.bilanciamento[2],
                img.esposizione_base.exp2(),
            ],
            m0: [m[0][0], m[0][1], m[0][2], 0.0],
            m1: [m[1][0], m[1][1], m[1][2], 0.0],
            m2: [m[2][0], m[2][1], m[2][2], 0.0],
            cfa,
        };
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.raw_params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buf, 0, bytemuck::bytes_of(&params));

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.raw.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("raw.wgsl").into()),
        });
        let entry = if lineare {
            "lineare"
        } else if scala > 1 {
            "ridotto"
        } else {
            "pieno"
        };
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let sv = sensore.create_view(&wgpu::TextureViewDescriptor::default());
        let ov = output.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kroma.raw_bind"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&sv),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&ov),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buf.as_entire_binding(),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.raw_encoder"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.raw_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(dst_w.div_ceil(WG), dst_h.div_ceil(WG), 1);
        }
        queue.submit(Some(enc.finish()));
        Ok(Self { output })
    }

    /// The scene-linear Rec.709 texture (`Rgba16Float`), oriented.
    #[must_use]
    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Consumes the pipeline, keeping only its output for the develop pass.
    #[must_use]
    pub fn into_output(self) -> wgpu::Texture {
        self.output
    }
}
