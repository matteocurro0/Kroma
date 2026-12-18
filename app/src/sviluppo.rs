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
use std::sync::mpsc;
use std::time::Instant;

/// One develop request; the worker keeps only the newest.
struct Lavoro {
    foto: Arc<Foto>,
    impostazioni: DevelopSettings,
    w: u32,
    h: u32,
    cache: Arc<StageCache>,
    /// Which photo this is for: results for a photo no longer open are dropped.
    generazione: u64,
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
    inviato: Option<(DevelopSettings, u32, u32)>,
    halo: Option<HaloPipeline>,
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
                let r = kroma_motore::sviluppa(
                    &lavoro.foto,
                    &lavoro.impostazioni,
                    lavoro.w,
                    lavoro.h,
                    &lavoro.cache,
                );
                let ms = inizio.elapsed().as_secs_f64() * 1000.0;
                let generazione = lavoro.generazione;
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        consegna(&app, r, ms, generazione);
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
                Ok(()) => eprintln!(
                    "kroma: developing on {} ({:?}), ready in {:.0} ms",
                    info.name,
                    info.backend,
                    inizio.elapsed().as_secs_f64() * 1000.0
                ),
                Err(e) => eprintln!("kroma: not developing on the window's GPU: {e}"),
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
        s.modifiche = Some(modifiche);
        s.iniziali = iniziali;
        s.inviato = None;
    });
}

/// Asks for a new preview if the settings or the size changed since the last request.
pub fn richiedi(impostazioni: &DevelopSettings, w: u32, h: u32) {
    STATO.with_borrow_mut(|s| {
        let Some(foto) = s.foto.clone() else { return };
        let (w, h) = (w.max(64), h.max(64));
        if let Some((ultime, uw, uh)) = &s.inviato {
            // A resize under 10 % is not worth a render.
            let simile = |a: u32, b: u32| a.abs_diff(b) * 10 <= b;
            if ultime == impostazioni && simile(w, *uw) && simile(h, *uh) {
                return;
            }
        }
        s.inviato = Some((impostazioni.clone(), w, h));
        if let Some(tx) = &s.lavori {
            let _ = tx.send(Lavoro {
                foto,
                impostazioni: impostazioni.clone(),
                w,
                h,
                cache: s.cache.clone(),
                generazione: s.generazione,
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
fn consegna(app: &MainWindow, r: Risultato, ms: f64, generazione: u64) {
    let nuova = STATO.with_borrow_mut(|s| {
        if generazione != s.generazione {
            return false;
        }
        s.sviluppi += 1;
        s.ms_ultimo = ms;
        s.dimensioni = r.dimensioni();
        s.luma = Some(r.istogramma().luma.clone());
        let (img, ombre, luci) = crate::pannello::istogramma(r.istogramma());
        app.set_istogramma(img);
        app.set_taglio_ombre(ombre);
        app.set_taglio_luci(luci);
        let texture = match r {
            Risultato::Texture { texture, .. } => {
                match slint::Image::try_from(texture.clone()) {
                    Ok(img) => app.set_preview(img),
                    Err(e) => eprintln!("kroma: preview import failed: {e:?}"),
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
        let riusata = s
            .halo
            .as_mut()
            .is_some_and(|h| h.cambia_sorgente(&device, &texture));
        if !riusata {
            let halo = HaloPipeline::new(&device, &texture);
            match slint::Image::try_from(halo.output().clone()) {
                Ok(img) => app.set_alone_immagine(img),
                Err(e) => eprintln!("kroma: halo import failed: {e:?}"),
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
        Err(e) => eprintln!("kroma: clipping overlay import failed: {e:?}"),
    }
}

/// The user turned the clipping warning on or off.
pub fn tagli_cambiati(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_tagli(app, s));
}

/// `[[u8; 4]]` as bytes.
fn bytemuck_bytes(px: &[[u8; 4]]) -> &[u8] {
    px.as_flattened()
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
