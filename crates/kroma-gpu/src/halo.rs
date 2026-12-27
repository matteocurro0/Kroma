//! The halo around the photo: a small, soft image computed from the developed preview,
//! which the UI stretches behind its glass panels. See `halo.wgsl`.

/// How the halo is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HaloMode {
    /// The photo itself, reduced and blurred.
    #[default]
    Blurred,
    /// The average colours of 4×3 zones of the photo, softly blended.
    Dominant,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct HaloParams {
    brightness: f32,
    saturation: f32,
    _pad: [f32; 2],
}

/// Width of the halo image in pixels; the height follows the preview's aspect ratio.
pub const HALO_WIDTH: u32 = 96;

const WG: u32 = 8;

/// Height of the halo for `preview`'s aspect ratio.
fn altezza(preview: &wgpu::Texture) -> u32 {
    (u64::from(HALO_WIDTH) * u64::from(preview.height()) / u64::from(preview.width().max(1)))
        .clamp(1, 4 * u64::from(HALO_WIDTH)) as u32
}

/// The passes themselves, the same for every preview.
#[derive(Clone)]
struct Passate {
    reduce: wgpu::ComputePipeline,
    blur_h: wgpu::ComputePipeline,
    blur_v: wgpu::ComputePipeline,
    dominant: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
}

impl Passate {
    fn nuove(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.halo.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("halo.wgsl").into()),
        });
        let cache = crate::programmi::di(device);
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: cache.as_ref(),
            })
        };
        Self {
            reduce: pipeline("reduce"),
            blur_h: pipeline("blur_h"),
            blur_v: pipeline("blur_v"),
            dominant: pipeline("dominant"),
            finish: pipeline("finish"),
        }
    }
}

/// Halo pipelines and textures for one preview texture.
pub struct HaloPipeline {
    passate: Passate,
    bg_reduce: wgpu::BindGroup,
    bg_blur_h: wgpu::BindGroup,
    bg_blur_v: wgpu::BindGroup,
    bg_dominant: wgpu::BindGroup,
    bg_finish_a: wgpu::BindGroup,
    bg_finish_b: wgpu::BindGroup,
    params: wgpu::Buffer,
    a: wgpu::Texture,
    output: wgpu::Texture,
    width: u32,
    height: u32,
}

impl HaloPipeline {
    /// Builds the halo passes reading from `preview` (the develop output).
    #[must_use]
    pub fn new(device: &wgpu::Device, preview: &wgpu::Texture) -> Self {
        Self::con(Passate::nuove(device), device, preview)
    }

    /// The halo of a preview of another shape. The passes are kept: compiling them takes long
    /// enough to be seen, and the preview's size changes at every drag and zoom.
    #[must_use]
    pub fn per(&self, device: &wgpu::Device, preview: &wgpu::Texture) -> Self {
        Self::con(self.passate.clone(), device, preview)
    }

    fn con(passate: Passate, device: &wgpu::Device, preview: &wgpu::Texture) -> Self {
        let width = HALO_WIDTH;
        let height = altezza(preview);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let work = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let a = work("kroma.halo_a");
        let b = work("kroma.halo_b");
        // RGBA8 with TEXTURE_BINDING + RENDER_ATTACHMENT, so Slint can import it.
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.halo"),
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
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.halo_params"),
            size: std::mem::size_of::<HaloParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let Passate {
            reduce,
            blur_h,
            blur_v,
            dominant,
            finish,
        } = &passate;
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (pv, av, bv, ov) = (view(preview), view(&a), view(&b), view(&output));
        let tex = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        let group = |p: &wgpu::ComputePipeline, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &p.get_bind_group_layout(0),
                entries,
            })
        };
        let uniform = wgpu::BindGroupEntry {
            binding: 2,
            resource: params.as_entire_binding(),
        };
        let bg_reduce = group(reduce, &[tex(0, &pv), tex(1, &av)]);
        let bg_blur_h = group(blur_h, &[tex(0, &av), tex(1, &bv)]);
        let bg_blur_v = group(blur_v, &[tex(0, &bv), tex(1, &av)]);
        let bg_dominant = group(dominant, &[tex(0, &av), tex(1, &bv)]);
        let bg_finish_a = group(finish, &[tex(0, &av), uniform.clone(), tex(3, &ov)]);
        let bg_finish_b = group(finish, &[tex(0, &bv), uniform, tex(3, &ov)]);

        Self {
            passate,
            bg_reduce,
            bg_blur_h,
            bg_blur_v,
            bg_dominant,
            bg_finish_a,
            bg_finish_b,
            params,
            a,
            output,
            width,
            height,
        }
    }

    /// Reads from a new preview texture of the same shape, keeping the pipelines and the
    /// output (so the UI's image stays valid). `false` when the shape differs: build a new
    /// pipeline instead.
    pub fn cambia_sorgente(&mut self, device: &wgpu::Device, preview: &wgpu::Texture) -> bool {
        if altezza(preview) != self.height {
            return false;
        }
        let pv = preview.create_view(&wgpu::TextureViewDescriptor::default());
        // The reduce pass's destination is texture `a`: take it from the existing group's layout
        // by rebuilding the group with the same second binding.
        let av = self.a.create_view(&wgpu::TextureViewDescriptor::default());
        self.bg_reduce = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.passate.reduce.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&pv),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&av),
                },
            ],
        });
        true
    }

    /// The halo texture (RGBA8, display encoded); clone it to hand it to the UI.
    #[must_use]
    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Halo size in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Recomputes the halo. `intensity` is 0 (black) to 1 (the photo's own brightness),
    /// on the display scale; 0.5 is the design system's default. Run it after the develop
    /// pass, once per edit.
    pub fn run(&self, device: &wgpu::Device, queue: &wgpu::Queue, mode: HaloMode, intensity: f32) {
        let p = HaloParams {
            // The passes work in linear light: convert the display-scale factor.
            brightness: intensity.clamp(0.0, 1.0).powf(2.2),
            saturation: 1.25,
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.halo_encoder"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.halo_pass"),
                timestamp_writes: None,
            });
            let (x, y) = (self.width.div_ceil(WG), self.height.div_ceil(WG));
            let mut step = |pipe: &wgpu::ComputePipeline, bg: &wgpu::BindGroup| {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bg, &[]);
                pass.dispatch_workgroups(x, y, 1);
            };
            step(&self.passate.reduce, &self.bg_reduce);
            match mode {
                HaloMode::Blurred => {
                    step(&self.passate.blur_h, &self.bg_blur_h);
                    step(&self.passate.blur_v, &self.bg_blur_v);
                    step(&self.passate.finish, &self.bg_finish_a);
                }
                HaloMode::Dominant => {
                    step(&self.passate.dominant, &self.bg_dominant);
                    step(&self.passate.finish, &self.bg_finish_b);
                }
            }
        }
        queue.submit(Some(enc.finish()));
    }
}
