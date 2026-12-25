//! The open photo and its preview: a worker thread develops it through LightCraft's pipeline
//! (on the window's GPU when it can, straight into a texture) and hands the result to the UI
//! thread, which shows it and recomputes the halo from it.
//!
//! Everything here except the worker runs on the UI thread and keeps its state in [`STATO`].

use crate::trattenute::Posto;
use crate::ui::{MainWindow, Pannello};
use kroma_gpu::{HaloMode, HaloPipeline, PolverePipeline, TagliPipeline};
use kroma_motore::{DevelopSettings, Foto, Risultato, Sopra, StageCache};
use slint::ComponentHandle;
use slint::wgpu_30::wgpu;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// Set while Kroma's HDR window runs: photos edited in HDR are then developed in float.
pub static HDR: AtomicBool = AtomicBool::new(false);

/// Photos edited in HDR are shown as a common screen would, on an HDR one too.
pub static VEDI_SDR: AtomicBool = AtomicBool::new(false);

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
    finestra: Option<kroma_motore::Finestra>,
    /// `w × h` is half the size wanted: a control is being dragged.
    ridotta: bool,
    /// The mask to show over it.
    sopra: Sopra,
}

/// A zoomed view: `scala` output pixels per screen pixel of the full-size photo (1 = 100 %),
/// centred on (`cx`, `cy`), fractions of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vista {
    pub scala: f64,
    pub cx: f64,
    pub cy: f64,
}

/// What a develop was asked for: settings, size, part of the photo, mask shown.
type Inviato = (DevelopSettings, u32, u32, Option<Vista>, Sopra);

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
    inviato: Option<Inviato>,
    /// The mask shown over the photo, and what it is proofed for.
    pub sopra: Sopra,
    /// The zoomed view, if any.
    pub vista: Option<Vista>,
    /// The open photo at full resolution, loaded the first time it is zoomed.
    pub piena: Option<Arc<Foto>>,
    pub caricando_piena: bool,
    pub cache_piena: Arc<StageCache>,
    /// The photo is being decoded again with another camera profile.
    ridecodifica: bool,
    /// The last window's whole size, for panning.
    pub intero: (u32, u32),
    /// The part of the photo last shown zoomed: x, y, width and height as fractions.
    parte: Option<(f64, f64, f64, f64)>,
    pub lente: crate::lente::Lente,
    halo: Option<HaloPipeline>,
    /// The HDR window's photo: the last preview as a texture, and whether it is 8-bit sRGB
    /// (else linear float).
    pub foto_hdr: Option<wgpu::Texture>,
    pub foto_hdr_srgb: bool,
    tagli: Option<TagliPipeline>,
    polvere: Option<PolverePipeline>,
    scelta_halo: Option<(HaloMode, f32)>,
    /// The last developed picture on the GPU, for re-running the halo.
    ultima: Option<wgpu::Texture>,
    /// A preset shown while the pointer rests on it, not applied.
    pub prova: Option<DevelopSettings>,
    pub sviluppi: u32,
    pub ms_ultimo: f64,
    /// When the settings last changed: changes in quick succession (a control being dragged)
    /// render at half size, and the full size follows when they stop.
    ultima_modifica: Option<Instant>,
    /// How long the last full-size preview took, in milliseconds.
    ms_pieno: f64,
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
                let zoom = lavoro.finestra.is_some();
                // The HDR window shows photos edited in HDR in float. One render gives both that
                // picture and the 8-bit one the histogram, the halo and the overlay need, and on
                // the window's GPU neither leaves it.
                let (r, hdr) = if HDR.load(Ordering::Relaxed)
                    && !VEDI_SDR.load(Ordering::Relaxed)
                    && lavoro.impostazioni.hdr.enabled
                    // Paper has no light of its own.
                    && lavoro.sopra.prova.is_none()
                {
                    let (r, hdr) = kroma_motore::sviluppa_hdr(
                        &lavoro.foto,
                        &lavoro.impostazioni,
                        lavoro.w,
                        lavoro.h,
                        lavoro.finestra,
                        lavoro.sopra,
                        &lavoro.cache,
                    );
                    if hdr.is_none() {
                        avviso!("HDR render gave no float pixels: showing SDR");
                    }
                    (r, hdr.map(PerSchermo::from))
                } else {
                    let r = kroma_motore::sviluppa_con_velo(
                        &lavoro.foto,
                        &lavoro.impostazioni,
                        (lavoro.w, lavoro.h),
                        lavoro.finestra,
                        lavoro.sopra,
                        &lavoro.cache,
                    );
                    (r, None)
                };
                let ms = inizio.elapsed().as_secs_f64() * 1000.0;
                let arrivo = Arrivo {
                    r,
                    hdr,
                    ms,
                    generazione: lavoro.generazione,
                    zoom,
                    ridotta: lavoro.ridotta,
                };
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        consegna(&app, arrivo);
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
    let nuovo = STATO.with_borrow_mut(|s| {
        // The HDR window reports its device itself, and Slint reports it again.
        let nuovo = s.gpu.as_ref().is_none_or(|(d, _)| d != device);
        s.gpu = Some((device.clone(), queue.clone()));
        nuovo
    });
    if !nuovo {
        return;
    }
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
        s.polvere = None;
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
        s.ridecodifica = false;
        s.lente = crate::lente::Lente::default();
        s.modifiche = Some(modifiche);
        s.iniziali = iniziali;
        s.prova = None;
        s.inviato = None;
    });
}

/// The photo shown is gone from the disk: none is open.
pub fn chiudi(app: &MainWindow) {
    STATO.with_borrow_mut(|s| {
        s.generazione += 1;
        s.foto = None;
        s.modifiche = None;
        s.vista = None;
        s.piena = None;
        s.prova = None;
        s.inviato = None;
    });
    app.set_titolo_foto(slint::SharedString::new());
}

/// Decodes the open photo again when `impostazioni` ask for another camera profile than the one
/// it was decoded with, or for its RAW without noise, once that is made; until then it shows as it is.
pub fn ridecodifica(app: &MainWindow, impostazioni: &DevelopSettings) {
    let chiesto = STATO.with_borrow_mut(|s| {
        let foto = s.foto.as_ref()?;
        if s.ridecodifica
            || (foto.profilo == kroma_motore::profilo_di(impostazioni)
                && !(foto.info.raw && foto.da_pulire(impostazioni)))
        {
            return None;
        }
        s.ridecodifica = true;
        Some((foto.percorso.clone(), s.generazione))
    });
    let Some((percorso, generazione)) = chiesto else {
        return;
    };
    let (weak, impostazioni) = (app.as_weak(), impostazioni.clone());
    std::thread::spawn(move || {
        let esito =
            kroma_motore::carica_per(&percorso, crate::window::lato_sorgente(), &impostazioni);
        let _ = weak.upgrade_in_event_loop(move |app| {
            STATO.with_borrow_mut(|s| {
                if s.generazione != generazione {
                    return;
                }
                s.ridecodifica = false;
                match esito {
                    Ok(f) => {
                        s.foto = Some(Arc::new(f));
                        s.cache = Arc::new(StageCache::default());
                        s.piena = None;
                        s.caricando_piena = false;
                        s.cache_piena = Arc::new(StageCache::default());
                        s.lente.rifai();
                        s.inviato = None;
                    }
                    Err(e) => avviso!("cannot decode with the profile: {e}"),
                }
            });
            let zoom = STATO.with_borrow(|s| s.vista.is_some());
            if zoom {
                crate::zoom::carica_piena(&app);
            }
            app.window().request_redraw();
        });
    });
}

/// A full-size preview slower than this (50 a second) is halved while a control is dragged.
const MS_FLUIDO: f64 = 20.0;

/// Changes closer than this are one drag: they render at half size.
pub const TRASCINAMENTO: std::time::Duration = std::time::Duration::from_millis(250);

/// The photo itself changed under the same settings: the next preview is made anew.
pub fn rifai() {
    STATO.with_borrow_mut(|s| {
        s.inviato = None;
        s.lente.rifai();
    });
}

/// Asks the worker for a preview of `impostazioni` fitting `w × h`, unless that is what it last
/// asked for. Returns `true` when it asked for a reduced preview (a control is being dragged):
/// the caller must draw again after [`TRASCINAMENTO`] so the full size follows.
pub fn richiedi(impostazioni: &DevelopSettings, w: u32, h: u32) -> bool {
    STATO.with_borrow_mut(|s| {
        let Some(anteprima) = s.foto.clone() else {
            return false;
        };
        let vista = s.vista;
        let adesso = Instant::now();
        let cambiate = s.inviato.as_ref().is_none_or(|(u, ..)| u != impostazioni);
        // On a GPU that keeps up, the preview stays at full size even while dragging.
        let ridotta = vista.is_none()
            && cambiate
            && s.ms_pieno > MS_FLUIDO
            && s.ultima_modifica
                .is_some_and(|t| adesso - t < TRASCINAMENTO);
        if cambiate {
            s.ultima_modifica = Some(adesso);
        }
        // A quarter of the pixels while dragging: four times the updates.
        let (w, h) = if ridotta { (w / 2, h / 2) } else { (w, h) };
        let (w, h) = (w.max(64), h.max(64));
        if let Some((ultime, uw, uh, uv, sopra)) = &s.inviato {
            // A resize under 10 % is not worth a render (unless zoomed: the window must fit).
            let simile = |a: u32, b: u32| a.abs_diff(b) * 10 <= b;
            let stessa_misura = if vista.is_some() {
                (w, h) == (*uw, *uh)
            } else {
                simile(w, *uw) && simile(h, *uh)
            };
            if ultime == impostazioni && stessa_misura && *uv == vista && *sopra == s.sopra {
                return false;
            }
        }
        s.inviato = Some((impostazioni.clone(), w, h, vista, s.sopra));
        s.parte = None;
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
                let (iw, ih) = (f64::from(intero.0), f64::from(intero.1));
                s.parte = Some((
                    f64::from(x) / iw,
                    f64::from(y) / ih,
                    f64::from(fw) / iw,
                    f64::from(fh) / ih,
                ));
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
                ridotta,
                sopra: s.sopra,
            });
        }
        ridotta
    })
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
fn consegna(app: &MainWindow, arrivo: Arrivo) {
    let Arrivo {
        r,
        hdr,
        ms,
        generazione,
        zoom,
        ridotta,
    } = arrivo;
    STATO.with_borrow_mut(|s| {
        if generazione != s.generazione {
            return;
        }
        s.sviluppi += 1;
        s.ms_ultimo = ms;
        if !ridotta && !zoom {
            s.ms_pieno = ms;
        }
        s.dimensioni = r.dimensioni();
        // A zoomed window is not the photo: the histogram and the halo keep the whole one's.
        if !zoom {
            crate::curva::istogramma(app, &r.istogramma().luma);
            let (img, ombre, luci) = crate::pannello::istogramma(r.istogramma());
            app.set_istogramma(img);
            app.set_taglio_ombre(ombre);
            app.set_taglio_luci(luci);
        }
        mostra_velo(app, s, &r);
        let (immagine, texture) = in_immagine(s.gpu.as_ref(), r);
        if let Some(img) = immagine {
            // The effects group draws the vignette over the whole photo.
            if !zoom {
                s.posa(Posto::Anteprima, texture.as_ref());
                app.global::<Pannello>().set_anteprima(img.clone());
            }
            s.posa(Posto::Foto, texture.as_ref());
            app.set_preview(img);
        }
        let (Some(texture), Some((device, queue))) = (texture, s.gpu.clone()) else {
            return;
        };
        // The HDR window draws the photo itself: its HDR picture when edited in HDR, else this.
        if HDR.load(Ordering::Relaxed) {
            s.foto_hdr_srgb = hdr.is_none();
            s.foto_hdr = Some(match hdr {
                Some(PerSchermo::Texture(t)) => t,
                Some(PerSchermo::F16 { w, h, dati }) => carica_f16(&device, &queue, w, h, &dati),
                None => texture.clone(),
            });
        }
        if zoom {
            s.ultima = Some(texture);
            mostra_tagli(app, s);
            mostra_polvere(app, s);
            return;
        }
        let riusata = s
            .halo
            .as_mut()
            .is_some_and(|h| h.cambia_sorgente(&device, &texture));
        if !riusata {
            let halo = HaloPipeline::new(&device, &texture);
            match slint::Image::try_from(halo.output().clone()) {
                Ok(img) => {
                    crate::trattenute::posa(&queue, Posto::Alone, Some(halo.output()));
                    app.set_alone_immagine(img);
                }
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
        mostra_polvere(app, s);
    });
    // What is drawn over the photo follows it.
    crate::tela::ridisegna(app);
}

/// A developed picture as an image Slint shows, and as a texture on `gpu`.
pub fn in_immagine(
    gpu: Option<&(wgpu::Device, wgpu::Queue)>,
    r: Risultato,
) -> (Option<slint::Image>, Option<wgpu::Texture>) {
    match r {
        Risultato::Texture { texture, .. } => {
            // Slint shows only textures it may also render into; LightCraft's has no
            // RENDER_ATTACHMENT, so it is copied (on the GPU) into one that does.
            let texture = match gpu {
                Some((device, queue)) => per_slint(device, queue, texture),
                None => texture,
            };
            let img = slint::Image::try_from(texture.clone())
                .inspect_err(|e| avviso!("preview import failed: {e:?}"))
                .ok();
            (img, Some(texture))
        }
        Risultato::Pixel { immagine, .. } => {
            let (w, h) = (immagine.width as u32, immagine.height as u32);
            let px: &[u8] = bytemuck_bytes(&immagine.data);
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(px, w, h);
            let texture = gpu.map(|(device, queue)| carica_texture(device, queue, px, w, h));
            (Some(slint::Image::from_rgba8(buf)), texture)
        }
    }
}

/// Shows the mask that came with a preview, or takes the last one away.
fn mostra_velo(app: &MainWindow, s: &Stato, r: &Risultato) {
    let g = app.global::<crate::ui::Maschere>();
    let velo = match (r, s.gpu.as_ref()) {
        (Risultato::Texture { velo: Some(t), .. }, Some((device, queue))) => {
            Some(per_slint(device, queue, t.clone()))
        }
        _ => None,
    };
    let img = velo
        .as_ref()
        .and_then(|t| slint::Image::try_from(t.clone()).ok());
    g.set_velo_pronto(img.is_some());
    if let Some(img) = img {
        s.posa(Posto::Velo, velo.as_ref());
        g.set_velo_immagine(img);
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
    let velo = pass.run(&device, &queue, &texture);
    match slint::Image::try_from(velo.clone()) {
        Ok(img) => {
            crate::trattenute::posa(&queue, Posto::Tagli, Some(&velo));
            app.set_tagli(img);
        }
        Err(e) => avviso!("clipping overlay import failed: {e:?}"),
    }
}

/// The user turned the clipping warning on or off.
pub fn tagli_cambiati(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_tagli(app, s));
}

/// Recomputes the dust view of the last preview while the retouching tool shows it.
fn mostra_polvere(app: &MainWindow, s: &mut Stato) {
    let g = app.global::<crate::ui::Macchie>();
    if !g.get_vista() || app.global::<crate::ui::Tela>().get_strumento() != crate::tela::MACCHIE {
        return;
    }
    let (Some(texture), Some((device, queue))) = (s.ultima.clone(), s.gpu.clone()) else {
        return;
    };
    let lungo = crate::tela::lungo_mostrato(s, texture.width()) as f32;
    let pass = s
        .polvere
        .get_or_insert_with(|| PolverePipeline::new(&device));
    let velo = pass.run(&device, &queue, &texture, lungo, g.get_soglia());
    match slint::Image::try_from(velo.clone()) {
        Ok(img) => {
            crate::trattenute::posa(&queue, Posto::Polvere, Some(&velo));
            g.set_polvere(img);
        }
        Err(e) => avviso!("dust view import failed: {e:?}"),
    }
}

/// The dust view was turned on or off, or its threshold moved.
pub fn polvere_cambiata(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_polvere(app, s));
}

impl Stato {
    /// The part of the developed photo that is shown: x, y, width and height as fractions.
    pub fn parte_mostrata(&self) -> (f64, f64, f64, f64) {
        self.parte.unwrap_or((0.0, 0.0, 1.0, 1.0))
    }

    /// A point of what is shown (fractions), as a point of the whole developed photo.
    pub fn sulla_foto(&self, x: f64, y: f64) -> (f64, f64) {
        self.parte
            .map_or((x, y), |(px, py, w, h)| (px + x * w, py + y * h))
    }

    /// Slint shows `texture` at `posto` from now on (see [`crate::trattenute`]).
    pub fn posa(&self, posto: Posto, texture: Option<&wgpu::Texture>) {
        if let Some((_, queue)) = &self.gpu {
            crate::trattenute::posa(queue, posto, texture);
        }
    }

    /// The window's device, if it develops there.
    pub fn gpu(&self) -> Option<&(wgpu::Device, wgpu::Queue)> {
        self.gpu.as_ref()
    }

    /// The halo's texture, for the HDR window.
    #[must_use]
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn halo_texture(&self) -> Option<wgpu::Texture> {
        self.halo.as_ref().map(|h| h.output().clone())
    }
}

/// A developed preview on its way from the worker to the UI thread.
struct Arrivo {
    r: Risultato,
    /// The HDR picture, for the HDR window.
    hdr: Option<PerSchermo>,
    ms: f64,
    generazione: u64,
    zoom: bool,
    /// Rendered at half size, while a control is dragged.
    ridotta: bool,
}

/// An HDR picture ready to show.
enum PerSchermo {
    /// Already on the window's GPU.
    Texture(wgpu::Texture),
    /// RGBA half floats to upload (the CPU pipeline).
    F16 { w: u32, h: u32, dati: Vec<u16> },
}

impl From<kroma_motore::FotoHdr> for PerSchermo {
    fn from(f: kroma_motore::FotoHdr) -> Self {
        match f {
            kroma_motore::FotoHdr::Texture(t) => Self::Texture(t),
            kroma_motore::FotoHdr::Float { w, h, rgb } => Self::F16 {
                w,
                h,
                dati: in_f16(&rgb),
            },
        }
    }
}

/// Uploads linear RGBA half floats.
fn carica_f16(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    f16: &[u16],
) -> wgpu::Texture {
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
        bytemuck_u16(f16),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8 * w),
            rows_per_image: Some(h),
        },
        size,
    );
    t
}

/// Linear RGB floats to RGBA half floats, on every core (a 4K preview is millions of pixels).
fn in_f16(rgb: &[f32]) -> Vec<u16> {
    let px = rgb.len() / 3;
    let mut out = vec![0u16; px * 4];
    let fili = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let per_filo = px.div_ceil(fili).max(1);
    std::thread::scope(|scope| {
        for (dst, src) in out.chunks_mut(per_filo * 4).zip(rgb.chunks(per_filo * 3)) {
            scope.spawn(move || {
                for (d, s) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<3>().0)
                {
                    *d = [s[0], s[1], s[2], 1.0].map(|v| half::f16::from_f32(v).to_bits());
                }
            });
        }
    });
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_become_opaque_half_floats() {
        let h = in_f16(&[0.0, 0.5, 4.0, 1.0, 0.25, 0.0625]);
        let v: Vec<f32> = h
            .iter()
            .map(|&b| half::f16::from_bits(b).to_f32())
            .collect();
        assert_eq!(v, [0.0, 0.5, 4.0, 1.0, 1.0, 0.25, 0.0625, 1.0]);
    }
}
