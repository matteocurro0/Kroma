//! The vectorscope: where the colours of a developed preview stand, by hue and saturation. See
//! `vettori.wgsl`.

const WG: u32 = 16;

/// Side of the picture, in pixels.
pub const VETTORI_LATO: u32 = 256;

/// Most pixels looked at, along each side: enough for a still picture, little work.
const CAMPIONI: u32 = 720;

/// The vectorscope's passes, built once per device.
pub struct VettoriPipeline {
    conta: wgpu::ComputePipeline,
    disegna: wgpu::ComputePipeline,
    conti: wgpu::Buffer,
    params: wgpu::Buffer,
}

impl VettoriPipeline {
    /// Builds the passes.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.vettori.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("vettori.wgsl").into()),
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
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kroma.vettori"),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            conta: pipeline("conta"),
            disegna: pipeline("disegna"),
            conti: buffer(
                u64::from(4 * VETTORI_LATO * VETTORI_LATO),
                wgpu::BufferUsages::STORAGE,
            ),
            params: buffer(16, wgpu::BufferUsages::UNIFORM),
        }
    }

    /// The vectorscope of `preview` (an `Rgba8Unorm` texture readable by shaders), premultiplied
    /// over nothing. `scala` brings the middle closer (1: the most vivid colours are at the edge);
    /// `chiaro`: it will stand on a light background.
    #[must_use]
    pub fn run(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &wgpu::Texture,
        scala: f32,
        chiaro: bool,
    ) -> wgpu::Texture {
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.vettori"),
            size: wgpu::Extent3d {
                width: VETTORI_LATO,
                height: VETTORI_LATO,
                depth_or_array_layers: 1,
            },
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
        let (w, h) = (preview.width(), preview.height());
        let passo = w.max(h).div_ceil(CAMPIONI).max(1);
        let words = [
            passo,
            scala.to_bits(),
            f32::from(u8::from(chiaro)).to_bits(),
            VETTORI_LATO,
        ];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&words));
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (pv, ov) = (view(preview), view(&output));
        let da = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let gruppo = |p: &wgpu::ComputePipeline, ultimo: Option<wgpu::BindGroupEntry<'_>>| {
            let mut entries = vec![
                da(0, wgpu::BindingResource::TextureView(&pv)),
                da(1, self.conti.as_entire_binding()),
                da(2, self.params.as_entire_binding()),
            ];
            entries.extend(ultimo);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &p.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let conta = gruppo(&self.conta, None);
        let disegna = gruppo(
            &self.disegna,
            Some(da(3, wgpu::BindingResource::TextureView(&ov))),
        );
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("kroma.vettori"),
        });
        enc.clear_buffer(&self.conti, 0, None);
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("kroma.vettori"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.conta);
            pass.set_bind_group(0, &conta, &[]);
            pass.dispatch_workgroups(
                w.div_ceil(passo).div_ceil(WG),
                h.div_ceil(passo).div_ceil(WG),
                1,
            );
            pass.set_pipeline(&self.disegna);
            pass.set_bind_group(0, &disegna, &[]);
            pass.dispatch_workgroups(VETTORI_LATO / WG, VETTORI_LATO / WG, 1);
        }
        queue.submit(Some(enc.finish()));
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_colour_stands_at_its_hue() {
        let Ok((_, device, queue)) = crate::headless_device() else {
            eprintln!("no GPU device here: skipped");
            return;
        };
        let scopio = VettoriPipeline::new(&device);
        let dove = |c: [u8; 3]| {
            let size = wgpu::Extent3d {
                width: 64,
                height: 48,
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
            let px: Vec<u8> = (0..64 * 48).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
            queue.write_texture(
                t.as_image_copy(),
                &px,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
                size,
            );
            let out = scopio.run(&device, &queue, &t, 1.0, false);
            let px = crate::read_texture_rgba8(&device, &queue, &out).expect("reads");
            let (mut x, mut y, mut n) = (0.0, 0.0, 0.0);
            for (i, p) in px.chunks(4).enumerate() {
                let a = f64::from(p[3]);
                x += a * ((i % 256) as f64 + 0.5);
                y += a * ((i / 256) as f64 + 0.5);
                n += a;
            }
            assert!(n > 0.0, "nothing drawn for {c:?}");
            (x / n / 256.0 - 0.5, 0.5 - y / n / 256.0)
        };
        for c in [[128, 128, 128], [0; 3], [255; 3]] {
            let (x, y) = dove(c);
            assert!(x.hypot(y) < 0.01, "grey {c:?} at {x} {y}");
        }
        // Red is up and a little left, blue right, a skin on the line at 123 degrees.
        let (x, y) = dove([255, 0, 0]);
        assert!(
            (x + 0.1146).abs() < 0.01 && (y - 0.5).abs() < 0.01,
            "{x} {y}"
        );
        let (x, y) = dove([0, 0, 255]);
        assert!(
            (x - 0.5).abs() < 0.01 && (y + 0.0458).abs() < 0.01,
            "{x} {y}"
        );
        let (x, y) = dove([200, 150, 125]);
        let angolo = y.atan2(x).to_degrees();
        assert!((angolo - 123.0).abs() < 5.0, "skin at {angolo}");
    }
}
