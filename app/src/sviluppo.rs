//! The open photo and its preview: a worker thread develops it through LightCraft's pipeline
//! (on the window's GPU when it can, straight into a texture) and hands the result to the UI
//! thread, which shows it and recomputes the halo from it.
//!
//! Everything here except the worker runs on the UI thread and keeps its state in [`STATO`].

use crate::ui::MainWindow;
use kroma_gpu::{HaloMode, HaloPipeline, TagliPipeline};
use kroma_motore::{DevelopSettings, Foto, Risultato, StageCache};
use slint::ComponentHandle;
use slint::wgpu_30::wgpu;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// Set while Kroma's HDR window runs: photos edited in HDR are then developed in float.
pub static HDR: AtomicBool = AtomicBool::new(false);

/// One develop request; the worker keeps only the newest.
struct Lavoro {
    foto: Arc<Foto>,
    impostazioni: DevelopSettings,
    w: u32,
    h: u32,
    cache: Arc<StageCache>,
    /// Which photo this is for: results for a photo no longer open are dropped.
    generazione: u64,
    /// Zoomed: the whole picture's size and the window (x, y, w, h) to develop of it.
    finestra: Option<Finestra>,
}

/// The whole zoomed picture's size, and the window (x, y, w, h) of it to develop.
type Finestra = ((u32, u32), (u32, u32, u32, u32));

/// A zoomed view: `scala` output pixels per screen pixel of the full-size photo (1 = 100 %),
/// centred on (`cx`, `cy`), fractions of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vista {
    pub scala: f64,
    pub cx: f64,
    pub cy: f64,
}

/// State of the open photo (UI thread only).
#[derive(Default)]
pub struct Stato {
    /// The window's device, once Slint has created it.
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    lavori: Option<mpsc::Sender<Lavoro>>,
    pub foto: Option<Arc<Foto>>,
    cache: Arc<StageCache>,
    generazione: u64,
    /// The settings the open photo started from.
    pub iniziali: DevelopSettings,
    /// The open photo's current settings (the panel edits them).
    pub impostazioni: DevelopSettings,
    /// Its `.kroma` file and undo history.
    pub modifiche: Option<crate::modifiche::Modifiche>,
    /// What was last sent to the worker.
    inviato: Option<(DevelopSettings, u32, u32, Option<Vista>)>,
    /// The zoomed view, if any.
    pub vista: Option<Vista>,
    /// The open photo at full resolution, loaded the first time it is zoomed.
    pub piena: Option<Arc<Foto>>,
    pub caricando_piena: bool,
    pub cache_piena: Arc<StageCache>,
    /// The last window's whole size, for panning.
    pub intero: (u32, u32),
    halo: Option<HaloPipeline>,
    /// The HDR window's photo: the last preview as a texture, and whether it is 8-bit sRGB
    /// (else linear float).
    pub foto_hdr: Option<wgpu::Texture>,
    pub foto_hdr_srgb: bool,
    tagli: Option<TagliPipeline>,
    scelta_halo: Option<(HaloMode, f32)>,
    /// The last developed picture on the GPU, for re-running the halo.
    ultima: Option<wgpu::Texture>,
    /// The last preview's luminance histogram, for the curve editor.
    pub luma: Option<Vec<u32>>,
    pub sviluppi: u32,
    pub ms_ultimo: f64,
    pub dimensioni: (u32, u32),
}

thread_local! {
    /// The UI thread's photo state.
    pub static STATO: RefCell<Stato> = RefCell::new(Stato::default());
}

/// Starts the develop worker; results come back to `app` on the UI thread.
pub fn avvia(app: &MainWindow) {
    let (tx, rx) = mpsc::channel::<Lavoro>();
    let weak = app.as_weak();
    std::thread::Builder::new()
        .name("kroma-sviluppo".into())
        .spawn(move || {
            while let Ok(mut lavoro) = rx.recv() {
                // Only the newest request matters: a slider dragged quickly queues many.
                while let Ok(nuovo) = rx.try_recv() {
                    lavoro = nuovo;
                }
                let inizio = Instant::now();
                let r = match lavoro.finestra {
                    Some((intero, f)) => kroma_motore::sviluppa_finestra(
                        &lavoro.foto,
                        &lavoro.impostazioni,
                        intero,
                        f,
                        &lavoro.cache,
                    ),
                    None => kroma_motore::sviluppa(
                        &lavoro.foto,
                        &lavoro.impostazioni,
                        lavoro.w,
                        lavoro.h,
                        &lavoro.cache,
                    ),
                };
                let zoom = lavoro.finestra.is_some();
                // The HDR window shows photos edited in HDR in float.
                let float = (HDR.load(Ordering::Relaxed)
                    && lavoro.impostazioni.hdr.enabled
                    && !zoom)
                    .then(|| {
                        kroma_motore::sviluppa_hdr(
                            &lavoro.foto,
                            &lavoro.impostazioni,
                            lavoro.w,
                            lavoro.h,
                            &lavoro.cache,
                        )
                    })
                    .flatten()
                    .or_else(|| {
                        if HDR.load(Ordering::Relaxed) && lavoro.impostazioni.hdr.enabled && !zoom {
                            avviso!("HDR render gave no float pixels: showing SDR");
                        }
                        None
                    });
                let ms = inizio.elapsed().as_secs_f64() * 1000.0;
                let generazione = lavoro.generazione;
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        if let Some(f) = float {
                            consegna_float(&app, f);
                        }
                        consegna(&app, r, ms, generazione, zoom);
                    }
                });
            }
        })
        .expect("cannot start the develop thread");
    STATO.with_borrow_mut(|s| s.lavori = Some(tx));
}

/// Slint created its device: develop on it from now on. Adopting it builds LightCraft's
/// kernels (up to a couple of seconds), so it happens on a thread of its own; until then
/// renders run on the CPU.
pub fn dispositivo_pronto(device: &wgpu::Device, queue: &wgpu::Queue) {
    STATO.with_borrow_mut(|s| s.gpu = Some((device.clone(), queue.clone())));
    let (device, queue) = (device.clone(), queue.clone());
    kroma_motore::gpu::set_window_device_pending(true);
    let _ = std::thread::Builder::new()
        .name("kroma-gpu".into())
        .spawn(move || {
            let info = device.adapter_info();
            let inizio = Instant::now();
            match kroma_motore::gpu::adopt_window_device(device, queue, info.clone()) {
                Ok(()) => avviso!(
                    "kroma: developing on {} ({:?}), ready in {:.0} ms",
                    info.name,
                    info.backend,
                    inizio.elapsed().as_secs_f64() * 1000.0
                ),
                Err(e) => avviso!("not developing on the window's GPU: {e}"),
            }
        });
}

/// Slint dropped its device (window closed or the surface was lost).
pub fn dispositivo_perso() {
    STATO.with_borrow_mut(|s| {
        s.gpu = None;
        s.halo = None;
        s.tagli = None;
        s.ultima = None;
    });
}

/// A photo was opened: it becomes the one shown, with its saved edits (`modifiche`) or from
/// `iniziali`, its neutral settings.
pub fn apri(foto: Foto, iniziali: DevelopSettings, modifiche: crate::modifiche::Modifiche) {
    STATO.with_borrow_mut(|s| {
        s.generazione += 1;
        s.foto = Some(Arc::new(foto));
        s.cache = Arc::new(StageCache::default());
        s.impostazioni = modifiche.cronologia.attuale().clone();
        s.vista = None;
        s.piena = None;
        s.caricando_piena = false;
        s.cache_piena = Arc::new(StageCache::default());
        s.modifiche = Some(modifiche);
        s.iniziali = iniziali;
        s.inviato = None;
    });
}

/// Asks for a new preview if the settings or the size changed since the last request.
pub fn richiedi(impostazioni: &DevelopSettings, w: u32, h: u32) {
    STATO.with_borrow_mut(|s| {
        let Some(anteprima) = s.foto.clone() else {
            return;
        };
        let (w, h) = (w.max(64), h.max(64));
        let vista = s.vista;
        if let Some((ultime, uw, uh, uv)) = &s.inviato {
            // A resize under 10 % is not worth a render (unless zoomed: the window must fit).
            let simile = |a: u32, b: u32| a.abs_diff(b) * 10 <= b;
            let stessa_misura = if vista.is_some() {
                (w, h) == (*uw, *uh)
            } else {
                simile(w, *uw) && simile(h, *uh)
            };
            if ultime == impostazioni && stessa_misura && *uv == vista {
                return;
            }
        }
        s.inviato = Some((impostazioni.clone(), w, h, vista));
        let (foto, finestra, piena) = match vista {
            None => (anteprima, None, false),
            Some(v) => {
                // The full-size photo once loaded, the preview scaled up until then.
                let foto = s.piena.clone().unwrap_or(anteprima);
                let piena = s.piena.is_some();
                let (pw, ph) = kroma_motore::dimensioni_piene(&foto, impostazioni);
                let intero = (
                    (pw * v.scala).round().max(1.0) as u32,
                    (ph * v.scala).round().max(1.0) as u32,
                );
                let (fw, fh) = (w.min(intero.0), h.min(intero.1));
                let x = ((v.cx * f64::from(intero.0)) as i64 - i64::from(fw) / 2)
                    .clamp(0, i64::from(intero.0 - fw)) as u32;
                let y = ((v.cy * f64::from(intero.1)) as i64 - i64::from(fh) / 2)
                    .clamp(0, i64::from(intero.1 - fh)) as u32;
                s.intero = intero;
                (foto, Some((intero, (x, y, fw, fh))), piena)
            }
        };
        if let Some(tx) = &s.lavori {
            let _ = tx.send(Lavoro {
                foto,
                impostazioni: impostazioni.clone(),
                w,
                h,
                cache: if piena {
                    s.cache_piena.clone()
                } else {
                    s.cache.clone()
                },
                generazione: s.generazione,
                finestra,
            });
        }
    });
}

/// The halo the user chose. Neutral (2) needs no halo: keep the last one ready.
fn scelta_halo(app: &MainWindow) -> (HaloMode, f32) {
    let mode = match app.get_modo_alone() {
        1 => HaloMode::Dominant,
        _ => HaloMode::Blurred,
    };
    (mode, app.get_intensita_alone())
}

/// Re-runs the halo when the user changed its mode or intensity.
pub fn aggiorna_halo(app: &MainWindow) {
    let scelta = scelta_halo(app);
    STATO.with_borrow_mut(|s| {
        if s.scelta_halo == Some(scelta) {
            return;
        }
        s.scelta_halo = Some(scelta);
        if let (Some(halo), Some((device, queue))) = (&s.halo, &s.gpu) {
            halo.run(device, queue, scelta.0, scelta.1);
        }
    });
}

/// A developed preview arrived: show it and recompute the halo.
fn consegna(app: &MainWindow, r: Risultato, ms: f64, generazione: u64, zoom: bool) {
    let nuova = STATO.with_borrow_mut(|s| {
        if generazione != s.generazione {
            return false;
        }
        s.sviluppi += 1;
        s.ms_ultimo = ms;
        s.dimensioni = r.dimensioni();
        // A zoomed window is not the photo: the histogram and the halo keep the whole one's.
        if !zoom {
            s.luma = Some(r.istogramma().luma.clone());
            let (img, ombre, luci) = crate::pannello::istogramma(r.istogramma());
            app.set_istogramma(img);
            app.set_taglio_ombre(ombre);
            app.set_taglio_luci(luci);
        }
        let texture = match r {
            Risultato::Texture { texture, .. } => {
                // Slint shows only textures it may also render into; LightCraft's has no
                // RENDER_ATTACHMENT, so it is copied (on the GPU) into one that does.
                let texture = match s.gpu.as_ref() {
                    Some((device, queue)) => per_slint(device, queue, texture),
                    None => texture,
                };
                match slint::Image::try_from(texture.clone()) {
                    Ok(img) => app.set_preview(img),
                    Err(e) => avviso!("preview import failed: {e:?}"),
                }
                Some(texture)
            }
            Risultato::Pixel { immagine, .. } => {
                let (w, h) = (immagine.width as u32, immagine.height as u32);
                let px: &[u8] = bytemuck_bytes(&immagine.data);
                let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(px, w, h);
                app.set_preview(slint::Image::from_rgba8(buf));
                // The halo reads a texture: upload the pixels for it.
                s.gpu
                    .as_ref()
                    .map(|(device, queue)| carica_texture(device, queue, px, w, h))
            }
        };
        let (Some(texture), Some((device, queue))) = (texture, s.gpu.clone()) else {
            return true;
        };
        // The HDR window draws the photo itself: the SDR preview, unless the photo is edited in
        // HDR (its float preview arrived just before this).
        if HDR.load(Ordering::Relaxed) && !s.impostazioni.hdr.enabled {
            s.foto_hdr = Some(texture.clone());
            s.foto_hdr_srgb = true;
        }
        if zoom {
            s.ultima = Some(texture);
            mostra_tagli(app, s);
            return false;
        }
        let riusata = s
            .halo
            .as_mut()
            .is_some_and(|h| h.cambia_sorgente(&device, &texture));
        if !riusata {
            let halo = HaloPipeline::new(&device, &texture);
            match slint::Image::try_from(halo.output().clone()) {
                Ok(img) => app.set_alone_immagine(img),
                Err(e) => avviso!("halo import failed: {e:?}"),
            }
            s.halo = Some(halo);
        }
        let scelta = scelta_halo(app);
        s.scelta_halo = Some(scelta);
        if let Some(halo) = &s.halo {
            halo.run(&device, &queue, scelta.0, scelta.1);
        }
        s.ultima = Some(texture);
        mostra_tagli(app, s);
        true
    });
    // The curve editor shows this preview's luminance.
    if nuova {
        crate::curva::disegna(app);
    }
}

/// Recomputes the clipping overlay of the last preview when it is shown.
fn mostra_tagli(app: &MainWindow, s: &mut Stato) {
    if !app.get_mostra_tagli() {
        return;
    }
    let (Some(texture), Some((device, queue))) = (s.ultima.clone(), s.gpu.clone()) else {
        return;
    };
    let pass = s.tagli.get_or_insert_with(|| TagliPipeline::new(&device));
    match slint::Image::try_from(pass.run(&device, &queue, &texture)) {
        Ok(img) => app.set_tagli(img),
        Err(e) => avviso!("clipping overlay import failed: {e:?}"),
    }
}

/// The user turned the clipping warning on or off.
pub fn tagli_cambiati(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_tagli(app, s));
}

impl Stato {
    /// The halo's texture, for the HDR window.
    #[must_use]
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn halo_texture(&self) -> Option<wgpu::Texture> {
        self.halo.as_ref().map(|h| h.output().clone())
    }
}

/// An HDR preview arrived (linear float RGB): uploaded as the HDR window's photo.
fn consegna_float(
    _app: &MainWindow,
    (w, h, rgb, _isto): (u32, u32, Vec<f32>, kroma_motore::Histogram),
) {
    STATO.with_borrow_mut(|s| {
        let Some((device, queue)) = s.gpu.clone() else {
            return;
        };
        let dati: Vec<u16> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 1.0].map(|v| half::f16::from_f32(v).to_bits()))
            .collect();
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kroma.foto_hdr"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            t.as_image_copy(),
            bytemuck_u16(&dati),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * w),
                rows_per_image: Some(h),
            },
            size,
        );
        s.foto_hdr = Some(t);
        s.foto_hdr_srgb = false;
    });
}

fn bytemuck_u16(v: &[u16]) -> &[u8] {
    bytemuck::cast_slice(v)
}

/// `[[u8; 4]]` as bytes.
fn bytemuck_bytes(px: &[[u8; 4]]) -> &[u8] {
    px.as_flattened()
}

/// `t`, or a copy of it that Slint accepts (`TEXTURE_BINDING` and `RENDER_ATTACHMENT`).
fn per_slint(device: &wgpu::Device, queue: &wgpu::Queue, t: wgpu::Texture) -> wgpu::Texture {
    let serve = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
    if t.usage().contains(serve) || !t.usage().contains(wgpu::TextureUsages::COPY_SRC) {
        return t;
    }
    let copia = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kroma.anteprima"),
        size: t.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: t.format(),
        usage: serve | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("kroma.anteprima"),
    });
    enc.copy_texture_to_texture(t.as_image_copy(), copia.as_image_copy(), t.size());
    queue.submit(Some(enc.finish()));
    copia
}

/// An `Rgba8Unorm` texture holding `px`, readable by shaders.
fn carica_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    px: &[u8],
    w: u32,
    h: u32,
) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kroma.anteprima_cpu"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &t,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        px,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        size,
    );
    t
}
