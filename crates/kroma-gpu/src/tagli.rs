//! The clipping warning: an overlay marking clipped highlights (red) and shadows (blue) of a
//! developed preview. See `tagli.wgsl`.

const WG: u32 = 16;

/// The clipping pass, built once per device.
pub struct TagliPipeline {
    pipeline: wgpu::ComputePipeline,
}

impl TagliPipeline {
    /// Builds the pass.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.tagli.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("tagli.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("kroma.tagli"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self { pipeline }
    }

    /// The overlay for `preview` (an `Rgba8Unorm` texture readable by shaders): same size,
    /// transparent except where it clips. Ready for any pass submitted after it.
    #[must_use]
    pub fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &wgpu::Texture,
    ) -> wgpu::Texture {
        let size = wgpu::Extent3d {
            width: preview.width(),
            height: preview.height(),
            depth_or_array_layers: 1,
        };
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.tagli"),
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
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (pv, ov) = (view(preview), view(&output));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&pv),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&ov),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.tagli"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.tagli"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(WG), size.height.div_ceil(WG), 1);
        }
        queue.submit(Some(enc.finish()));
        output
    }
}
