//! Window glue: runs the develop kernels on Slint's own wgpu device and shows the result
//! as an imported texture, so the preview never goes through the CPU.
//!
//! For now the preview shows the synthetic test scene; opening folders comes with the
//! RAW decoders.

use crate::i18n;
use crate::settings::{self, Settings};
use crate::ui::{Aptica, MainWindow, Tema};
use kroma_edit::{DevelopSettings, Param};
use kroma_gpu::{DevelopParams, DevelopPipeline, HaloMode, HaloPipeline};
use kroma_raw::LinearImage;
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

struct State {
    pipe: Option<DevelopPipeline>,
    halo: Option<HaloPipeline>,
    last: Option<DevelopParams>,
    last_halo: Option<(HaloMode, f32)>,
    frames: u32,
    develops: u32,
    since: Instant,
    started: Instant,
}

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

/// Preview resolution: `KROMA_PREVIEW=WxH` overrides the default.
fn preview_size() -> (u32, u32) {
    std::env::var("KROMA_PREVIEW")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or(if cfg!(target_os = "android") {
            (2400, 1600)
        } else {
            (3000, 2000)
        })
}

/// The UI's slider values as develop settings.
fn settings_from_ui(app: &MainWindow) -> DevelopSettings {
    let mut s = DevelopSettings::default();
    s.set(Param::Exposure, app.get_exposure());
    s.set(Param::Temperature, app.get_temperature());
    s.set(Param::Tint, app.get_tint());
    s.set(Param::Contrast, app.get_contrast());
    s.set(Param::Highlights, app.get_highlights());
    s.set(Param::Shadows, app.get_shadows());
    s.set(Param::Saturation, app.get_saturation());
    s
}

/// The halo the user chose. Neutral (2) needs no halo: keep the last one ready.
fn halo_choice(app: &MainWindow) -> (HaloMode, f32) {
    let mode = match app.get_modo_alone() {
        1 => HaloMode::Dominant,
        _ => HaloMode::Blurred,
    };
    (mode, app.get_intensita_alone())
}

fn read_params(app: &MainWindow, started: Instant) -> DevelopParams {
    let mut p = DevelopParams::from(&settings_from_ui(app));
    if app.get_stress() {
        // Change every frame so each frame really re-runs the develop pass.
        let t = started.elapsed().as_secs_f32();
        p.exposure_ev += (t * 2.0).sin() * 1.5;
        p.temperature = (t * 0.7).sin();
    }
    p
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
    {
        use slint::wgpu_30::{WGPUConfiguration, WGPUSettings, wgpu};
        let mut settings = WGPUSettings::default();
        settings.device_required_limits = wgpu::Limits::default();
        slint::BackendSelector::new()
            .require_wgpu_30(WGPUConfiguration::Automatic(settings))
            .select()?;
    }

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
    let now = Instant::now();
    let state = Rc::new(RefCell::new(State {
        pipe: None,
        halo: None,
        last: None,
        last_halo: None,
        frames: 0,
        develops: 0,
        since: now,
        started: now,
    }));

    let weak = app.as_weak();
    let st = state.clone();
    app.window()
        .set_rendering_notifier(move |rendering_state, api| {
            let Some(app) = weak.upgrade() else { return };
            let slint::GraphicsAPI::WGPU30 { device, queue, .. } = api else {
                eprintln!("kroma: renderer is not wgpu 30 ({api:?}); no preview");
                return;
            };
            let mut s = st.borrow_mut();
            match rendering_state {
                slint::RenderingState::RenderingSetup => {
                    let (w, h) = preview_size();
                    let image = LinearImage::synthetic(w, h);
                    let pipe = DevelopPipeline::new(device, queue, &image);
                    let p = read_params(&app, s.started);
                    pipe.run(device, queue, &p);
                    match slint::Image::try_from(pipe.output().clone()) {
                        Ok(img) => app.set_preview(img),
                        Err(e) => eprintln!("kroma: texture import failed: {e:?}"),
                    }
                    let halo = HaloPipeline::new(device, pipe.output());
                    let (mode, intensity) = halo_choice(&app);
                    halo.run(device, queue, mode, intensity);
                    match slint::Image::try_from(halo.output().clone()) {
                        Ok(img) => app.set_alone_immagine(img),
                        Err(e) => eprintln!("kroma: halo import failed: {e:?}"),
                    }
                    s.last = Some(p);
                    s.last_halo = Some((mode, intensity));
                    s.pipe = Some(pipe);
                    s.halo = Some(halo);
                }
                slint::RenderingState::BeforeRendering => {
                    let p = read_params(&app, s.started);
                    let choice = halo_choice(&app);
                    let developed = s.last != Some(p);
                    if developed {
                        if let Some(pipe) = &s.pipe {
                            pipe.run(device, queue, &p);
                        }
                        s.last = Some(p);
                        s.develops += 1;
                    }
                    // The halo follows the photo: recompute it once per edit, or when the
                    // user changes its mode or intensity. Never every frame for nothing.
                    if developed || s.last_halo != Some(choice) {
                        if let Some(halo) = &s.halo {
                            halo.run(device, queue, choice.0, choice.1);
                        }
                        s.last_halo = Some(choice);
                    }
                }
                slint::RenderingState::AfterRendering => {
                    s.frames += 1;
                    if app.get_stress() {
                        app.window().request_redraw();
                    }
                }
                slint::RenderingState::RenderingTeardown => {
                    s.halo = None;
                    s.pipe = None;
                }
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
    stats_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(500),
        move || {
            let Some(app) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            let secs = s.since.elapsed().as_secs_f32();
            let fps = s.frames as f32 / secs;
            let dps = s.develops as f32 / secs;
            let (w, h) = s.pipe.as_ref().map(|p| p.size()).unwrap_or((0, 0));
            app.set_stats(format!("{fps:.0} fps · {dps:.0} develop/s · preview {w}×{h}").into());
            s.frames = 0;
            s.develops = 0;
            s.since = Instant::now();
        },
    );

    app.run()
}
