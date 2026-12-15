//! Kroma HDR probe: answers "can this device show HDR through wgpu?" before Kroma commits
//! to HDR editing.
//!
//! It opens a plain window (no UI toolkit), asks the surface which colour spaces it offers
//! for each format, picks the best HDR one, and draws neutral patches at 0.5×, 1×, 2×, 4×,
//! 8× and 16× SDR reference white plus a log ramp. The text is drawn at exactly 1× (SDR
//! white). On a display really showing HDR, the 2×–16× patches look brighter than the text;
//! on SDR they all clip to the same white. Tap, click or press space to try the next mode.

mod font;

use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// One way to present: a surface format, a colour space, and how the shader encodes for it.
#[derive(Clone, Copy, Debug)]
struct Mode {
    format: wgpu::TextureFormat,
    color_space: wgpu::SurfaceColorSpace,
    shader_mode: u32,
}

/// Every presentable mode the surface offers that the probe can encode, best HDR first.
fn candidate_modes(caps: &wgpu::SurfaceCapabilities) -> Vec<Mode> {
    use wgpu::SurfaceColorSpace as Cs;
    use wgpu::TextureFormat as F;
    // On Android (Adreno 750) PQ is the mode that really shows HDR, while scRGB is offered
    // but shows none, so PQ goes first there.
    let wanted: &[(Cs, &[F], u32)] = if cfg!(target_os = "android") {
        &[
            (Cs::Bt2100Pq, &[F::Rgb10a2Unorm, F::Rgba16Float], 3),
            (Cs::ExtendedSrgbLinear, &[F::Rgba16Float], 1),
            (Cs::ExtendedSrgb, &[F::Rgba16Float], 2),
            (Cs::Bt2100Hlg, &[F::Rgb10a2Unorm, F::Rgba16Float], 4),
            (Cs::Srgb, &[F::Bgra8Unorm, F::Rgba8Unorm], 0),
            (Cs::Srgb, &[F::Bgra8UnormSrgb, F::Rgba8UnormSrgb], 5),
        ]
    } else {
        &[
            (Cs::ExtendedSrgbLinear, &[F::Rgba16Float], 1),
            (Cs::Bt2100Pq, &[F::Rgb10a2Unorm, F::Rgba16Float], 3),
            (Cs::ExtendedSrgb, &[F::Rgba16Float], 2),
            (Cs::Bt2100Hlg, &[F::Rgb10a2Unorm, F::Rgba16Float], 4),
            (Cs::Srgb, &[F::Bgra8Unorm, F::Rgba8Unorm], 0),
            (Cs::Srgb, &[F::Bgra8UnormSrgb, F::Rgba8UnormSrgb], 5),
        ]
    };
    let mut out = Vec::new();
    for &(cs, formats, shader_mode) in wanted {
        let Some(flag) = cs.to_color_spaces() else {
            continue;
        };
        for &format in formats {
            if caps.color_spaces(format).contains(flag) {
                out.push(Mode {
                    format,
                    color_space: cs,
                    shader_mode,
                });
                break;
            }
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    mode: u32,
    ref_nits: f32,
    width: f32,
    height: f32,
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    modes: Vec<Mode>,
    current: usize,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    bind_group: Option<wgpu::BindGroup>,
    report: Vec<String>,
}

impl Gfx {
    fn new(window: Arc<Window>) -> Result<Self, String> {
        // On Windows, DX12 is the documented HDR path (scRGB / HDR10 swapchains); elsewhere
        // Vulkan. WGPU_BACKEND overrides, e.g. WGPU_BACKEND=vulkan.
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            desc.backends = wgpu::Backends::DX12;
        }
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| e.to_string())?;

        let caps = surface.get_capabilities(&adapter);
        let modes = candidate_modes(&caps);
        if modes.is_empty() {
            return Err(format!("no usable surface format: {caps:?}"));
        }
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by adapter")?;
        config.format = modes[0].format;
        config.color_space = modes[0].color_space;
        config.view_formats = vec![];

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("probe"),
            source: wgpu::ShaderSource::Wgsl(include_str!("probe.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("probe"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline = Self::build_pipeline(&device, &layout, &shader, modes[0].format);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probe.uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut gfx = Self {
            window,
            surface,
            adapter,
            device,
            queue,
            modes,
            current: 0,
            config,
            pipeline,
            layout,
            uniforms,
            bind_group: None,
            report: Vec::new(),
        };
        gfx.apply_mode();
        Ok(gfx)
    }

    fn build_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("probe"),
            bind_group_layouts: &[Some(layout)],
            ..Default::default()
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("probe"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs"),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    /// Reconfigures the surface for the current mode and size, and redraws the report.
    fn apply_mode(&mut self) {
        let mode = self.modes[self.current];
        let format_changed = self.config.format != mode.format;
        self.config.format = mode.format;
        self.config.color_space = mode.color_space;
        let size = self.window.inner_size();
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        self.surface.configure(&self.device, &self.config);
        if format_changed {
            let shader = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("probe"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("probe.wgsl").into()),
                });
            self.pipeline = Self::build_pipeline(&self.device, &self.layout, &shader, mode.format);
        }

        let hdr = self.surface.display_hdr_info(&self.adapter);
        let ref_nits = hdr
            .luminance
            .as_ref()
            .and_then(|l| l.sdr_white_nits)
            .unwrap_or(203.0);
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&Uniforms {
                mode: mode.shader_mode,
                ref_nits,
                width: self.config.width as f32,
                height: self.config.height as f32,
            }),
        );
        self.report = self.build_report(mode, &hdr, ref_nits);
        self.upload_text();
    }

    fn build_report(&self, mode: Mode, hdr: &wgpu::DisplayHdrInfo, ref_nits: f32) -> Vec<String> {
        let info = self.adapter.get_info();
        let caps = self.surface.get_capabilities(&self.adapter);
        let opt = |v: Option<f32>| v.map_or("?".to_string(), |v| format!("{v:.0}"));
        let lum = hdr.luminance.as_ref();
        let mut r = vec![
            "KROMA HDR PROBE - TAP, CLICK OR SPACE: NEXT MODE".to_string(),
            format!("GPU: {} ({:?})", info.name, info.backend),
            format!(
                "MODE {}/{}: {:?} {:?} {}",
                self.current + 1,
                self.modes.len(),
                mode.color_space,
                mode.format,
                if mode.color_space.is_hdr() {
                    "(HDR)"
                } else {
                    "(SDR)"
                }
            ),
            format!(
                "DISPLAY: PEAK {} NITS, SDR WHITE {} NITS (USING {ref_nits:.0}), HEADROOM {}X, HDR ON: {}",
                opt(lum.and_then(|l| l.max_nits)),
                opt(lum.and_then(|l| l.sdr_white_nits)),
                hdr.tone_map_headroom()
                    .map_or("?".into(), |h| format!("{h:.1}")),
                hdr.coarse
                    .as_ref()
                    .and_then(|c| c.high_dynamic_range)
                    .map_or("?".into(), |b| if b {
                        "YES".into()
                    } else {
                        "NO".to_string()
                    }),
            ),
            "IF HDR WORKS, THE 2X-16X PATCHES ARE BRIGHTER THAN THIS TEXT.".to_string(),
            "IF NOT, THEY LOOK THE SAME WHITE AS 1X.".to_string(),
            "OFFERED BY THE SURFACE:".to_string(),
        ];
        for fc in &caps.format_capabilities {
            r.push(format!("  {:?}: {:?}", fc.format, fc.color_spaces));
        }
        r
    }

    fn upload_text(&mut self) {
        let (w, h) = (self.config.width, self.config.height);
        // Phones: keep clear of the notch / camera cut-out and rounded corners on every side
        // (winit 0.30 has no safe-area API, so use a generous fixed margin).
        let margin = if cfg!(target_os = "android") {
            (w.max(h) as f32 * 0.06) as u32
        } else {
            0
        };
        let w_text = w.saturating_sub(2 * margin).max(60);
        let scale = (w_text / (6 * 64))
            .clamp(1, 6)
            .max(if w_text > 600 { 2 } else { 1 });
        let cols = (w_text / (6 * scale)).max(10) as usize;
        let mut canvas = font::Canvas::new(w, h);
        let mut y = margin + 8 * scale;
        for line in &self.report {
            let chars: Vec<char> = line.chars().collect();
            for chunk in chars.chunks(cols - 1) {
                let s: String = chunk.iter().collect();
                if y + 8 * scale < (h as f32 * 0.56) as u32 {
                    canvas.text(margin + 4 * scale, y, scale, &s);
                }
                y += 9 * scale;
            }
        }
        // Patch labels, matching the patch layout in probe.wgsl.
        let label_y = (h as f32 * 0.775) as u32;
        for (i, label) in ["0.5X", "1X", "2X", "4X", "8X", "16X"].iter().enumerate() {
            let cx = (w as f32 * (0.05 + 0.90 * (i as f32 + 0.5) / 6.0)) as u32;
            let half = (label.len() as u32 * 6 * scale) / 2;
            canvas.text(cx.saturating_sub(half), label_y, scale, label);
        }
        let ramp_y = (h as f32 * 0.955) as u32;
        canvas.text((w as f32 * 0.05) as u32, ramp_y, scale, "1/16X");
        canvas.text(
            (w as f32 * 0.95) as u32 - 3 * 6 * scale,
            ramp_y,
            scale,
            "16X",
        );

        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("probe.text"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            tex.as_image_copy(),
            &canvas.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.bind_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("probe"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        }));
    }

    fn next_mode(&mut self) {
        self.current = (self.current + 1) % self.modes.len();
        self.apply_mode();
        self.window.request_redraw();
    }

    fn render(&mut self) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.apply_mode();
                self.window.request_redraw();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("probe"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            if let Some(bg) = &self.bind_group {
                pass.set_bind_group(0, bg, &[]);
            }
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(enc.finish()));
        self.queue.present(frame);
    }
}

#[derive(Default)]
struct App {
    gfx: Option<Gfx>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Kroma HDR probe");
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("cannot create window"),
        );
        match Gfx::new(window) {
            Ok(g) => self.gfx = Some(g),
            Err(e) => {
                eprintln!("kroma-hdr-probe: {e}");
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Android destroys the native window on suspend; rebuild everything on resume.
        self.gfx = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                gfx.apply_mode();
                gfx.window.request_redraw();
            }
            WindowEvent::RedrawRequested => gfx.render(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Space),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            }
            | WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => gfx.next_mode(),
            WindowEvent::Touch(t) if t.phase == TouchPhase::Started => gfx.next_mode(),
            _ => {}
        }
    }
}

fn run_loop(event_loop: EventLoop<()>) {
    let mut app = App::default();
    event_loop.run_app(&mut app).expect("event loop failed");
}

/// Desktop entry point.
pub fn run() {
    run_loop(EventLoop::new().expect("cannot create event loop"));
}

/// Android entry point, called by `NativeActivity`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = EventLoop::builder()
        .with_android_app(app)
        .build()
        .expect("cannot create event loop");
    run_loop(event_loop);
}
