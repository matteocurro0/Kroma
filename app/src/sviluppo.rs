//! The open photo and its preview: a worker thread develops it through LightCraft's pipeline
//! (on the window's GPU when it can, straight into a texture) and hands the result to the UI
//! thread, which shows it and recomputes the halo from it.
//!
//! Everything here except the worker runs on the UI thread and keeps its state in [`STATO`].

use crate::trattenute::Posto;
use crate::ui::{MainWindow, Pannello};
use kroma_gpu::{HaloMode, HaloPipeline, PolverePipeline, TagliPipeline, VettoriPipeline};
use kroma_motore::{DevelopSettings, Foto, Risultato, Sopra, StageCache};
use slint::ComponentHandle;
use slint::wgpu_30::wgpu;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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
    /// Counts the sharp pictures asked for.
    numero: u64,
    /// Counts all that is asked for.
    ordine: u64,
}

/// A zoomed view: `scala` output pixels per screen pixel of the full-size photo (1 = 100 %),
/// centred on (`cx`, `cy`), fractions of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vista {
    pub scala: f64,
    pub cx: f64,
    pub cy: f64,
}

/// What a develop of the whole photo was asked for: settings, size, mask shown.
type Inviato = (DevelopSettings, u32, u32, Sopra);

/// What a sharp picture of the part in view was asked for: settings, the window, whether from the
/// photo at full resolution, mask shown.
type InviataNitida = (DevelopSettings, kroma_motore::Finestra, bool, Sopra);

/// A part of the photo: x, y, width and height as fractions.
pub type Parte = (f64, f64, f64, f64);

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
    inviata_nitida: Option<InviataNitida>,
    /// The sharp pictures asked for and come back: while they differ one is being made.
    chieste: u64,
    giunte: u64,
    /// The last picture asked for, of the whole photo and of the part in view; and the last one
    /// that another device made.
    ordine: [u64; 2],
    da_lontano: [u64; 2],
    /// How long the last one took, in milliseconds.
    ms_nitida: f64,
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
    /// A photo was just opened and nothing of it is on the screen yet.
    attesa: bool,
    /// The size of the photo's zone, and since when.
    zona: Option<((u32, u32), Instant)>,
    /// The part of the photo in view, when zoomed.
    pub parte: Option<Parte>,
    /// The part of the photo the last developed picture holds.
    parte_ultima: Option<Parte>,
    pub lente: crate::lente::Lente,
    halo: Option<HaloPipeline>,
    /// The photo the halo is of, and since when it takes the place of the one before.
    halo_di: u64,
    halo_da: Option<Instant>,
    /// The HDR window's photo: the last preview as a texture, and whether it is 8-bit sRGB
    /// (else linear float).
    pub foto_hdr: Option<wgpu::Texture>,
    pub foto_hdr_srgb: bool,
    /// The same for the sharp picture of the part in view.
    pub nitida_hdr: Option<(wgpu::Texture, bool)>,
    tagli: Option<TagliPipeline>,
    polvere: Option<PolverePipeline>,
    vettori: Option<VettoriPipeline>,
    /// The whole photo as last developed, for the vectorscope.
    intera: Option<wgpu::Texture>,
    scelta_halo: Option<(HaloMode, f32, bool)>,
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
            // The newest request for the sharp picture in view, and for the whole photo: a slider
            // dragged quickly queues many. What is in view comes first.
            let (mut nitida, mut intera) = (None, None);
            loop {
                let mut metti = |l: Lavoro| {
                    if l.finestra.is_some() {
                        nitida = Some(l);
                    } else {
                        intera = Some(l);
                    }
                };
                while let Ok(l) = rx.try_recv() {
                    metti(l);
                }
                let Some(lavoro) = nitida.take().or_else(|| intera.take()) else {
                    match rx.recv() {
                        Ok(l) if l.finestra.is_some() => nitida = Some(l),
                        Ok(l) => intera = Some(l),
                        Err(_) => return,
                    }
                    continue;
                };
                let inizio = Instant::now();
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
                    finestra: lavoro.finestra,
                    ridotta: lavoro.ridotta,
                    numero: lavoro.numero,
                    ordine: lavoro.ordine,
                    lontana: false,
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
            // Test hook: KROMA_SCHEDA gives the card another name, for what Settings offer.
            let nome = std::env::var("KROMA_SCHEDA").unwrap_or_else(|_| info.name.clone());
            kroma_motore::acceleratore::grafica(&nome);
            let inizio = Instant::now();
            if let Some(cartella) = crate::registro::cartella() {
                kroma_gpu::programmi::apri(&device, &cartella.join("gpu"));
                kroma_motore::gpu::set_window_cache(kroma_gpu::programmi::di(&device));
            }
            match kroma_motore::gpu::adopt_window_device(device, queue, info.clone()) {
                Ok(()) => avviso!(
                    "kroma: developing on {} ({:?}), ready in {:.0} ms",
                    info.name,
                    info.backend,
                    inizio.elapsed().as_secs_f64() * 1000.0
                ),
                Err(e) => avviso!("not developing on the window's GPU: {e}"),
            }
            if let Err(e) = kroma_gpu::programmi::salva() {
                avviso!("cannot keep the GPU programs: {e}");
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
        s.vettori = None;
        s.intera = None;
        s.ultima = None;
    });
}

/// A photo was opened: it becomes the one shown, with its saved edits (`modifiche`) or from
/// `iniziali`, its neutral settings.
pub fn apri(foto: Foto, iniziali: DevelopSettings, modifiche: crate::modifiche::Modifiche) {
    STATO.with_borrow_mut(|s| {
        s.generazione += 1;
        s.attesa = true;
        s.foto = Some(Arc::new(foto));
        s.cache = Arc::new(StageCache::default());
        s.impostazioni = modifiche.cronologia.attuale().clone();
        s.vista = None;
        s.parte = None;
        s.nitida_hdr = None;
        s.piena = None;
        s.caricando_piena = false;
        s.cache_piena = Arc::new(StageCache::default());
        s.ridecodifica = false;
        s.lente = crate::lente::Lente::default();
        s.modifiche = Some(modifiche);
        s.iniziali = iniziali;
        s.prova = None;
        s.inviato = None;
        s.inviata_nitida = None;
    });
}

/// The photo shown is gone from the disk: none is open.
pub fn chiudi(app: &MainWindow) {
    STATO.with_borrow_mut(|s| {
        s.generazione += 1;
        s.foto = None;
        s.modifiche = None;
        s.vista = None;
        s.parte = None;
        s.nitida_hdr = None;
        s.piena = None;
        s.prova = None;
        s.inviato = None;
        s.inviata_nitida = None;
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
                && !foto.da_pulire(impostazioni))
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
                        s.inviata_nitida = None;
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

/// A full-size preview slower than this is halved while a control is dragged. On a phone's dense
/// screen the difference is hard to see, a dropped frame is not.
const MS_FLUIDO: f64 = if cfg!(target_os = "android") {
    9.0
} else {
    20.0
};

/// A sharp picture that takes longer than this waits until the view rests: it would hold up the
/// frames the photo is moving in.
const MS_IN_MOTO: f64 = 7.0;

/// The photo's zone keeps its size for this long before a preview is made for it.
const FERMA: Duration = Duration::from_millis(90);

/// How much is developed around the part in view, on each side.
const MARGINE: f64 = 0.12;

/// Changes closer than this are one drag: they render at half size.
const TRASCINAMENTO: Duration = Duration::from_millis(250);

/// The photo itself changed under the same settings: the next preview is made anew.
pub fn rifai() {
    STATO.with_borrow_mut(|s| {
        s.inviato = None;
        s.inviata_nitida = None;
        s.lente.rifai();
    });
}

/// Asks the worker for what is missing on the screen: a preview of the whole photo under
/// `impostazioni` fitting `w × h`, and when zoomed the sharp picture of the part in view.
/// Returns how long until the caller must draw again: a reduced preview is on its way (a control
/// is being dragged) and the full one must follow, or the view is still moving.
pub fn richiedi(impostazioni: &DevelopSettings, w: u32, h: u32) -> Option<Duration> {
    STATO.with_borrow_mut(|s| {
        let adesso = Instant::now();
        let base = s.inviato.as_ref();
        let nitida = s.inviata_nitida.as_ref().filter(|_| s.vista.is_some());
        let ultime = nitida.map(|n| &n.0).or(base.map(|b| &b.0));
        let cambiate = ultime.is_none_or(|u| u != impostazioni);
        // A control is being dragged.
        let di_fila = s
            .ultima_modifica
            .is_some_and(|t| adesso - t < TRASCINAMENTO);
        if cambiate {
            s.ultima_modifica = Some(adesso);
        }
        if s.vista.is_none() {
            return richiedi_intera(s, impostazioni, (w, h), cambiate && di_fila, s.sopra);
        }
        let attesa = richiedi_nitida(s, impostazioni, cambiate, di_fila);
        // The whole photo, seen while moving, follows the edits when they pause.
        if s.inviato.as_ref().is_some_and(|(u, ..)| u == impostazioni) {
            return attesa;
        }
        if s.inviato.is_some() && (cambiate || di_fila) {
            return Some(attesa.map_or(TRASCINAMENTO, |a| a.min(TRASCINAMENTO)));
        }
        let sopra = Sopra {
            velo: None,
            ..s.sopra
        };
        richiedi_intera(s, impostazioni, (w, h), false, sopra);
        attesa
    })
}

/// The whole photo, at half size while a control is dragged (`veloce`) when the GPU is slow.
fn richiedi_intera(
    s: &mut Stato,
    impostazioni: &DevelopSettings,
    (w, h): (u32, u32),
    veloce: bool,
    sopra: Sopra,
) -> Option<Duration> {
    let foto = s.foto.clone()?;
    if s.zona.is_none_or(|(z, _)| z != (w, h)) {
        s.zona = Some(((w, h), Instant::now()));
    }
    let ridotta = veloce && s.ms_pieno > MS_FLUIDO;
    // A quarter of the pixels while dragging: four times the updates.
    let (w, h) = if ridotta { (w / 2, h / 2) } else { (w, h) };
    let (w, h) = (w.max(64), h.max(64));
    if let Some((ultime, uw, uh, uv)) = &s.inviato
        && ultime == impostazioni
        && *uv == sopra
    {
        // A pixel or two is not worth a render.
        let simile = |a: u32, b: u32| a.abs_diff(b) <= 2;
        if simile(w, *uw) && simile(h, *uh) {
            return None;
        }
        // A panel sliding or a window being resized: the picture there is stretches, and one of
        // the right size follows when it stops.
        let ferma = s.zona.map_or(FERMA, |(_, da)| da.elapsed());
        if ferma < FERMA {
            return Some(FERMA - ferma);
        }
    }
    s.inviato = Some((impostazioni.clone(), w, h, sopra));
    let cache = s.cache.clone();
    manda(
        s,
        Lavoro {
            foto,
            impostazioni: impostazioni.clone(),
            w,
            h,
            cache,
            generazione: s.generazione,
            finestra: None,
            ridotta,
            sopra,
            numero: 0,
            ordine: 0,
        },
    );
    ridotta.then_some(TRASCINAMENTO)
}

/// The part in view at the size it is shown, and a little around it so that a short move stays
/// sharp. Not while the view moves, unless the GPU makes one between two frames: the whole
/// photo's preview is under the fingers meanwhile.
fn richiedi_nitida(
    s: &mut Stato,
    impostazioni: &DevelopSettings,
    cambiate: bool,
    di_fila: bool,
) -> Option<Duration> {
    let (vista, parte) = (s.vista?, s.parte?);
    let foto = s.piena.clone().or_else(|| s.foto.clone())?;
    let piena = s.piena.is_some();
    let (pw, ph) = kroma_motore::dimensioni_piene(&foto, impostazioni);
    let intero = (
        (pw * vista.scala).round().max(1.0) as u32,
        (ph * vista.scala).round().max(1.0) as u32,
    );
    let sta = |margine: f64| {
        let lato = |da: f64, quanto: f64, intero: u32| {
            let t = f64::from(intero);
            let m = quanto * t * margine;
            // (a hair less, so that a whole number is not rounded up to the next)
            let a = (da * t - m + 1e-3).floor().clamp(0.0, t - 1.0);
            let b = ((da + quanto) * t + m - 1e-3).ceil().clamp(a + 1.0, t);
            (a as u32, (b - a) as u32)
        };
        let (x, w) = lato(parte.0, parte.2, intero.0);
        let (y, h) = lato(parte.1, parte.3, intero.1);
        (x, y, w, h)
    };
    if let Some((ultime, (ui, uf), up, us)) = &s.inviata_nitida
        && ultime == impostazioni
        && *ui == intero
        && *up == piena
        && *us == s.sopra
    {
        let v = sta(0.0);
        if v.0 >= uf.0 && v.1 >= uf.1 && v.0 + v.2 <= uf.0 + uf.2 && v.1 + v.3 <= uf.1 + uf.3 {
            return None;
        }
    }
    if !cambiate && let Some(attesa) = crate::zoom::in_moto() {
        let stessa = s
            .inviata_nitida
            .as_ref()
            .is_some_and(|(_, (ui, _), ..)| *ui == intero);
        if !stessa || s.chieste != s.giunte || s.ms_nitida > MS_IN_MOTO {
            return Some(attesa);
        }
    }
    let f = sta(if cambiate && di_fila { 0.0 } else { MARGINE });
    s.inviata_nitida = Some((impostazioni.clone(), (intero, f), piena, s.sopra));
    s.chieste += 1;
    let cache = if piena { &s.cache_piena } else { &s.cache }.clone();
    manda(
        s,
        Lavoro {
            foto,
            impostazioni: impostazioni.clone(),
            w: f.2,
            h: f.3,
            cache,
            generazione: s.generazione,
            finestra: Some((intero, f)),
            ridotta: false,
            sopra: s.sopra,
            numero: s.chieste,
            ordine: 0,
        },
    );
    None
}

fn manda(s: &mut Stato, mut l: Lavoro) {
    static ORDINE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    l.ordine = ORDINE.fetch_add(1, Ordering::Relaxed);
    s.ordine[usize::from(l.finestra.is_some())] = l.ordine;
    // The photo is on another device: here there is a small one, for the fingers, and the
    // picture that stays is made there.
    if !l.ridotta && crate::lontano::sviluppa_lui(&l.foto.percorso, &l.impostazioni) {
        chiedi_lontano(&l);
    }
    if let Some(tx) = &s.lavori {
        let _ = tx.send(l);
    }
}

/// Asks the computer the photo is on for the picture `l`.
fn chiedi_lontano(l: &Lavoro) {
    let (generazione, finestra, numero, ordine) = (l.generazione, l.finestra, l.numero, l.ordine);
    crate::lontano::sviluppa(crate::lontano::Chiesta {
        foto: l.foto.percorso.clone(),
        impostazioni: l.impostazioni.clone(),
        misura: (l.w, l.h),
        finestra,
        sopra: l.sopra,
        hdr: HDR.load(Ordering::Relaxed)
            && !VEDI_SDR.load(Ordering::Relaxed)
            && l.impostazioni.hdr.enabled
            && l.sopra.prova.is_none(),
        lente: false,
        poi: Box::new(move |mut immagine, hdr, ms| {
            let istogramma = kroma_motore::trasmetti::istogramma(&immagine, hdr.as_ref());
            kroma_motore::schermo::adatta(&mut immagine);
            let arrivo = Arrivo {
                r: Risultato::Pixel {
                    immagine,
                    istogramma,
                },
                hdr: hdr.map(|(w, h, rgb)| PerSchermo::F16 {
                    w,
                    h,
                    dati: in_f16(&rgb),
                }),
                ms,
                generazione,
                finestra,
                ridotta: false,
                numero,
                ordine,
                lontana: true,
            };
            crate::dispositivi::sulla_finestra(move |app| consegna(&app, arrivo));
        }),
    });
}

/// The halo the user chose. Neutral (2) needs no halo: keep the last one ready.
fn scelta_halo(app: &MainWindow) -> (HaloMode, f32, bool) {
    let mode = match app.get_modo_alone() {
        1 => HaloMode::Dominant,
        _ => HaloMode::Blurred,
    };
    (
        mode,
        app.get_intensita_alone(),
        app.global::<crate::ui::Tema>().get_chiaro(),
    )
}

/// Seconds the halo of a photo takes to become the next one's.
const SFUMA: f32 = 0.45;

/// Re-runs the halo when the user changed its mode or intensity.
pub fn aggiorna_halo(app: &MainWindow) {
    let scelta = scelta_halo(app);
    STATO.with_borrow_mut(|s| {
        // Another photo's halo comes in over the one before.
        let prima = s.halo_da.map(|da| {
            let t = (da.elapsed().as_secs_f32() / SFUMA).min(1.0);
            // Slows down towards the end.
            (1.0 - t).powi(3)
        });
        if let Some(p) = prima {
            if let Some(h) = &mut s.halo {
                h.sfuma(p);
            }
            if p <= 0.0 {
                s.halo_da = None;
            }
            app.window().request_redraw();
        } else if s.scelta_halo == Some(scelta) {
            return;
        }
        s.scelta_halo = Some(scelta);
        if let (Some(halo), Some((device, queue))) = (&s.halo, &s.gpu) {
            halo.run(device, queue, scelta.0, scelta.1, scelta.2);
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
        finestra,
        ridotta,
        numero,
        ordine,
        lontana,
    } = arrivo;
    let zoom = finestra.is_some();
    STATO.with_borrow_mut(|s| {
        if generazione != s.generazione {
            return;
        }
        let quale = usize::from(zoom);
        if lontana {
            // Changed since: the next one is on its way.
            if ordine != s.ordine[quale] {
                return;
            }
            s.da_lontano[quale] = ordine;
        } else if ordine <= s.da_lontano[quale] {
            // The better one is there already.
            s.giunte = s.giunte.max(numero);
            return;
        }
        s.sviluppi += 1;
        if !lontana {
            s.ms_ultimo = ms;
        }
        // Fractions of the photo the picture holds.
        let parte = finestra.map_or((0.0, 0.0, 1.0, 1.0), |((iw, ih), (x, y, w, h))| {
            let (iw, ih) = (f64::from(iw), f64::from(ih));
            (
                f64::from(x) / iw,
                f64::from(y) / ih,
                f64::from(w) / iw,
                f64::from(h) / ih,
            )
        });
        if zoom {
            s.giunte = numero;
            if !lontana {
                s.ms_nitida = ms;
            }
            if s.vista.is_none() {
                // The zoom ended meanwhile.
                return;
            }
        }
        if !ridotta && !zoom && !lontana {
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
        // What lies over the photo comes with the picture in view.
        let in_vista = zoom || s.vista.is_none();
        if in_vista {
            mostra_velo(app, s, &r);
            s.parte_ultima = Some(parte);
            app.set_parte_veli(in_slint(parte));
        }
        let (immagine, texture) = in_immagine(s.gpu.as_ref(), r);
        if let Some(img) = immagine {
            if zoom {
                s.posa(Posto::Nitida, texture.as_ref());
                app.set_nitida(img);
                app.set_parte_nitida(in_slint(parte));
            } else {
                s.posa(Posto::Foto, texture.as_ref());
                // The effects group draws the vignette over it.
                app.global::<Pannello>().set_anteprima(img.clone());
                app.set_preview(img);
                if std::mem::take(&mut s.attesa) {
                    app.set_volo_pronto(true);
                }
            }
        }
        let (Some(texture), Some((device, queue))) = (texture, s.gpu.clone()) else {
            return;
        };
        // The HDR window draws the photo itself: its HDR picture when edited in HDR, else this.
        if HDR.load(Ordering::Relaxed) {
            let srgb = hdr.is_none();
            let t = match hdr {
                Some(PerSchermo::Texture(t)) => t,
                Some(PerSchermo::F16 { w, h, dati }) => carica_f16(&device, &queue, w, h, &dati),
                None => texture.clone(),
            };
            if zoom {
                s.nitida_hdr = Some((t, srgb));
            } else {
                s.foto_hdr_srgb = srgb;
                s.foto_hdr = Some(t);
            }
        }
        if zoom {
            s.ultima = Some(texture);
            mostra_tagli(app, s);
            mostra_polvere(app, s);
            return;
        }
        s.intera = Some(texture.clone());
        mostra_vettori(app, s);
        let altra = s.halo_di != s.generazione;
        s.halo_di = s.generazione;
        if altra {
            s.halo_da = Some(Instant::now());
        }
        let riusata = s
            .halo
            .as_mut()
            .is_some_and(|h| h.cambia_sorgente(&device, &texture));
        if riusata
            && altra
            && let Some(h) = &mut s.halo
        {
            h.da_ora(&device, &queue);
        }
        if !riusata {
            let mut halo = match &s.halo {
                Some(h) => h.per(&device, &texture),
                None => HaloPipeline::new(&device, &texture),
            };
            match slint::Image::try_from(halo.output().clone()) {
                Ok(img) => {
                    crate::trattenute::posa(&queue, Posto::Alone, Some(halo.output()));
                    app.set_alone_immagine(img);
                }
                Err(e) => avviso!("halo import failed: {e:?}"),
            }
            if s.halo_da.is_some() {
                halo.sfuma(1.0);
            }
            s.halo = Some(halo);
        }
        let scelta = scelta_halo(app);
        s.scelta_halo = Some(scelta);
        if let Some(halo) = &s.halo {
            halo.run(&device, &queue, scelta.0, scelta.1, scelta.2);
        }
        if in_vista {
            s.ultima = Some(texture);
            mostra_tagli(app, s);
            mostra_polvere(app, s);
        }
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

fn in_slint((x, y, w, h): Parte) -> crate::ui::ParteFoto {
    crate::ui::ParteFoto {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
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
    let intera = f64::from(texture.width()) / s.parte_ultima.map_or(1.0, |p| p.2);
    let lungo = crate::tela::lungo_mostrato(s, intera) as f32;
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

/// Draws the vectorscope of the whole photo, when it is in view.
fn mostra_vettori(app: &MainWindow, s: &mut Stato) {
    let g = app.global::<crate::ui::Vettori>();
    if !g.get_attivi() {
        return;
    }
    let (Some(texture), Some((device, queue))) = (s.intera.clone(), s.gpu.clone()) else {
        return;
    };
    let pass = s
        .vettori
        .get_or_insert_with(|| VettoriPipeline::new(&device));
    let scala = if g.get_vicino() { 2.0 } else { 1.0 };
    let chiaro = app.global::<crate::ui::Tema>().get_chiaro();
    let disegno = pass.run(&device, &queue, &texture, scala, chiaro);
    match slint::Image::try_from(disegno.clone()) {
        Ok(img) => {
            crate::trattenute::posa(&queue, Posto::Vettori, Some(&disegno));
            g.set_immagine(img);
        }
        Err(e) => avviso!("vectorscope import failed: {e:?}"),
    }
}

/// The vectorscope was shown, or looked at from nearer or farther.
pub fn vettori_cambiati(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_vettori(app, s));
}

/// The dust view was turned on or off, or its threshold moved.
pub fn polvere_cambiata(app: &MainWindow) {
    STATO.with_borrow_mut(|s| mostra_polvere(app, s));
}

impl Stato {
    /// The part of the developed photo that is shown: x, y, width and height as fractions.
    pub fn parte_mostrata(&self) -> Parte {
        self.parte.unwrap_or((0.0, 0.0, 1.0, 1.0))
    }

    /// The zoom ended: its sharp picture goes.
    pub fn senza_nitida(&mut self) {
        self.nitida_hdr = None;
        self.inviata_nitida = None;
        self.posa(Posto::Nitida, None);
        // What lies over the photo is the part's: the whole photo brings its own again.
        if self.parte_ultima.is_some_and(|p| p != (0.0, 0.0, 1.0, 1.0)) {
            self.inviato = None;
        }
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
    /// The window of the photo it holds, when zoomed.
    finestra: Option<kroma_motore::Finestra>,
    numero: u64,
    /// Rendered at half size, while a control is dragged.
    ridotta: bool,
    ordine: u64,
    /// Made by the computer the photo is on.
    lontana: bool,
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
pub fn carica_texture(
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
