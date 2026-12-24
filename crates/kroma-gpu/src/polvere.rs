//! The dust view: the photo as white marks on black where it stands out from its blurred
//! surroundings, so faint sensor dust shows. See `polvere.wgsl`.

const WG: u32 = 16;

/// The dust passes, built once per device.
pub struct PolverePipeline {
    riduci: wgpu::ComputePipeline,
    sfoca: wgpu::ComputePipeline,
    mostra: wgpu::ComputePipeline,
}

/// What each pass binds, by slot.
type Legami<'a> = [(u32, wgpu::BindingResource<'a>)];

impl PolverePipeline {
    /// Builds the passes.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.polvere.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("polvere.wgsl").into()),
        });
        let passo = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("kroma.polvere"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        Self {
            riduci: passo("riduci"),
            sfoca: passo("sfoca"),
            mostra: passo("mostra"),
        }
    }

    /// The dust view of `preview` (an `Rgba8Unorm` texture readable by shaders), same size and
    /// opaque. `lungo` is the whole photo's long edge at the preview's scale, in pixels;
    /// `sensibilita`, 0…100, how faint a mark still shows.
    #[must_use]
    pub fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &wgpu::Texture,
        lungo: f32,
        sensibilita: f32,
    ) -> wgpu::Texture {
        let (w, h) = (preview.width(), preview.height());
        let sigma = (0.006 * lungo).max(1.0);
        let lato = ((sigma / 3.0) as u32).clamp(1, 16);
        let soglia = 0.01 + 0.2 * (1.0 - (sensibilita / 100.0).clamp(0.0, 1.0)).powi(2);
        let texture = |w: u32, h: u32, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("kroma.polvere"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let (pw, ph) = (w.div_ceil(lato), h.div_ceil(lato));
        let piccola = || {
            texture(
                pw,
                ph,
                wgpu::TextureFormat::R32Float,
                wgpu::TextureUsages::empty(),
            )
        };
        let (a, b) = (piccola(), piccola());
        let output = texture(
            w,
            h,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let dati = |giu: u32| {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kroma.polvere"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let campi = [lato, (sigma / lato as f32).to_bits(), soglia.to_bits(), giu];
            let byte: Vec<u8> = campi.iter().flat_map(|v| v.to_le_bytes()).collect();
            queue.write_buffer(&buf, 0, &byte);
            buf
        };
        let (di_lato, in_giu) = (dati(0), dati(1));
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (vf, va, vb, vo) = (view(preview), view(&a), view(&b), view(&output));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.polvere"),
        });
        let mut passa = |pipeline: &wgpu::ComputePipeline, legami: &Legami<'_>, w: u32, h: u32| {
            let entries: Vec<_> = legami
                .iter()
                .map(|(binding, resource)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: resource.clone(),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.polvere"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(WG), h.div_ceil(WG), 1);
        };
        let t = wgpu::BindingResource::TextureView;
        passa(
            &self.riduci,
            &[(0, t(&vf)), (2, t(&va)), (4, di_lato.as_entire_binding())],
            pw,
            ph,
        );
        passa(
            &self.sfoca,
            &[(1, t(&va)), (2, t(&vb)), (4, di_lato.as_entire_binding())],
            pw,
            ph,
        );
        passa(
            &self.sfoca,
            &[(1, t(&vb)), (2, t(&va)), (4, in_giu.as_entire_binding())],
            pw,
            ph,
        );
        passa(
            &self.mostra,
            &[
                (0, t(&vf)),
                (1, t(&va)),
                (3, t(&vo)),
                (4, di_lato.as_entire_binding()),
            ],
            w,
            h,
        );
        queue.submit(Some(enc.finish()));
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_faint_speck_shows_and_an_even_sky_stays_black() {
        let Ok((_, device, queue)) = crate::headless_device() else {
            eprintln!("no GPU device here: skipped");
            return;
        };
        let (w, h) = (640u32, 400u32);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let foto = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // A sky that brightens downwards, with a speck a little darker than it.
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let d = (x - 200.0).hypot(y - 150.0);
                let v = 150.0 + 60.0 * y / h as f32 - if d < 3.0 { 14.0 } else { 0.0 };
                [v as u8, v as u8, v as u8, 255]
            })
            .collect();
        queue.write_texture(
            foto.as_image_copy(),
            &px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            size,
        );
        let pass = PolverePipeline::new(&device);
        let leggi = |s: f32| {
            let t = pass.run(&device, &queue, &foto, w as f32, s);
            crate::read_texture_rgba8(&device, &queue, &t).expect("read")
        };
        let v = leggi(85.0);
        let al = |v: &[u8], x: u32, y: u32| v[((y * w + x) * 4) as usize];
        assert!(al(&v, 200, 150) > 200, "{}", al(&v, 200, 150));
        for (x, y) in [(400, 200), (60, 60), (200, 250), (3, 3), (636, 396)] {
            assert!(al(&v, x, y) < 10, "{x} {y}: {}", al(&v, x, y));
        }
        assert!(
            al(&leggi(0.0), 200, 150) < 10,
            "a coarse threshold hides it"
        );
    }
}
