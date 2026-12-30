//! The colours of the screen: photos on it go through its ICC profile, so that a wide or a
//! calibrated screen shows them as they are. Exports, and everything kept, stay as they were.

use crate::{DevelopSettings, Foto, Rgba8, Risultato, StageCache, gpu::wgpu};
use lightcraft_engine::display::{Display, DisplayKind};
use lightcraft_pipeline::RenderRequest;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use wgpu::util::DeviceExt as _;

/// The steps of a profile's table on each side.
const PASSI: usize = 49;

/// A screen, as its profile tells it.
#[derive(Debug)]
pub struct Schermo {
    d: Display,
    /// What turns a photo made for the screen's colours into its signals: three curves of 256
    /// (`lato` 0) or a cube of `lato` steps. Empty when they are the same.
    tavola: Vec<[u8; 4]>,
    lato: u32,
}

impl Schermo {
    /// Reads the profile at `p`.
    ///
    /// # Errors
    /// The file cannot be read, or is no profile of a screen.
    pub fn apri(p: &Path) -> Result<Self, String> {
        Display::load(&p.to_string_lossy()).map(Self::nuovo)
    }

    /// The profile whose file is `bytes`.
    ///
    /// # Errors
    /// They are no profile of a screen.
    pub fn da_byte(bytes: &[u8]) -> Result<Self, String> {
        Display::from_bytes("screen", bytes).map(Self::nuovo)
    }

    fn nuovo(d: Display) -> Self {
        let img = |data: Vec<[u8; 4]>| {
            let mut i = Rgba8 {
                width: data.len(),
                height: 1,
                data,
            };
            if d.profile.correct(&mut i).is_err() {
                i.data.clear();
            }
            i.data
        };
        let (tavola, lato) = if !d.profile.needs_correction() {
            (Vec::new(), 0)
        } else if d.profile.kind == DisplayKind::MatrixTrc {
            (img((0..=255).map(|v| [v, v, v, 255]).collect()), 0)
        } else {
            let v = |i: usize| (i * 255 / (PASSI - 1)) as u8;
            let cubo = (0..PASSI.pow(3))
                .map(|i| {
                    [
                        v(i % PASSI),
                        v(i / PASSI % PASSI),
                        v(i / PASSI / PASSI),
                        255,
                    ]
                })
                .collect();
            (img(cubo), PASSI as u32)
        };
        Self { d, tavola, lato }
    }

    /// The name the profile gives itself.
    #[must_use]
    pub fn nome(&self) -> &str {
        &self.d.profile.description
    }
}

impl PartialEq for Schermo {
    fn eq(&self, o: &Self) -> bool {
        self.d.id() == o.d.id()
    }
}

static ORA: RwLock<Option<Arc<Schermo>>> = RwLock::new(None);

/// Photos shown from now on are for `s`; `None`: the system takes care of the colours, or the
/// screen is an ordinary one.
pub fn usa(s: Option<Arc<Schermo>>) {
    *ORA.write().unwrap_or_else(PoisonError::into_inner) = s;
}

/// The screen photos are made for.
#[must_use]
pub fn ora() -> Option<Arc<Schermo>> {
    ORA.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// An ordinary picture, about to be shown, in the colours of the screen.
pub fn adatta(img: &mut Rgba8) {
    if let Some(s) = ora()
        && let Err(e) = s.d.profile.from_srgb(img)
    {
        eprintln!("the screen's profile: {e}");
    }
}

/// Develops for the screen.
pub(crate) fn rendi(
    foto: &Foto,
    s: &DevelopSettings,
    mut req: RenderRequest,
    cache: &StageCache,
) -> Risultato {
    let Some(sch) = ora() else {
        return crate::rendi(foto, s, &req, cache);
    };
    req.display = Some(sch.d.space);
    match crate::rendi(foto, s, &req, cache) {
        Risultato::Texture {
            texture,
            istogramma,
            velo,
        } => Risultato::Texture {
            texture: in_segnali(&sch, texture),
            istogramma,
            velo,
        },
        Risultato::Pixel {
            mut immagine,
            istogramma,
        } => {
            if let Err(e) = sch.d.profile.correct(&mut immagine) {
                eprintln!("the screen's profile: {e}");
            }
            Risultato::Pixel {
                immagine,
                istogramma,
            }
        }
    }
}

/// The pass on the window's GPU, and the table it reads.
struct Passo {
    device: wgpu::Device,
    pipeline: wgpu::ComputePipeline,
    tavola: Option<(u64, wgpu::Buffer)>,
}

static PASSO: Mutex<Option<Passo>> = Mutex::new(None);

fn in_segnali(s: &Schermo, texture: wgpu::Texture) -> wgpu::Texture {
    if s.tavola.is_empty() {
        return texture;
    }
    let Some((device, queue)) = crate::gpu::window_device() else {
        return texture;
    };
    let mut p = PASSO.lock().unwrap_or_else(PoisonError::into_inner);
    p.take_if(|p| p.device != device);
    let p = p.get_or_insert_with(|| {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kroma.schermo.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("schermo.wgsl").into()),
        });
        Passo {
            pipeline: device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("kroma.schermo"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            }),
            device: device.clone(),
            tavola: None,
        }
    });
    p.applica(s, &queue, &texture)
}

impl Passo {
    fn applica(
        &mut self,
        s: &Schermo,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> wgpu::Texture {
        let device = &self.device;
        self.tavola.take_if(|(id, _)| *id != s.d.id());
        let (_, tavola) = self.tavola.get_or_insert_with(|| {
            let mut dati = vec![s.lato];
            dati.extend(s.tavola.iter().map(|p| u32::from_le_bytes(*p)));
            let b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("kroma.schermo"),
                contents: bytemuck::cast_slice(&dati),
                usage: wgpu::BufferUsages::STORAGE,
            });
            (s.d.id(), b)
        });
        let size = texture.size();
        let fuori = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.schermo"),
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
        let vista = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (da, a) = (vista(texture), vista(&fuori));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&da),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&a),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tavola.as_entire_binding(),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(16), size.height.div_ceil(16), 1);
        }
        queue.submit(Some(enc.finish()));
        fuori
    }
}
