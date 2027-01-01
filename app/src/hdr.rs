//! The HDR window (desktop and Android): Slint 1.19 presents only 8-bit SDR surfaces, so in this mode
//! Kroma owns the window and the surface through a custom Slint platform:
//!
//! 1. winit owns the window; its events are translated into Slint `WindowEvent`s.
//! 2. Slint draws the UI into an offscreen `Rgba8Unorm` texture (`render_to_texture` of FemtoVG on
//!    desktop, of Skia on Android, where FemtoVG is not offered to custom platforms),
//!    leaving the photo's rectangle and the background transparent.
//! 3. `compose.wgsl` draws the halo, the photo (HDR when the photo is edited in HDR), and the UI
//!    over them, encoded for the surface: PQ (HDR10), scRGB, or SDR when the screen has no HDR.
//!
//! Validated first in `prototype-hdr-ui` (PQ on Android, Linux and Windows test devices).
//! Chosen in Settings ("HDR display", applied at the next start) or with `KROMA_HDR=1`.

use crate::sviluppo::STATO;
use crate::ui::MainWindow;
use slint::platform::{Key as SlintKey, PointerEventButton, WindowAdapter, WindowEvent};
use slint::wgpu_30::wgpu;
use slint::{ComponentHandle, LogicalPosition, LogicalSize, SharedString};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window as WinitWindow, WindowId};

#[cfg(not(target_os = "android"))]
type UiRenderer = slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
#[cfg(target_os = "android")]
type UiRenderer = slint::platform::skia_renderer::SkiaWGPU30Renderer;

/// Whether the HDR window is asked for (Settings, or `KROMA_HDR=1`).
#[must_use]
pub fn richiesto(config: Option<&Path>) -> bool {
    if let Some(v) = std::env::var_os("KROMA_HDR") {
        return v == "1";
    }
    crate::settings::Settings::load(config).hdr_display && kroma_schermo::hdr() != Some(false)
}

struct Adattatore {
    window: slint::Window,
    renderer: UiRenderer,
    size: Cell<slint::PhysicalSize>,
    needs_redraw: Cell<bool>,
    winit: RefCell<Option<Arc<WinitWindow>>>,
}

impl WindowAdapter for Adattatore {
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

    fn set_size(&self, size: slint::WindowSize) {
        if let Some(w) = self.winit.borrow().as_ref() {
            let s = size.to_physical(w.scale_factor() as f32);
            let _ = w.request_inner_size(winit::dpi::PhysicalSize::new(s.width, s.height));
        }
    }
}

/// What other threads send to the event loop: work to run on it (`slint::invoke_from_event_loop`),
/// or the request to quit.
enum Evento {
    Esegui(Box<dyn FnOnce() + Send>),
    /// A finger from the test hook (see [`dita_di_prova`]): which, what it does, where (logical).
    Dito(u64, TouchPhase, f64, f64),
    Esci,
}

/// Lets `slint::invoke_from_event_loop` reach the winit loop: every worker's result arrives
/// this way.
struct Proxy(winit::event_loop::EventLoopProxy<Evento>);

impl slint::platform::EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.0
            .send_event(Evento::Esci)
            .map_err(|_| slint::EventLoopError::EventLoopTerminated)
    }

    fn invoke_from_event_loop(
        &self,
        event: Box<dyn FnOnce() + Send>,
    ) -> Result<(), slint::EventLoopError> {
        self.0
            .send_event(Evento::Esegui(event))
            .map_err(|_| slint::EventLoopError::EventLoopTerminated)
    }
}

struct Piattaforma {
    adattatore: Rc<Adattatore>,
    proxy: winit::event_loop::EventLoopProxy<Evento>,
}

impl slint::platform::Platform for Piattaforma {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.adattatore.clone())
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        Some(Box::new(Proxy(self.proxy.clone())))
    }
}

/// A surface format and colour space, and how the shader encodes for it.
#[derive(Clone, Copy, Debug)]
struct Modo {
    format: wgpu::TextureFormat,
    color_space: wgpu::SurfaceColorSpace,
    shader: u32,
    nome: &'static str,
}

/// PQ first (the HDR mode that worked on every device tested), then scRGB, then SDR.
fn modi(caps: &wgpu::SurfaceCapabilities) -> Vec<Modo> {
    use wgpu::SurfaceColorSpace as Cs;
    use wgpu::TextureFormat as F;
    let voluti: &[(Cs, &[F], u32, &str)] = &[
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
    let mut out: Vec<Modo> = Vec::new();
    for &(cs, formati, shader, nome) in voluti {
        if out.iter().any(|m| m.nome == nome) {
            continue;
        }
        let Some(flag) = cs.to_color_spaces() else {
            continue;
        };
        if let Some(&format) = formati
            .iter()
            .find(|f| caps.color_spaces(**f).contains(flag))
        {
            out.push(Modo {
                format,
                color_space: cs,
                shader,
                nome,
            });
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniformi {
    modo: u32,
    ref_nits: f32,
    headroom: f32,
    photo_srgb: u32,
    width: f32,
    height: f32,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    sfondo: u32,
    nitida_srgb: u32,
    intera: [f32; 4],
    nitida: [f32; 4],
    neutro: [f32; 4],
    sfoca: [f32; 4],
}

fn texture_ui(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// What menus let through: the background and the photo, small and blurred (`compose.wgsl`).
struct Velata {
    /// Made small; blurred across; then down, which is what is shown.
    strati: [wgpu::Texture; 3],
    /// How many pixels of the window one of theirs stands for.
    passo: u32,
    /// One for each of them.
    passate: [wgpu::RenderPipeline; 3],
}

const VELATA: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Velata {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let passate = ["fs_piccola", "fs_orizzontale", "fs_verticale"]
            .map(|f| Grafica::pipeline(device, layout, VELATA, f));
        Self {
            strati: std::array::from_fn(|_| Self::strato(device, 1, 1)),
            passo: 1,
            passate,
        }
    }

    fn strato(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.velata"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: VELATA,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    /// For a window of `w × h` pixels, as many times denser than usual as `scala`.
    fn misura(&mut self, device: &wgpu::Device, w: u32, h: u32, scala: f64) {
        self.passo = (6.0 * scala).round().clamp(4.0, 24.0) as u32;
        let (w, h) = (w.div_ceil(self.passo), h.div_ceil(self.passo));
        if (self.strati[0].width(), self.strati[0].height()) != (w, h) {
            self.strati = std::array::from_fn(|_| Self::strato(device, w, h));
        }
    }
}

/// A 1×1 texture, while there is no photo or halo yet.
fn texture_vuota(device: &wgpu::Device, queue: &wgpu::Queue, colore: [u8; 4]) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kroma.vuota"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        t.as_image_copy(),
        &colore,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    t
}

struct Grafica {
    window: Arc<WinitWindow>,
    instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    modi: Vec<Modo>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniformi: wgpu::Buffer,
    ui_tex: wgpu::Texture,
    velata: Velata,
    vuota: wgpu::Texture,
    ref_nits: f32,
    headroom: f32,
    app: MainWindow,
    slint: Rc<Adattatore>,
    _tenuta: crate::window::Tenuta,
    avvio: Instant,
    cursore: LogicalPosition,
    /// The fingers down, each at the number Slint knows it by.
    dita: Vec<Option<u64>>,
    modificatori: ModifiersState,
    /// Whether the on-screen keyboard was last asked for (Android).
    tastiera: bool,
    /// When the window's insets were last read (Android: they change with the keyboard).
    margini_letti: Instant,
    /// Failed reads of the insets; after a few, the content rectangle is used instead.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    margini_falliti: u32,
}

impl Grafica {
    fn new(
        window: Arc<WinitWindow>,
        config_dir: Option<PathBuf>,
        proxy: winit::event_loop::EventLoopProxy<Evento>,
    ) -> Result<Self, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        // DX12 is the HDR path on Windows; Vulkan elsewhere. WGPU_BACKEND overrides.
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            desc.backends = wgpu::Backends::DX12;
        }
        // Android draws with Skia, which submits behind wgpu's back (see `kroma_gpu::coda`).
        #[cfg(target_os = "android")]
        let instance = kroma_gpu::istanza_ordinata().unwrap_or_else(|| wgpu::Instance::new(desc));
        #[cfg(not(target_os = "android"))]
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        // The adapter's full limits: LightCraft's kernels run on this device too.
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("kroma.hdr"),
            required_features: adapter.features() - wgpu::Features::all_experimental_mask(),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let caps = surface.get_capabilities(&adapter);
        let modi = modi(&caps);
        if modi.is_empty() {
            return Err(format!("no usable surface format: {caps:?}"));
        }
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by the adapter")?;
        config.format = modi[0].format;
        config.color_space = modi[0].color_space;
        config.view_formats = vec![];
        // The first mode a phone lists may draw more frames than it shows: only heat.
        if cfg!(target_os = "android") {
            config.present_mode = wgpu::PresentMode::AutoVsync;
        }

        #[cfg(not(target_os = "android"))]
        let renderer = UiRenderer::new(instance.clone(), device.clone(), queue.clone())
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "android")]
        let renderer = UiRenderer::new(
            instance.clone(),
            adapter.clone(),
            device.clone(),
            queue.clone(),
        )
        .map_err(|e| e.to_string())?;
        let slint = Rc::new_cyclic(|weak: &std::rc::Weak<Adattatore>| Adattatore {
            window: slint::Window::new(weak.clone() as std::rc::Weak<dyn WindowAdapter>),
            renderer,
            size: Cell::new(slint::PhysicalSize::new(size.width, size.height)),
            needs_redraw: Cell::new(true),
            winit: RefCell::new(Some(window.clone())),
        });
        slint::platform::set_platform(Box::new(Piattaforma {
            adattatore: slint.clone(),
            proxy,
        }))
        .map_err(|e| format!("{e:?}"))?;
        let app = MainWindow::new().map_err(|e| e.to_string())?;
        app.set_hdr_attivo(true);
        let tenuta = crate::window::prepara(&app, config_dir).map_err(|e| e.to_string())?;
        let avvio = tenuta.avvio;
        let scala = window.scale_factor() as f32;
        app.window()
            .dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scala,
            });
        app.window().dispatch_event(WindowEvent::Resized {
            size: LogicalSize::new(size.width as f32 / scala, size.height as f32 / scala),
        });
        app.show().map_err(|e| e.to_string())?;
        crate::sviluppo::HDR.store(true, Ordering::SeqCst);
        crate::sviluppo::dispositivo_pronto(&device, &queue);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniformi = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.compose.uniformi"),
            size: std::mem::size_of::<Uniformi>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tex = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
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
                tex(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(3, false),
                tex(4, true),
                tex(5, true),
                tex(6, true),
            ],
        });
        let pipeline = Self::pipeline(&device, &layout, config.format, "fs");
        let velata = Velata::new(&device, &layout);
        let ui_tex = texture_ui(&device, size.width, size.height);
        let vuota = texture_vuota(&device, &queue, [20, 20, 23, 255]);
        let mut g = Self {
            window,
            instance,
            surface: Some(surface),
            adapter,
            device,
            queue,
            modi,
            config,
            pipeline,
            layout,
            sampler,
            uniformi,
            ui_tex,
            velata,
            vuota,
            ref_nits: 203.0,
            headroom: 4.0,
            app,
            slint,
            _tenuta: tenuta,
            avvio,
            cursore: LogicalPosition::new(0.0, 0.0),
            dita: Vec::new(),
            modificatori: ModifiersState::empty(),
            tastiera: false,
            margini_letti: Instant::now(),
            margini_falliti: 0,
        };
        g.configura();
        g.aggiorna_margini();
        #[cfg(target_os = "android")]
        crate::finestra_pronta();
        Ok(g)
    }

    fn pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        punto: &str,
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
                entry_point: Some(punto),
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

    /// (Re)configures the surface for the window's size and reads the display's HDR data.
    fn configura(&mut self) {
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let modo = self.modi[0];
        let size = self.window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        self.config.width = w;
        self.config.height = h;
        surface.configure(&self.device, &self.config);
        if self.ui_tex.width() != w || self.ui_tex.height() != h {
            self.ui_tex = texture_ui(&self.device, w, h);
        }
        self.velata
            .misura(&self.device, w, h, self.window.scale_factor());
        let hdr = surface.display_hdr_info(&self.adapter);
        self.ref_nits = hdr
            .luminance
            .as_ref()
            .and_then(|l| l.sdr_white_nits)
            .unwrap_or(203.0);
        self.headroom = if modo.color_space.is_hdr() {
            hdr.tone_map_headroom().unwrap_or(4.0).max(1.0)
        } else {
            1.0
        };
        avviso!(
            "kroma: HDR window: {} ({:?}), SDR white {:.0} nits, headroom {:.1}x",
            modo.nome,
            modo.format,
            self.ref_nits,
            self.headroom
        );
        self.window.request_redraw();
    }

    fn disegna(&mut self) {
        slint::platform::update_timers_and_animations();
        crate::window::prima_del_disegno(&self.app, self.avvio);
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.configura();
                return;
            }
            // No picture free in time: try again, or the window would stay on the old one.
            wgpu::CurrentSurfaceTexture::Timeout => {
                self.window.request_redraw();
                return;
            }
            _ => return,
        };
        // 1. Slint draws the UI into our texture.
        self.slint.needs_redraw.set(false);
        if let Err(e) = self.slint.renderer.render_to_texture(&self.ui_tex) {
            avviso!("UI render failed: {e}");
        }
        // 2. The photo and the halo, from the develop worker.
        let (foto, srgb, halo, nitida) = STATO.with_borrow(|s| {
            (
                s.foto_hdr.clone(),
                s.foto_hdr_srgb,
                s.halo_texture(),
                s.nitida_hdr.clone(),
            )
        });
        let scala = self.window.scale_factor() as f32;
        // (while another is being opened, its thumbnail alone is there)
        let mostra_foto =
            !self.app.get_in_libreria() && !self.app.get_volo_attivo() && foto.is_some();
        let modo = self.modi[0];
        let neutro = self.app.get_mostra_neutro();
        let intera = [
            self.app.get_intera_x() * scala,
            self.app.get_intera_y() * scala,
            self.app.get_intera_w() * scala,
            self.app.get_intera_h() * scala,
        ];
        let p = self.app.get_parte_nitida();
        let u = Uniformi {
            modo: modo.shader,
            ref_nits: self.ref_nits,
            headroom: self.headroom,
            photo_srgb: u32::from(srgb),
            width: self.config.width as f32,
            height: self.config.height as f32,
            rx: self.app.get_riquadro_x() * scala,
            ry: self.app.get_riquadro_y() * scala,
            rw: if mostra_foto {
                self.app.get_riquadro_w() * scala
            } else {
                0.0
            },
            rh: self.app.get_riquadro_h() * scala,
            sfondo: u32::from(neutro || halo.is_none()),
            nitida_srgb: u32::from(nitida.as_ref().is_some_and(|n| n.1)),
            intera,
            nitida: if nitida.is_some() {
                [
                    intera[0] + p.x * intera[2],
                    intera[1] + p.y * intera[3],
                    p.w * intera[2],
                    p.h * intera[3],
                ]
            } else {
                [0.0; 4]
            },
            // `Tema.fondo-neutro`, in linear light.
            neutro: if self.app.global::<crate::ui::Tema>().get_chiaro() {
                [0.61, 0.604, 0.584, 1.0]
            } else {
                [0.031, 0.031, 0.035, 1.0]
            },
            sfoca: [self.velata.passo as f32, 0.0, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.uniformi, 0, bytemuck::bytes_of(&u));
        let vista = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let nv = vista(nitida.as_ref().map_or(&self.vuota, |n| &n.0));
        let (fv, uv, hv) = (
            vista(foto.as_ref().unwrap_or(&self.vuota)),
            vista(&self.ui_tex),
            vista(halo.as_ref().unwrap_or(&self.vuota)),
        );
        let strati = self.velata.strati.each_ref().map(vista);
        let vuota = vista(&self.vuota);
        let texture = |binding, t| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(t),
        };
        let view = vista(&frame.texture);
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        // The background made small, blurred one way and the other; then all of it together.
        let passate = [
            (&self.velata.passate[0], &vuota, &strati[0]),
            (&self.velata.passate[1], &strati[0], &strati[1]),
            (&self.velata.passate[2], &strati[1], &strati[2]),
            (&self.pipeline, &strati[2], &view),
        ];
        // (only menus show it)
        let salta = if self.app.global::<crate::ui::Tema>().get_menu_sfocati() {
            0
        } else {
            3
        };
        for (pipeline, velata, dove) in passate.into_iter().skip(salta) {
            let gruppo = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("kroma.compose"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniformi.as_entire_binding(),
                    },
                    texture(1, &fv),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    texture(3, &uv),
                    texture(4, &hv),
                    texture(5, &nv),
                    texture(6, velata),
                ],
            });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kroma.compose"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dove,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &gruppo, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(enc.finish()));
        self.queue.present(frame);
        if self.app.window().has_active_animations() || self.app.get_stress() {
            self.window.request_redraw();
        }
    }

    /// Android: the system bars, the notch and the on-screen keyboard cover the window's edges;
    /// the activity's content rectangle is the part left free. Desktop: nothing to do.
    fn aggiorna_margini(&mut self) {
        self.margini_letti = Instant::now();
        #[cfg(target_os = "android")]
        {
            // The window's insets (system bars, cutout, keyboard); else the content rectangle.
            let letti = if self.margini_falliti < 3 {
                let attivita =
                    crate::ATTIVITA.with_borrow(|a| a.as_ref().map(|a| a.activity_as_ptr()));
                let m = attivita.and_then(kroma_android::margini);
                if m.is_none() {
                    self.margini_falliti += 1;
                }
                m
            } else {
                None
            };
            let [alto, basso, sinistra, destra] = letti.unwrap_or_else(|| {
                use winit::platform::android::WindowExtAndroid;
                let r = self.window.content_rect();
                let size = self.window.inner_size();
                [
                    r.top,
                    size.height as i32 - r.bottom,
                    r.left,
                    size.width as i32 - r.right,
                ]
            });
            let s = self.window.scale_factor() as f32;
            let px = |v: i32| v.max(0) as f32 / s;
            self.app.set_prova_alto(px(alto));
            self.app.set_prova_basso(px(basso));
            self.app.set_prova_sinistra(px(sinistra));
            self.app.set_prova_destra(px(destra));
        }
    }

    /// Android: shows or hides the on-screen keyboard as a text field gains or loses focus.
    fn aggiorna_tastiera(&mut self) {
        if !cfg!(target_os = "android") {
            return;
        }
        let voluta = self.app.get_tastiera_voluta();
        if voluta != self.tastiera {
            self.tastiera = voluta;
            self.window.set_ime_allowed(voluta);
        }
    }

    fn invia(&self, e: WindowEvent) {
        self.app.window().dispatch_event(e);
    }

    /// A finger: Slint gets each one apart, so that two make a pinch.
    fn tocco(&mut self, dito: u64, fase: TouchPhase) {
        use i_slint_core::input::TouchPhase as Fase;
        // Slint wants small numbers; Windows gives each touch a new, large one.
        let posto = match self.dita.iter().position(|d| *d == Some(dito)) {
            Some(i) => i,
            None if fase == TouchPhase::Started => {
                let libero = self.dita.iter().position(Option::is_none);
                let i = libero.unwrap_or(self.dita.len());
                if libero.is_none() {
                    self.dita.push(None);
                }
                self.dita[i] = Some(dito);
                i
            }
            None => return,
        };
        if matches!(fase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.dita[posto] = None;
        }
        self.invia(WindowEvent::internal(
            slint::platform::InternalEvent::Touch {
                id: posto as i32,
                position: i_slint_core::lengths::logical_point_from_api(self.cursore),
                phase: match fase {
                    TouchPhase::Started => Fase::Started,
                    TouchPhase::Moved => Fase::Moved,
                    TouchPhase::Ended => Fase::Ended,
                    TouchPhase::Cancelled => Fase::Cancelled,
                },
                event_time: None,
                history: Default::default(),
            },
        ));
    }

    fn logica(&self, x: f64, y: f64) -> LogicalPosition {
        let s = self.window.scale_factor();
        LogicalPosition::new((x / s) as f32, (y / s) as f32)
    }
}

/// The text Slint expects for a key.
fn testo_tasto(event: &KeyEvent) -> Option<SharedString> {
    let speciale = |k: SlintKey| -> Option<SharedString> {
        let c: char = k.into();
        Some(c.to_string().into())
    };
    match &event.logical_key {
        Key::Named(n) => match n {
            NamedKey::Backspace => speciale(SlintKey::Backspace),
            NamedKey::Delete => speciale(SlintKey::Delete),
            NamedKey::Enter => speciale(SlintKey::Return),
            NamedKey::Tab => speciale(SlintKey::Tab),
            NamedKey::Escape => speciale(SlintKey::Escape),
            // Android's Back key.
            NamedKey::BrowserBack | NamedKey::GoBack => speciale(SlintKey::Back),
            NamedKey::ArrowLeft => speciale(SlintKey::LeftArrow),
            NamedKey::ArrowRight => speciale(SlintKey::RightArrow),
            NamedKey::ArrowUp => speciale(SlintKey::UpArrow),
            NamedKey::ArrowDown => speciale(SlintKey::DownArrow),
            NamedKey::Home => speciale(SlintKey::Home),
            NamedKey::End => speciale(SlintKey::End),
            NamedKey::Shift => speciale(SlintKey::Shift),
            NamedKey::Control => speciale(SlintKey::Control),
            NamedKey::Alt => speciale(SlintKey::Alt),
            NamedKey::Super => speciale(SlintKey::Meta),
            NamedKey::Space => Some(" ".into()),
            _ => None,
        },
        Key::Character(s) => Some(s.as_str().into()),
        _ => event.text.as_ref().map(|t| t.as_str().into()),
    }
}

/// The second window: the photo alone, as large as it fits.
#[cfg(not(target_os = "android"))]
struct Secondo {
    window: Arc<WinitWindow>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    modo: Modo,
    pipeline: wgpu::RenderPipeline,
    uniformi: wgpu::Buffer,
    niente: wgpu::Texture,
    ref_nits: f32,
    headroom: f32,
    /// The picture drawn last.
    mostrata: Option<wgpu::Texture>,
    premuto: Option<Instant>,
}

#[cfg(not(target_os = "android"))]
impl Secondo {
    fn new(g: &Grafica, event_loop: &ActiveEventLoop) -> Result<Self, String> {
        let attrs = WinitWindow::default_attributes()
            .with_title("Kroma")
            .with_inner_size(winit::dpi::LogicalSize::new(960.0, 640.0));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        crate::secondo::altrove(&window, g.window.current_monitor().as_ref());
        let surface = g
            .instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let modo = *modi(&surface.get_capabilities(&g.adapter))
            .first()
            .ok_or("no usable surface format")?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&g.adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by the adapter")?;
        config.format = modo.format;
        config.color_space = modo.color_space;
        config.view_formats = vec![];
        // The main window keeps the pace: this one must not make it wait for another monitor.
        config.present_mode = wgpu::PresentMode::AutoNoVsync;
        let mut s = Self {
            pipeline: Grafica::pipeline(&g.device, &g.layout, modo.format, "fs"),
            uniformi: g.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kroma.secondo.uniformi"),
                size: std::mem::size_of::<Uniformi>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            niente: texture_vuota(&g.device, &g.queue, [0; 4]),
            window,
            surface,
            config,
            modo,
            ref_nits: 203.0,
            headroom: 1.0,
            mostrata: None,
            premuto: None,
        };
        s.configura(g);
        Ok(s)
    }

    fn configura(&mut self, g: &Grafica) {
        let size = self.window.inner_size();
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        self.surface.configure(&g.device, &self.config);
        let hdr = self.surface.display_hdr_info(&g.adapter);
        self.ref_nits = hdr
            .luminance
            .as_ref()
            .and_then(|l| l.sdr_white_nits)
            .unwrap_or(203.0);
        self.headroom = if self.modo.color_space.is_hdr() {
            hdr.tone_map_headroom().unwrap_or(4.0).max(1.0)
        } else {
            1.0
        };
        crate::secondo::misura(self.config.width, self.config.height);
        self.window.request_redraw();
        g.window.request_redraw();
    }

    /// The main window drew: this one too, if the photo is another.
    fn segui(&mut self, g: &Grafica) {
        let foto = crate::secondo::da_mostrare(&g.app).map(|(t, _)| t);
        if foto != self.mostrata {
            self.window.request_redraw();
        }
    }

    fn evento(&mut self, g: &Grafica, e: &winit::event::WindowEvent) {
        use winit::event::WindowEvent as W;
        match e {
            W::CloseRequested => crate::secondo::apri(&g.app, false),
            W::Resized(_) => self.configura(g),
            W::RedrawRequested => self.disegna(g),
            W::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match &event.logical_key {
                    Key::Named(NamedKey::Escape | NamedKey::F11) => {
                        crate::secondo::apri(&g.app, false);
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("f") => self.piena(),
                    _ => {}
                }
            }
            W::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let doppio = self
                    .premuto
                    .replace(Instant::now())
                    .is_some_and(|p| p.elapsed().as_millis() < 400);
                if doppio {
                    self.premuto = None;
                    self.piena();
                }
            }
            _ => {}
        }
    }

    fn piena(&self) {
        self.window.set_fullscreen(match self.window.fullscreen() {
            Some(_) => None,
            None => Some(winit::window::Fullscreen::Borderless(None)),
        });
    }

    fn disegna(&mut self, g: &Grafica) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.configura(g);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                self.window.request_redraw();
                return;
            }
            _ => return,
        };
        let foto = crate::secondo::da_mostrare(&g.app);
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let intera = foto.as_ref().map_or([0.0; 4], |(t, _)| {
            let (tw, th) = (t.width() as f32, t.height() as f32);
            let k = (w / tw).min(h / th);
            [(w - tw * k) / 2.0, (h - th * k) / 2.0, tw * k, th * k]
        });
        let u = Uniformi {
            modo: self.modo.shader,
            ref_nits: self.ref_nits,
            headroom: self.headroom,
            photo_srgb: u32::from(foto.as_ref().is_some_and(|f| f.1)),
            width: w,
            height: h,
            rx: intera[0],
            ry: intera[1],
            rw: intera[2],
            rh: intera[3],
            sfondo: 1,
            nitida_srgb: 0,
            intera,
            nitida: [0.0; 4],
            neutro: [0.005, 0.005, 0.006, 1.0],
            sfoca: [1.0, 0.0, 0.0, 0.0],
        };
        g.queue
            .write_buffer(&self.uniformi, 0, bytemuck::bytes_of(&u));
        let vista = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (fv, vuota) = (
            vista(foto.as_ref().map_or(&self.niente, |f| &f.0)),
            vista(&self.niente),
        );
        let texture = |binding, t| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(t),
        };
        let gruppo = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kroma.secondo"),
            layout: &g.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniformi.as_entire_binding(),
                },
                texture(1, &fv),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&g.sampler),
                },
                texture(3, &vuota),
                texture(4, &vuota),
                texture(5, &vuota),
                texture(6, &vuota),
            ],
        });
        let view = vista(&frame.texture);
        let mut enc = g
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kroma.secondo"),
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
            pass.set_bind_group(0, &gruppo, &[]);
            pass.draw(0..3, 0..1);
        }
        g.queue.submit(Some(enc.finish()));
        g.queue.present(frame);
        self.mostrata = foto.map(|(t, _)| t);
    }
}

struct Applicazione {
    grafica: Option<Grafica>,
    /// The photo alone, on another monitor (`secondo.rs`).
    #[cfg(not(target_os = "android"))]
    secondo: Option<Secondo>,
    config: Option<PathBuf>,
    errore: Option<String>,
    proxy: winit::event_loop::EventLoopProxy<Evento>,
}

impl ApplicationHandler<Evento> for Applicazione {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, evento: Evento) {
        match evento {
            Evento::Esegui(f) => f(),
            Evento::Dito(dito, fase, x, y) => {
                if let Some(g) = self.grafica.as_mut() {
                    g.cursore = LogicalPosition::new(x as f32, y as f32);
                    g.tocco(dito, fase);
                }
            }
            Evento::Esci => event_loop.exit(),
        }
        if let Some(g) = self.grafica.as_ref()
            && g.slint.needs_redraw.get()
        {
            g.window.request_redraw();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(g) = self.grafica.as_mut() {
            match g.instance.create_surface(g.window.clone()) {
                Ok(s) => {
                    g.surface = Some(s);
                    g.configura();
                    g.aggiorna_margini();
                    #[cfg(target_os = "android")]
                    crate::finestra_pronta();
                }
                Err(e) => avviso!("cannot recreate the surface: {e}"),
            }
            return;
        }
        let (w, h) = std::env::var("KROMA_WINDOW")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))
            })
            .unwrap_or((1280.0, 800.0));
        let attrs = WinitWindow::default_attributes().with_title("Kroma");
        // Android: the activity's window is the whole screen.
        let attrs = if cfg!(target_os = "android") {
            attrs
        } else {
            attrs.with_inner_size(winit::dpi::LogicalSize::new(w, h))
        };
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.errore = Some(e.to_string());
                event_loop.exit();
                return;
            }
        };
        match Grafica::new(window, self.config.take(), self.proxy.clone()) {
            Ok(g) => self.grafica = Some(g),
            Err(e) => {
                self.errore = Some(e);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(g) = self.grafica.as_mut() {
            g.surface = None;
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        event: winit::event::WindowEvent,
    ) {
        use winit::event::WindowEvent as W;
        #[cfg(not(target_os = "android"))]
        if let (Some(s), Some(g)) = (self.secondo.as_mut(), self.grafica.as_ref())
            && s.window.id() == id
        {
            s.evento(g, &event);
            return;
        }
        #[cfg(target_os = "android")]
        let _ = id;
        let Some(g) = self.grafica.as_mut() else {
            return;
        };
        match event {
            W::CloseRequested => event_loop.exit(),
            W::Resized(size) => {
                g.slint
                    .size
                    .set(slint::PhysicalSize::new(size.width, size.height));
                let s = g.window.scale_factor() as f32;
                g.invia(WindowEvent::Resized {
                    size: LogicalSize::new(size.width as f32 / s, size.height as f32 / s),
                });
                g.configura();
                g.aggiorna_margini();
            }
            W::ScaleFactorChanged { scale_factor, .. } => {
                g.invia(WindowEvent::ScaleFactorChanged {
                    scale_factor: scale_factor as f32,
                });
            }
            W::RedrawRequested => {
                g.disegna();
                #[cfg(not(target_os = "android"))]
                if let Some(s) = self.secondo.as_mut() {
                    s.segui(g);
                }
            }
            W::Focused(f) => g.invia(WindowEvent::WindowActiveChanged(f)),
            W::ModifiersChanged(m) => g.modificatori = m.state(),
            W::CursorMoved { position, .. } => {
                g.cursore = g.logica(position.x, position.y);
                g.invia(WindowEvent::PointerMoved {
                    position: g.cursore,
                });
            }
            W::CursorLeft { .. } => g.invia(WindowEvent::PointerExited),
            W::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerEventButton::Left,
                    MouseButton::Right => PointerEventButton::Right,
                    MouseButton::Middle => PointerEventButton::Middle,
                    _ => PointerEventButton::Other,
                };
                let position = g.cursore;
                g.invia(match state {
                    ElementState::Pressed => WindowEvent::PointerPressed { position, button },
                    ElementState::Released => WindowEvent::PointerReleased { position, button },
                });
            }
            W::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 60.0, y * 60.0),
                    MouseScrollDelta::PixelDelta(p) => {
                        let s = g.window.scale_factor();
                        ((p.x / s) as f32, (p.y / s) as f32)
                    }
                };
                g.invia(WindowEvent::PointerScrolled {
                    position: g.cursore,
                    delta_x: dx,
                    delta_y: dy,
                });
            }
            W::Touch(t) => {
                g.cursore = g.logica(t.location.x, t.location.y);
                g.tocco(t.id, t.phase);
            }
            W::KeyboardInput { event, .. } => {
                if let Some(text) = testo_tasto(&event) {
                    g.invia(match (event.state, event.repeat) {
                        (ElementState::Pressed, false) => WindowEvent::KeyPressed { text },
                        (ElementState::Pressed, true) => WindowEvent::KeyPressRepeated { text },
                        (ElementState::Released, _) => WindowEvent::KeyReleased { text },
                    });
                }
            }
            W::Ime(Ime::Commit(s)) => {
                let text: SharedString = s.as_str().into();
                g.invia(WindowEvent::KeyPressed { text: text.clone() });
                g.invia(WindowEvent::KeyReleased { text });
            }
            _ => {}
        }
        let _ = g.modificatori;
        g.aggiorna_tastiera();
        if g.slint.needs_redraw.get() {
            g.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        slint::platform::update_timers_and_animations();
        let Some(g) = self.grafica.as_mut() else {
            return;
        };
        #[cfg(not(target_os = "android"))]
        if crate::secondo::aperta() != self.secondo.is_some() {
            self.secondo = if self.secondo.is_none() {
                Secondo::new(g, event_loop)
                    .inspect_err(|e| {
                        avviso!("cannot open the second window: {e}");
                        crate::secondo::apri(&g.app, false);
                    })
                    .ok()
            } else {
                None
            };
        }
        g.aggiorna_tastiera();
        if cfg!(target_os = "android") && g.margini_letti.elapsed().as_millis() > 500 {
            g.aggiorna_margini();
        }
        if g.slint.needs_redraw.get() {
            g.window.request_redraw();
        }
        event_loop.set_control_flow(match slint::platform::duration_until_next_timer_update() {
            Some(d) => ControlFlow::WaitUntil(Instant::now() + d),
            None => ControlFlow::Wait,
        });
    }
}

/// Runs Kroma in the HDR window until it closes.
#[cfg(not(target_os = "android"))]
pub fn esegui(config: Option<PathBuf>) -> Result<(), slint::PlatformError> {
    let event_loop = EventLoop::<Evento>::with_user_event()
        .build()
        .map_err(|e| slint::PlatformError::Other(e.to_string()))?;
    esegui_con(event_loop, config)
}

/// Runs Kroma in the HDR window on Android, in the activity `app`.
#[cfg(target_os = "android")]
pub fn esegui_android(
    app: slint::android::AndroidApp,
    config: Option<PathBuf>,
) -> Result<(), slint::PlatformError> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = EventLoop::<Evento>::with_user_event()
        .with_android_app(app)
        .build()
        .map_err(|e| slint::PlatformError::Other(e.to_string()))?;
    esegui_con(event_loop, config)
}

/// Test hook: `KROMA_DITA=<pipe>` plays the fingers written there, since no tool can touch a
/// virtual screen. A line is `finger phase x y`, the phase one of `d`own, `m`ove, `u`p.
fn dita_di_prova(proxy: winit::event_loop::EventLoopProxy<Evento>) {
    use std::io::BufRead;
    let Some(p) = std::env::var_os("KROMA_DITA") else {
        return;
    };
    std::thread::spawn(move || {
        while let Ok(f) = std::fs::File::open(&p) {
            for riga in std::io::BufReader::new(f).lines().map_while(Result::ok) {
                let mut c = riga.split_whitespace();
                let (Some(dito), Some(fase), Some(x), Some(y)) = (
                    c.next().and_then(|v| v.parse().ok()),
                    c.next(),
                    c.next().and_then(|v| v.parse().ok()),
                    c.next().and_then(|v| v.parse().ok()),
                ) else {
                    continue;
                };
                let fase = match fase {
                    "d" => TouchPhase::Started,
                    "m" => TouchPhase::Moved,
                    _ => TouchPhase::Ended,
                };
                if proxy.send_event(Evento::Dito(dito, fase, x, y)).is_err() {
                    return;
                }
            }
        }
    });
}

fn esegui_con(
    event_loop: EventLoop<Evento>,
    config: Option<PathBuf>,
) -> Result<(), slint::PlatformError> {
    let proxy = event_loop.create_proxy();
    dita_di_prova(proxy.clone());
    let mut app = Applicazione {
        grafica: None,
        #[cfg(not(target_os = "android"))]
        secondo: None,
        config,
        errore: None,
        proxy,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| slint::PlatformError::Other(e.to_string()))?;
    crate::modifiche::salva_ora();
    kroma_motore::acceleratore::saluta();
    crate::sviluppo::HDR.store(false, Ordering::SeqCst);
    match app.errore {
        Some(e) => Err(slint::PlatformError::Other(format!("HDR window: {e}"))),
        None => Ok(()),
    }
}
