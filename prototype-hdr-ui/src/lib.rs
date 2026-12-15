//! Kroma HDR spike, stage 2: a real Slint UI over an HDR photo, presented in HDR.
//!
//! Slint 1.19 only presents 8-bit SDR surfaces, so Kroma owns the window and the surface
//! itself through a custom Slint platform:
//!
//! 1. winit owns the window; events are translated into Slint `WindowEvent`s.
//! 2. Slint renders the UI into an offscreen `Rgba8Unorm` texture (FemtoVG on desktop,
//!    Skia on Android, both through their public `render_to_texture`).
//! 3. Kroma's own pass (`compose.wgsl`) draws the linear HDR photo, composites the UI on top
//!    at SDR white, and encodes for the surface: PQ (HDR10), scRGB, or SDR.
//!
//! What this spike must show: the UI stays crisp and SDR-white while the photo's highlights
//! go brighter, and touch, mouse and keyboard (including Android's on-screen keyboard)
//! reach Slint widgets.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use slint::platform::{Key as SlintKey, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, SharedString};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window as WinitWindow, WindowId};

slint::include_modules!();

#[cfg(target_os = "android")]
type UiRenderer = slint::platform::skia_renderer::SkiaWGPU30Renderer;
#[cfg(not(target_os = "android"))]
type UiRenderer = slint::platform::femtovg_renderer::FemtoVGWGPURenderer;

// ---------------------------------------------------------------------------------------
// Slint platform

struct KromaWindowAdapter {
    window: slint::Window,
    renderer: UiRenderer,
    size: Cell<slint::PhysicalSize>,
    needs_redraw: Cell<bool>,
    winit: RefCell<Option<Arc<WinitWindow>>>,
}

impl WindowAdapter for KromaWindowAdapter {
    fn window(&self) -> &slint::Window {
        &self.window
    }

    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }

    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }

    fn request_redraw(&self) {
        self.needs_redraw.set(true);
        if let Some(w) = self.winit.borrow().as_ref() {
            w.request_redraw();
        }
    }
}

struct KromaPlatform {
    adapter: Rc<KromaWindowAdapter>,
}

impl slint::platform::Platform for KromaPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.adapter.clone())
    }
}

// ---------------------------------------------------------------------------------------
// Output modes

#[derive(Clone, Copy, Debug)]
struct Mode {
    format: wgpu::TextureFormat,
    color_space: wgpu::SurfaceColorSpace,
    shader_mode: u32,
    name: &'static str,
}

/// PQ first everywhere: it is the one HDR mode that worked on every device tested with
/// `prototype-hdr`. An SDR mode is always kept for comparison and as fallback.
fn candidate_modes(caps: &wgpu::SurfaceCapabilities) -> Vec<Mode> {
    use wgpu::SurfaceColorSpace as Cs;
    use wgpu::TextureFormat as F;
    let wanted: &[(Cs, &[F], u32, &str)] = &[
        (
            Cs::Bt2100Pq,
            &[F::Rgb10a2Unorm, F::Rgba16Float],
            3,
            "HDR10 / PQ",
        ),
        (Cs::ExtendedSrgbLinear, &[F::Rgba16Float], 1, "HDR scRGB"),
        (Cs::Srgb, &[F::Bgra8Unorm, F::Rgba8Unorm], 0, "SDR"),
        (Cs::Srgb, &[F::Bgra8UnormSrgb, F::Rgba8UnormSrgb], 5, "SDR"),
    ];
    let mut out: Vec<Mode> = Vec::new();
    for &(cs, formats, shader_mode, name) in wanted {
        if out.iter().any(|m| m.name == name) {
            continue;
        }
        let Some(flag) = cs.to_color_spaces() else {
            continue;
        };
        if let Some(&format) = formats
            .iter()
            .find(|f| caps.color_spaces(**f).contains(flag))
        {
            out.push(Mode {
                format,
                color_space: cs,
                shader_mode,
                name,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// GPU state

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    mode: u32,
    ref_nits: f32,
    exposure: f32,
    headroom: f32,
    width: f32,
    height: f32,
    photo_w: f32,
    photo_h: f32,
}

/// Requests from UI callbacks, handled outside Slint's callback context.
#[derive(Default)]
struct Requests {
    next_mode: Cell<bool>,
    keyboard: Cell<Option<bool>>,
}

struct Gfx {
    window: Arc<WinitWindow>,
    instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    modes: Vec<Mode>,
    current: usize,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    photo_view: wgpu::TextureView,
    photo_size: (u32, u32),
    ui_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    ref_nits: f32,
    headroom: f32,
    hdr_note: String,

    ui: AppWindow,
    slint: Rc<KromaWindowAdapter>,
    requests: Rc<Requests>,
    cursor: LogicalPosition,
    frames: u32,
    since: Instant,
}

fn instance_descriptor() -> wgpu::InstanceDescriptor {
    // DX12 is the HDR path on Windows; Vulkan elsewhere. WGPU_BACKEND overrides.
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
        desc.backends = wgpu::Backends::DX12;
    }
    desc
}

fn ui_texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kroma.ui"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        // Skia's Vulkan backend needs COPY_SRC and COPY_DST on its render target.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

impl Gfx {
    fn new(window: Arc<WinitWindow>, requests: Rc<Requests>) -> Result<Self, String> {
        let instance = wgpu::Instance::new(instance_descriptor());
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("kroma.hdr-ui"),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;

        let caps = surface.get_capabilities(&adapter);
        let modes = candidate_modes(&caps);
        if modes.is_empty() {
            return Err(format!("no usable surface format: {caps:?}"));
        }
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by the adapter")?;
        config.format = modes[0].format;
        config.color_space = modes[0].color_space;
        config.view_formats = vec![];

        // --- Slint platform, renderer and UI -----------------------------------------
        #[cfg(target_os = "android")]
        let renderer = UiRenderer::new(
            instance.clone(),
            adapter.clone(),
            device.clone(),
            queue.clone(),
        )
        .map_err(|e| e.to_string())?;
        #[cfg(not(target_os = "android"))]
        let renderer = UiRenderer::new(instance.clone(), device.clone(), queue.clone())
            .map_err(|e| e.to_string())?;
        let slint_adapter =
            Rc::new_cyclic(
                |weak: &std::rc::Weak<KromaWindowAdapter>| KromaWindowAdapter {
                    window: slint::Window::new(weak.clone() as std::rc::Weak<dyn WindowAdapter>),
                    renderer,
                    size: Cell::new(slint::PhysicalSize::new(size.width, size.height)),
                    needs_redraw: Cell::new(true),
                    winit: RefCell::new(Some(window.clone())),
                },
            );
        slint::platform::set_platform(Box::new(KromaPlatform {
            adapter: slint_adapter.clone(),
        }))
        .map_err(|e| format!("{e:?}"))?;
        let ui = AppWindow::new().map_err(|e| e.to_string())?;
        let scale = window.scale_factor() as f32;
        ui.window().dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        ui.window().dispatch_event(WindowEvent::Resized {
            size: LogicalSize::new(size.width as f32 / scale, size.height as f32 / scale),
        });
        ui.show().map_err(|e| e.to_string())?;
        {
            let r = requests.clone();
            ui.on_next_mode(move || r.next_mode.set(true));
            let r = requests.clone();
            ui.on_keyboard_wanted(move |wanted| r.keyboard.set(Some(wanted)));
        }

        // --- Photo and compositor ---------------------------------------------------
        let image = kroma_raw::LinearImage::synthetic(2400, 1600);
        let photo = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.photo"),
            size: wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            photo.as_image_copy(),
            bytemuck::cast_slice(&image.rgba_f16),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width * 8),
                rows_per_image: Some(image.height),
            },
            photo.size(),
        );
        let photo_view = photo.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.compose.uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kroma.compose"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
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
        let pipeline = Self::build_pipeline(&device, &layout, config.format);
        let ui_tex = ui_texture(&device, size.width, size.height);
        let bind_group =
            Self::build_bind_group(&device, &layout, &uniforms, &photo_view, &sampler, &ui_tex);

        let mut gfx = Self {
            window,
            instance,
            surface: Some(surface),
            adapter,
            device,
            queue,
            modes,
            current: 0,
            config,
            pipeline,
            layout,
            sampler,
            uniforms,
            photo_view,
            photo_size: (image.width, image.height),
            ui_tex,
            bind_group,
            ref_nits: 203.0,
            headroom: 4.0,
            hdr_note: String::new(),
            ui,
            slint: slint_adapter,
            requests,
            cursor: LogicalPosition::new(0.0, 0.0),
            frames: 0,
            since: Instant::now(),
        };
        gfx.apply_mode();
        Ok(gfx)
    }

    fn build_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.compose"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compose.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kroma.compose"),
            bind_group_layouts: &[Some(layout)],
            ..Default::default()
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kroma.compose"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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

    fn build_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        photo: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        ui_tex: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let ui_view = ui_tex.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kroma.compose"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(photo),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&ui_view),
                },
            ],
        })
    }

    /// (Re)configures the surface for the current mode and window size.
    fn apply_mode(&mut self) {
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let mode = self.modes[self.current];
        let size = self.window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        let format_changed = self.config.format != mode.format;
        self.config.format = mode.format;
        self.config.color_space = mode.color_space;
        self.config.width = w;
        self.config.height = h;
        surface.configure(&self.device, &self.config);
        if format_changed {
            self.pipeline = Self::build_pipeline(&self.device, &self.layout, mode.format);
        }
        if self.ui_tex.width() != w || self.ui_tex.height() != h {
            self.ui_tex = ui_texture(&self.device, w, h);
            self.bind_group = Self::build_bind_group(
                &self.device,
                &self.layout,
                &self.uniforms,
                &self.photo_view,
                &self.sampler,
                &self.ui_tex,
            );
        }

        let hdr = surface.display_hdr_info(&self.adapter);
        let reported_white = hdr.luminance.as_ref().and_then(|l| l.sdr_white_nits);
        let reported_headroom = hdr.tone_map_headroom();
        self.ref_nits = reported_white.unwrap_or(203.0);
        let is_hdr = mode.color_space.is_hdr();
        self.headroom = if is_hdr {
            reported_headroom.unwrap_or(4.0).max(1.0)
        } else {
            1.0
        };
        self.hdr_note = if is_hdr {
            format!(
                "SDR white {:.0} nits{}, highlights up to {:.1}x{}",
                self.ref_nits,
                if reported_white.is_some() {
                    ""
                } else {
                    " (assumed)"
                },
                self.headroom,
                if reported_headroom.is_some() {
                    ""
                } else {
                    " (assumed)"
                },
            )
        } else {
            "highlights clip at SDR white".into()
        };
        self.ui.set_mode_name(
            format!(
                "Output {}/{}: {} ({:?}) - {}",
                self.current + 1,
                self.modes.len(),
                mode.name,
                mode.format,
                self.hdr_note
            )
            .into(),
        );
        self.window.request_redraw();
    }

    fn render(&mut self) {
        slint::platform::update_timers_and_animations();
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.apply_mode();
                return;
            }
            _ => return,
        };

        // 1. Slint draws the UI into our texture.
        self.slint.needs_redraw.set(false);
        if let Err(e) = self.slint.renderer.render_to_texture(&self.ui_tex) {
            eprintln!("kroma: UI render failed: {e}");
        }

        // 2. Our pass: photo + UI, encoded for the surface.
        let mode = self.modes[self.current];
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&Uniforms {
                mode: mode.shader_mode,
                ref_nits: self.ref_nits,
                exposure: self.ui.get_exposure(),
                headroom: self.headroom,
                width: self.config.width as f32,
                height: self.config.height as f32,
                photo_w: self.photo_size.0 as f32,
                photo_h: self.photo_size.1 as f32,
            }),
        );
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kroma.compose"),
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
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(enc.finish()));
        self.queue.present(frame);

        self.frames += 1;
        let secs = self.since.elapsed().as_secs_f32();
        if secs >= 1.0 {
            let info = self.adapter.get_info();
            self.ui.set_stats(
                format!(
                    "{:.0} frames/s - {} ({:?})",
                    self.frames as f32 / secs,
                    info.name,
                    info.backend
                )
                .into(),
            );
            self.frames = 0;
            self.since = Instant::now();
        }
        if self.ui.window().has_active_animations() {
            self.window.request_redraw();
        }
    }

    fn handle_requests(&mut self) {
        if self.requests.next_mode.take() {
            self.current = (self.current + 1) % self.modes.len();
            self.apply_mode();
        }
        if let Some(wanted) = self.requests.keyboard.take() {
            self.window.set_ime_allowed(wanted);
        }
    }

    fn dispatch(&self, event: WindowEvent) {
        self.ui.window().dispatch_event(event);
    }

    fn logical(&self, x: f64, y: f64) -> LogicalPosition {
        let s = self.window.scale_factor();
        LogicalPosition::new((x / s) as f32, (y / s) as f32)
    }
}

fn key_text(event: &KeyEvent) -> Option<SharedString> {
    let special = |k: SlintKey| -> Option<SharedString> {
        let c: char = k.into();
        Some(c.to_string().into())
    };
    match &event.logical_key {
        Key::Named(named) => match named {
            NamedKey::Backspace => special(SlintKey::Backspace),
            NamedKey::Delete => special(SlintKey::Delete),
            NamedKey::Enter => special(SlintKey::Return),
            NamedKey::Tab => special(SlintKey::Tab),
            NamedKey::Escape => special(SlintKey::Escape),
            NamedKey::ArrowLeft => special(SlintKey::LeftArrow),
            NamedKey::ArrowRight => special(SlintKey::RightArrow),
            NamedKey::ArrowUp => special(SlintKey::UpArrow),
            NamedKey::ArrowDown => special(SlintKey::DownArrow),
            NamedKey::Home => special(SlintKey::Home),
            NamedKey::End => special(SlintKey::End),
            NamedKey::Shift => special(SlintKey::Shift),
            NamedKey::Control => special(SlintKey::Control),
            NamedKey::Alt => special(SlintKey::Alt),
            NamedKey::Space => Some(" ".into()),
            _ => None,
        },
        Key::Character(s) => Some(s.as_str().into()),
        _ => event.text.as_ref().map(|t| t.as_str().into()),
    }
}

// ---------------------------------------------------------------------------------------
// winit application

#[derive(Default)]
struct App {
    gfx: Option<Gfx>,
    requests: Rc<Requests>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(gfx) = self.gfx.as_mut() {
            // Android: the native window came back; make a new surface for it.
            match gfx.instance.create_surface(gfx.window.clone()) {
                Ok(s) => {
                    gfx.surface = Some(s);
                    gfx.apply_mode();
                }
                Err(e) => eprintln!("kroma: cannot recreate surface: {e}"),
            }
            return;
        }
        let attrs = WinitWindow::default_attributes()
            .with_title("Kroma HDR UI")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("cannot create window"),
        );
        match Gfx::new(window, self.requests.clone()) {
            Ok(g) => self.gfx = Some(g),
            Err(e) => {
                eprintln!("kroma-hdr-ui: {e}");
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Android destroys the native window; keep the device, UI and renderer, drop the surface.
        if let Some(gfx) = self.gfx.as_mut() {
            gfx.surface = None;
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: winit::event::WindowEvent,
    ) {
        use winit::event::WindowEvent as W;
        let Some(gfx) = self.gfx.as_mut() else { return };
        match event {
            W::CloseRequested => event_loop.exit(),
            W::Resized(size) => {
                gfx.slint
                    .size
                    .set(slint::PhysicalSize::new(size.width, size.height));
                let s = gfx.window.scale_factor() as f32;
                gfx.dispatch(WindowEvent::Resized {
                    size: LogicalSize::new(size.width as f32 / s, size.height as f32 / s),
                });
                gfx.apply_mode();
            }
            W::ScaleFactorChanged { scale_factor, .. } => {
                gfx.dispatch(WindowEvent::ScaleFactorChanged {
                    scale_factor: scale_factor as f32,
                });
            }
            W::RedrawRequested => gfx.render(),
            W::Focused(f) => gfx.dispatch(WindowEvent::WindowActiveChanged(f)),
            W::CursorMoved { position, .. } => {
                gfx.cursor = gfx.logical(position.x, position.y);
                gfx.dispatch(WindowEvent::PointerMoved {
                    position: gfx.cursor,
                });
            }
            W::CursorLeft { .. } => gfx.dispatch(WindowEvent::PointerExited),
            W::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerEventButton::Left,
                    MouseButton::Right => PointerEventButton::Right,
                    MouseButton::Middle => PointerEventButton::Middle,
                    _ => PointerEventButton::Other,
                };
                let position = gfx.cursor;
                gfx.dispatch(match state {
                    ElementState::Pressed => WindowEvent::PointerPressed { position, button },
                    ElementState::Released => WindowEvent::PointerReleased { position, button },
                });
            }
            W::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 60.0, y * 60.0),
                    MouseScrollDelta::PixelDelta(p) => {
                        let s = gfx.window.scale_factor();
                        ((p.x / s) as f32, (p.y / s) as f32)
                    }
                };
                gfx.dispatch(WindowEvent::PointerScrolled {
                    position: gfx.cursor,
                    delta_x: dx,
                    delta_y: dy,
                });
            }
            W::Touch(t) => {
                let position = gfx.logical(t.location.x, t.location.y);
                gfx.cursor = position;
                match t.phase {
                    TouchPhase::Started => {
                        gfx.dispatch(WindowEvent::PointerMoved { position });
                        gfx.dispatch(WindowEvent::PointerPressed {
                            position,
                            button: PointerEventButton::Left,
                        });
                    }
                    TouchPhase::Moved => gfx.dispatch(WindowEvent::PointerMoved { position }),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        gfx.dispatch(WindowEvent::PointerReleased {
                            position,
                            button: PointerEventButton::Left,
                        });
                        gfx.dispatch(WindowEvent::PointerExited);
                    }
                }
            }
            W::KeyboardInput { event, .. } => {
                if std::env::var_os("KROMA_DEBUG_INPUT").is_some() {
                    eprintln!(
                        "key {:?} {:?} text={:?}",
                        event.state, event.logical_key, event.text
                    );
                }
                if let Some(text) = key_text(&event) {
                    gfx.dispatch(match (event.state, event.repeat) {
                        (ElementState::Pressed, false) => WindowEvent::KeyPressed { text },
                        (ElementState::Pressed, true) => WindowEvent::KeyPressRepeated { text },
                        (ElementState::Released, _) => WindowEvent::KeyReleased { text },
                    });
                }
            }
            W::Ime(ime)
                if std::env::var_os("KROMA_DEBUG_INPUT").is_some()
                    && !matches!(ime, Ime::Commit(_)) =>
            {
                eprintln!("ime {ime:?}");
            }
            W::Ime(Ime::Commit(s)) => {
                if std::env::var_os("KROMA_DEBUG_INPUT").is_some() {
                    eprintln!("ime commit {s:?}");
                }
                let text: SharedString = s.as_str().into();
                gfx.dispatch(WindowEvent::KeyPressed { text: text.clone() });
                gfx.dispatch(WindowEvent::KeyReleased { text });
            }
            _ => {}
        }
        gfx.handle_requests();
        if gfx.slint.needs_redraw.get() {
            gfx.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        slint::platform::update_timers_and_animations();
        let Some(gfx) = self.gfx.as_mut() else { return };
        gfx.handle_requests();
        if gfx.slint.needs_redraw.get() {
            gfx.window.request_redraw();
        }
        event_loop.set_control_flow(match slint::platform::duration_until_next_timer_update() {
            Some(d) => ControlFlow::WaitUntil(Instant::now() + d),
            None => ControlFlow::Wait,
        });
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
