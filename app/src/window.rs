//! Window glue: settings, language, opening photos, and the render loop hooks.
//!
//! A photo opens from the command line or (desktop) the Open button: LightCraft's engine reads
//! it on a worker thread, and [`crate::sviluppo`] develops it on the window's GPU.

use crate::i18n;
use crate::settings::{self, Settings};
use crate::sviluppo::{self, STATO};
use crate::ui::{Aptica, ErroreApertura, MainWindow, Tema};
use kroma_motore::{DevelopSettings, ErroreCarica, Foto};
use slint::{ComponentHandle, Model};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Long edge of the source a photo is developed from. Zoom beyond it comes with the library.
fn lato_sorgente() -> usize {
    if cfg!(target_os = "android") {
        2400
    } else {
        3600
    }
}

/// Reads and develops `path` on the calling (worker) thread, then hands the photo to the UI
/// thread, or shows why it failed.
fn carica(path: PathBuf, weak: slint::Weak<MainWindow>) {
    let nome = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let (w, n) = (weak.clone(), nome.clone());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = w.upgrade() {
            app.set_errore(ErroreApertura::Nessuno);
            app.set_file_in_apertura(n.into());
            app.set_apertura_in_corso(true);
        }
    });
    let inizio = Instant::now();
    let esito = kroma_motore::carica(&path, lato_sorgente());
    eprintln!(
        "kroma: {} {} in {:.0} ms",
        path.display(),
        if esito.is_ok() { "opened" } else { "failed" },
        inizio.elapsed().as_secs_f64() * 1000.0
    );
    let _ = slint::invoke_from_event_loop(move || {
        let Some(app) = weak.upgrade() else { return };
        app.set_apertura_in_corso(false);
        match esito {
            Ok(foto) => mostra(&app, foto),
            Err(e) => {
                let tipo = match &e {
                    ErroreCarica::NonImmagine => ErroreApertura::NonRaw,
                    ErroreCarica::Lettura(_) => ErroreApertura::Lettura,
                    _ => ErroreApertura::Danneggiato,
                };
                eprintln!("kroma: cannot open {nome}: {e}");
                app.set_errore_dettaglio(e.to_string().into());
                app.set_errore(tipo);
            }
        }
    });
}

/// Makes `foto` the photo shown, from its initial settings.
fn mostra(app: &MainWindow, foto: Foto) {
    let fotocamera = foto.fotocamera();
    let titolo = if fotocamera.is_empty() {
        foto.nome.clone()
    } else {
        format!("{} · {fotocamera}", foto.nome)
    };
    let iniziali = foto.impostazioni_iniziali();
    // A new photo starts from its own rendering (saved edits come with the sidecars).
    app.set_exposure(0.0);
    app.set_temperature(0.0);
    app.set_tint(0.0);
    app.set_contrast(0.0);
    app.set_highlights(0.0);
    app.set_shadows(0.0);
    app.set_saturation(0.0);
    app.set_titolo_foto(titolo.into());
    sviluppo::apri(foto, iniziali);
    app.window().request_redraw();
}

/// Every extension the engine reads, for the file dialog's filter.
#[cfg(not(target_os = "android"))]
const ESTENSIONI: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "rwl",
    "raw", "pef", "srw", "mrw", "x3f", "3fr", "fff", "erf", "mef", "kdc", "dcr", "dcs", "iiq",
    "mos", "jpg", "jpeg", "png", "tif", "tiff", "heic", "heif", "avif", "jxl", "webp",
];

/// The window and taskbar icon, decoded from the embedded PNG.
fn window_icon() -> Option<slint::Image> {
    let bytes: &[u8] = include_bytes!("../icons/kroma-256.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &buf,
        info.width,
        info.height,
    );
    Some(slint::Image::from_rgba8(pixels))
}

/// The develop settings the dials describe, on top of the photo's initial settings.
/// (Provisional mapping of the seven dials; the full panel is built from LightCraft's controls.)
fn impostazioni_da_ui(
    app: &MainWindow,
    foto: &Foto,
    iniziali: &DevelopSettings,
    t: f32,
) -> DevelopSettings {
    let mut s = iniziali.clone();
    let mut esposizione = f64::from(app.get_exposure());
    if app.get_stress() {
        // Change every frame so each frame really re-develops.
        esposizione += f64::from((t * 2.0).sin()) * 1.5;
    }
    let set = |s: &mut DevelopSettings, id: &str, v: f64| {
        kroma_motore::imposta(s, &foto.info, id, v);
    };
    set(&mut s, "light.exposure", esposizione);
    set(
        &mut s,
        "light.contrast",
        f64::from(app.get_contrast()) * 100.0,
    );
    set(
        &mut s,
        "light.highlights",
        f64::from(app.get_highlights()) * 100.0,
    );
    set(
        &mut s,
        "light.shadows",
        f64::from(app.get_shadows()) * 100.0,
    );
    set(
        &mut s,
        "color.saturation",
        f64::from(app.get_saturation()) * 100.0,
    );
    let (temp, tint) = (f64::from(app.get_temperature()), f64::from(app.get_tint()));
    if temp != 0.0 || tint != 0.0 {
        // ±1 on the dial: ±80 mired around the white balance as shot (warmer to the right).
        let mired = 1e6 / foto.info.as_shot_temp.max(1000.0) - temp * 80.0;
        set(&mut s, "wb.temp", 1e6 / mired.max(20.0));
        set(&mut s, "wb.tint", foto.info.as_shot_tint + tint * 100.0);
    }
    s
}

/// Slint's renderer on a device we create with the adapter's full limits, so LightCraft's
/// kernels (10+ storage buffers, large buffers) run on the same device the UI draws with.
/// Falls back to Slint's own choice when no adapter answers.
fn configurazione_gpu() -> slint::wgpu_30::WGPUConfiguration {
    use slint::wgpu_30::{WGPUConfiguration, WGPUSettings, wgpu};
    let automatica = || {
        let mut settings = WGPUSettings::default();
        settings.device_required_limits = wgpu::Limits::default();
        WGPUConfiguration::Automatic(settings)
    };
    let backends = wgpu::Backends::from_env().unwrap_or(if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::VULKAN | wgpu::Backends::GL
    });
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options: wgpu::BackendOptions::from_env_or_default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }));
    let adapter = match adapter {
        Ok(a)
            if a.get_info().device_type != wgpu::DeviceType::Cpu
                || std::env::var_os("SLINT_WGPU_CPU").is_some() =>
        {
            a
        }
        _ => return automatica(),
    };
    let descrittore = wgpu::DeviceDescriptor {
        label: Some("kroma"),
        required_features: adapter.features() - wgpu::Features::all_experimental_mask(),
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        trace: wgpu::Trace::default(),
    };
    match pollster::block_on(adapter.request_device(&descrittore)) {
        Ok((device, queue)) => WGPUConfiguration::Manual {
            instance,
            adapter,
            device,
            queue,
        },
        Err(e) => {
            eprintln!("kroma: cannot create the GPU device ({e}); letting Slint choose");
            automatica()
        }
    }
}

/// Opens the main window with the desktop config folder and runs until it closes.
pub fn run() -> Result<(), slint::PlatformError> {
    run_with_config(settings::desktop_config_dir())
}

/// Opens the main window, keeping settings in `config_dir`, and runs until it closes.
pub fn run_with_config(config_dir: Option<std::path::PathBuf>) -> Result<(), slint::PlatformError> {
    // Force a wgpu-backed renderer (femtovg on desktop, Skia on Android; on Android this
    // must run after `slint::android::init`). Slint's default device asks for downlevel
    // limits (no storage textures), which would make the compute kernel unusable:
    // ask for the WebGPU baseline instead.
    slint::BackendSelector::new()
        .require_wgpu_30(configurazione_gpu())
        .select()?;

    // Wayland/X11 app id: matches the .desktop file, so the dock shows Kroma's icon.
    #[cfg(target_os = "linux")]
    if let Err(e) = slint::set_xdg_app_id("io.github.matteocurro0.kroma") {
        eprintln!("kroma: cannot set the app id: {e}");
    }

    let app = MainWindow::new()?;
    match window_icon() {
        Some(icon) => app.set_icona_finestra(icon),
        None => eprintln!("kroma: window icon could not be decoded"),
    }
    // Test hooks: KROMA_WINDOW=WxH sets the window size, KROMA_STRESS=1 starts the stress test.
    if let Some((w, h)) = std::env::var("KROMA_WINDOW").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    }) {
        app.window().set_size(slint::LogicalSize::new(w, h));
    }
    // Test hook: KROMA_SAFE_AREA=top,bottom,left,right simulates a phone's insets.
    if let Ok(v) = std::env::var("KROMA_SAFE_AREA") {
        let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
        app.set_prova_alto(at(0));
        app.set_prova_basso(at(1));
        app.set_prova_sinistra(at(2));
        app.set_prova_destra(at(3));
    }
    if std::env::var("KROMA_STRESS").is_ok_and(|v| v == "1") {
        app.set_stress(true);
    }

    app.set_version(env!("CARGO_PKG_VERSION").into());
    let names: Vec<slint::SharedString> =
        i18n::LANGUAGES.iter().map(|(_, n)| (*n).into()).collect();
    app.set_languages(std::rc::Rc::new(slint::VecModel::from(names)).into());
    // Saved preferences: language, background around the photo, diagnostics.
    let saved = Settings::load(config_dir.as_deref());
    let lang = i18n::LANGUAGES
        .iter()
        .position(|(code, _)| *code == saved.language)
        .unwrap_or_else(i18n::initial_language);
    app.set_language_index(lang as i32);
    i18n::select(lang);
    app.global::<Tema>()
        .set_separatore(i18n::decimal_separator(lang).into());
    app.global::<Tema>().set_font_ui(i18n::ui_font(lang).into());
    app.set_modo_alone(saved.halo_mode.clamp(0, 2));
    app.set_intensita_alone(saved.halo_intensity.clamp(0.0, 1.0));
    app.set_mostra_prestazioni(saved.show_performance);
    app.set_aptica_attiva(saved.haptics);
    let tema = app.global::<Tema>();
    tema.set_android(cfg!(target_os = "android"));
    tema.set_movimento_ridotto(saved.reduce_motion);
    let weak = app.as_weak();
    app.global::<Aptica>().on_vibra(move |kind| {
        if weak.upgrade().is_some_and(|app| app.get_aptica_attiva()) {
            crate::aptica::vibra(kind);
        }
    });

    // The language is saved only once the user picks one; until then it follows the system.
    let chosen = Rc::new(std::cell::Cell::new(!saved.language.is_empty()));
    let weak = app.as_weak();
    let picked = chosen.clone();
    app.on_language_selected(move |index| {
        picked.set(true);
        let index = usize::try_from(index).unwrap_or(0);
        i18n::select(index);
        if let Some(app) = weak.upgrade() {
            app.global::<Tema>()
                .set_separatore(i18n::decimal_separator(index).into());
            app.global::<Tema>()
                .set_font_ui(i18n::ui_font(index).into());
        }
    });
    let weak = app.as_weak();
    let dir = config_dir.clone();
    app.on_impostazioni_cambiate(move || {
        let (Some(app), Some(dir)) = (weak.upgrade(), dir.as_deref()) else {
            return;
        };
        let index = usize::try_from(app.get_language_index()).unwrap_or(0);
        let s = Settings {
            language: if chosen.get() {
                i18n::LANGUAGES
                    .get(index)
                    .map(|(code, _)| (*code).to_string())
                    .unwrap_or_default()
            } else {
                String::new()
            },
            halo_mode: app.get_modo_alone(),
            halo_intensity: app.get_intensita_alone(),
            show_performance: app.get_mostra_prestazioni(),
            reduce_motion: app.global::<Tema>().get_movimento_ridotto(),
            haptics: app.get_aptica_attiva(),
        };
        if let Err(e) = s.save(dir) {
            eprintln!("kroma: cannot save settings in {}: {e}", dir.display());
        }
    });
    debug_assert_eq!(app.get_languages().row_count(), i18n::LANGUAGES.len());
    let avvio = Instant::now();
    let fotogrammi = Rc::new(std::cell::Cell::new(0u32));
    sviluppo::avvia(&app);

    // Open: the system dialog runs on its own thread so the window keeps drawing.
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        let in_dialogo = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        app.on_apri_file(move |titolo, filtro, tutti| {
            use std::sync::atomic::Ordering;
            if in_dialogo.swap(true, Ordering::SeqCst) {
                return;
            }
            let (weak, in_dialogo) = (weak.clone(), in_dialogo.clone());
            let (titolo, filtro, tutti) =
                (titolo.to_string(), filtro.to_string(), tutti.to_string());
            std::thread::spawn(move || {
                let scelta = rfd::FileDialog::new()
                    .set_title(titolo)
                    .add_filter(filtro, ESTENSIONI)
                    .add_filter(tutti, &["*"])
                    .pick_file();
                in_dialogo.store(false, Ordering::SeqCst);
                if let Some(path) = scelta {
                    carica(path, weak);
                }
            });
        });
    }
    // A photo named on the command line (`kroma photo.cr2`, or "Open with").
    if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) {
        let weak = app.as_weak();
        std::thread::spawn(move || carica(path, weak));
    }

    let weak = app.as_weak();
    let conta = fotogrammi.clone();
    app.window()
        .set_rendering_notifier(move |rendering_state, api| {
            let Some(app) = weak.upgrade() else { return };
            let slint::GraphicsAPI::WGPU30 { device, queue, .. } = api else {
                eprintln!("kroma: renderer is not wgpu 30 ({api:?}); no preview");
                return;
            };
            match rendering_state {
                slint::RenderingState::RenderingSetup => {
                    sviluppo::dispositivo_pronto(device, queue)
                }
                slint::RenderingState::BeforeRendering => {
                    // Ask for a preview whenever the dials or the photo's zone changed.
                    let richiesta = STATO.with_borrow(|s| {
                        s.foto.clone().map(|foto| {
                            impostazioni_da_ui(
                                &app,
                                &foto,
                                &s.iniziali,
                                avvio.elapsed().as_secs_f32(),
                            )
                        })
                    });
                    if let Some(impostazioni) = richiesta {
                        let scala = app.window().scale_factor();
                        let w = (app.get_zona_larghezza() * scala).round() as u32;
                        let h = (app.get_zona_altezza() * scala).round() as u32;
                        sviluppo::richiedi(&impostazioni, w, h);
                    }
                    sviluppo::aggiorna_halo(&app);
                }
                slint::RenderingState::AfterRendering => {
                    conta.set(conta.get() + 1);
                    if app.get_stress() {
                        app.window().request_redraw();
                    }
                }
                slint::RenderingState::RenderingTeardown => sviluppo::dispositivo_perso(),
                _ => {}
            }
        })
        .map_err(|e| slint::PlatformError::Other(format!("rendering notifier: {e:?}")))?;

    // Test hook (Android, `adb shell setprop debug.kroma.prova_aptica 1`): plays every
    // haptic kind hundreds of times from Slint's event loop, the same path as a tap, and
    // logs the outcome. Only adb can set debug.* properties; off on normal phones.
    #[cfg(target_os = "android")]
    let _prova_aptica = {
        let attiva = std::process::Command::new("getprop")
            .arg("debug.kroma.prova_aptica")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1");
        let timer = slint::Timer::default();
        if attiva {
            let weak = app.as_weak();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_secs(3),
                move || {
                    use crate::ui::TipoAptico as T;
                    let Some(app) = weak.upgrade() else { return };
                    let tipi = [
                        T::Tacca,
                        T::Scatto,
                        T::Tocco,
                        T::InterruttoreAcceso,
                        T::InterruttoreSpento,
                        T::Conferma,
                        T::Limite,
                    ];
                    log::info!("prova aptica: start");
                    for i in 0..700 {
                        app.global::<crate::ui::Aptica>()
                            .invoke_vibra(tipi[i % tipi.len()]);
                    }
                    log::info!(
                        "prova aptica: 700 calls done, still available: {}",
                        kroma_aptica::disponibile()
                    );
                },
            );
        }
        timer
    };

    // Refresh the on-screen counters twice a second.
    let stats_timer = slint::Timer::default();
    let weak = app.as_weak();
    let mut da = Instant::now();
    stats_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(500),
        move || {
            let Some(app) = weak.upgrade() else { return };
            let secs = da.elapsed().as_secs_f32();
            let fps = fotogrammi.get() as f32 / secs;
            let testo = STATO.with_borrow_mut(|s| {
                let dps = s.sviluppi as f32 / secs;
                s.sviluppi = 0;
                let (w, h) = s.dimensioni;
                let dove = if kroma_motore::gpu::on_window_device() {
                    "GPU"
                } else {
                    "CPU"
                };
                format!(
                    "{fps:.0} fps · {dps:.0} develop/s · {w}×{h} · {:.0} ms {dove}",
                    s.ms_ultimo
                )
            });
            app.set_stats(testo.into());
            fotogrammi.set(0);
            da = Instant::now();
        },
    );

    app.run()
}
