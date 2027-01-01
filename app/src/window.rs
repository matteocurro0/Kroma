//! Window glue: settings, language, opening photos, and the render loop hooks.
//!
//! A photo opens from the command line or (desktop) the Open button: LightCraft's engine reads
//! it on a worker thread, and [`crate::sviluppo`] develops it on the window's GPU.

use crate::i18n;
use crate::settings::{self, Settings};
use crate::sviluppo::{self, STATO};
use crate::ui::{Aptica, ErroreApertura, MainWindow, Tema, Vettori};
use kroma_motore::{ErroreCarica, Foto};
use slint::{ComponentHandle, Model};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Long edge of the source a photo is developed from. Zoom beyond it comes with the library.
pub(crate) fn lato_sorgente() -> usize {
    if cfg!(target_os = "android") {
        2400
    } else {
        3600
    }
}

/// Reads and develops `path` on the calling (worker) thread, then hands the photo to the UI
/// thread, or shows why it failed.
pub(crate) fn carica(path: PathBuf, weak: slint::Weak<MainWindow>) {
    // Opened one after another, only the last one asked for is shown, however long each takes.
    static GIRO: AtomicU64 = AtomicU64::new(0);
    let giro = GIRO.fetch_add(1, Ordering::Relaxed) + 1;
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
    // The photo's saved edits, read here too (off the UI thread).
    let file = kroma_motore::segni::leggi(&path);
    let impostazioni = match &file {
        Ok(Some(f)) => f.impostazioni.clone(),
        _ => Default::default(),
    };
    let pronta = crate::in_anticipo::prendi(&path, &impostazioni);
    let esito = pronta.map_or_else(
        || kroma_motore::carica_per(&path, lato_sorgente(), &impostazioni),
        Ok,
    );
    if let Ok(f) = &esito {
        crate::in_anticipo::tieni(f, &impostazioni);
    }
    avviso!(
        "kroma: {} {} in {:.0} ms",
        path.display(),
        if esito.is_ok() { "opened" } else { "failed" },
        inizio.elapsed().as_secs_f64() * 1000.0
    );
    // Its file is on a computer that did not answer.
    let lontana = esito.is_err() && crate::lontano::al_volo(&path);
    let _ = slint::invoke_from_event_loop(move || {
        let Some(app) = weak.upgrade() else { return };
        if GIRO.load(Ordering::Relaxed) != giro {
            return;
        }
        app.set_apertura_in_corso(false);
        match esito {
            Ok(foto) => mostra(&app, foto, file),
            Err(e) => {
                let tipo = match &e {
                    _ if lontana => ErroreApertura::Lontana,
                    ErroreCarica::NonImmagine => ErroreApertura::NonRaw,
                    ErroreCarica::Lettura(_) => ErroreApertura::Lettura,
                    _ => ErroreApertura::Danneggiato,
                };
                avviso!("cannot open {nome}: {e}");
                app.set_errore_dettaglio(e.to_string().into());
                app.set_errore(tipo);
                app.set_volo_attivo(false);
            }
        }
    });
}

/// Whether folders are picked inside the app: Android has no picker a native app can call.
pub fn sceglitore_interno() -> bool {
    cfg!(target_os = "android") || std::env::var("KROMA_SCELTA").is_ok_and(|v| v == "2")
}

/// Asks the system for a folder; `poi` gets it on the UI thread.
#[cfg(not(target_os = "android"))]
pub fn scegli_cartella_sistema(
    titolo: &str,
    poi: impl FnOnce(std::path::PathBuf) + Send + 'static,
) {
    let titolo = titolo.to_owned();
    std::thread::spawn(move || {
        if let Some(c) = rfd::FileDialog::new().set_title(&titolo).pick_folder() {
            let _ = slint::invoke_from_event_loop(move || poi(c));
        }
    });
}

/// Makes `foto` the photo shown, with its saved edits when `file` holds them.
fn mostra(
    app: &MainWindow,
    foto: Foto,
    file: Result<Option<kroma_motore::sidecar::Sidecar>, kroma_motore::sidecar::ErroreSidecar>,
) {
    // The photo being left keeps its last change.
    crate::modifiche::registra(app, true);
    app.set_titolo_foto(crate::pannello::titolo(&foto));
    app.set_nome_foto(foto.nome.clone().into());
    let g = app.global::<crate::ui::Pannello>();
    g.set_obiettivo(foto.obiettivo().into());
    g.set_contagocce(0);
    g.set_lente_pronta(false);
    app.global::<crate::ui::Dispositivi>().set_vista(0);
    crate::zoom::azzera(app);
    app.set_ritaglio_attivo(false);
    crate::tela::chiudi(app);
    app.set_prima_dopo(false);
    let iniziali = foto.impostazioni_iniziali();
    let modifiche = match file {
        Ok(f) => crate::modifiche::Modifiche::nuove(&foto.percorso, f, &iniziali),
        Err(e) => {
            // Damaged or from a newer Kroma: edit from scratch, but never overwrite it.
            avviso!("{}: {e}", foto.nome);
            app.set_errore_dettaglio(e.to_string().into());
            app.set_errore(ErroreApertura::Salvataggio);
            let mut m = crate::modifiche::Modifiche::nuove(&foto.percorso, None, &iniziali);
            m.sola_lettura = true;
            m
        }
    };
    sviluppo::apri(foto, iniziali, modifiche);
    crate::modifiche::aggiorna_pulsanti(app);
    crate::libreria::mostra_valutazione(app);
    crate::gruppi::nuova_foto(app);
    crate::cancella::nuova_foto(app);
    crate::pannello::ricostruisci(app);
    crate::profili::aggiorna(app);
    crate::storia::mostra(app);
    crate::conflitti::aperta(app);
    crate::curva::disegna(app);
    crate::ritaglio::aggiorna(app);
    app.window().request_redraw();
}

/// Every extension the engine reads (the file dialog's filter, the library's listing).
pub(crate) const ESTENSIONI: &[&str] = &[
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
    let comune = || {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::from_build_config().with_env(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        })
    };
    // Android draws with Skia, which submits behind wgpu's back (see `kroma_gpu::coda`).
    #[cfg(target_os = "android")]
    let instance = kroma_gpu::istanza_ordinata().unwrap_or_else(comune);
    #[cfg(not(target_os = "android"))]
    let instance = comune();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }));
    let adapter = match adapter {
        Ok(a)
            if a.get_info().device_type != wgpu::DeviceType::Cpu
                || cfg!(target_os = "android")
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
            avviso!("cannot create the GPU device ({e}); letting Slint choose");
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
    crate::registro::avvia(config_dir.as_deref());
    // The HDR display path owns the window itself (Slint's own surfaces are 8-bit).
    #[cfg(not(target_os = "android"))]
    if crate::hdr::richiesto(config_dir.as_deref()) {
        return crate::hdr::esegui(config_dir);
    }
    // Force a wgpu-backed renderer on a device we create (see `configurazione_gpu`); on
    // Android this must run after `slint::android::init`.
    slint::BackendSelector::new()
        .require_wgpu_30(configurazione_gpu())
        .select()?;

    // Wayland/X11 app id: matches the .desktop file, so the dock shows Kroma's icon.
    #[cfg(target_os = "linux")]
    if let Err(e) = slint::set_xdg_app_id("io.github.matteocurro0.kroma") {
        avviso!("cannot set the app id: {e}");
    }

    let app = MainWindow::new()?;
    let _tenuta = prepara(&app, config_dir)?;
    let esito = app.run();
    // The last change is saved before the process ends.
    crate::modifiche::salva_ora();
    kroma_motore::acceleratore::saluta();
    esito
}

/// What must live as long as the window: its timers, and when it started.
pub(crate) struct Tenuta {
    _timer: Vec<slint::Timer>,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub avvio: Instant,
}

/// Wires the window: settings, language, library, panels, callbacks and timers. Both window
/// paths call it on a window that exists, before it runs.
pub(crate) fn prepara(
    app: &MainWindow,
    config_dir: Option<std::path::PathBuf>,
) -> Result<Tenuta, slint::PlatformError> {
    match window_icon() {
        Some(icon) => app.set_icona_finestra(icon),
        None => avviso!("window icon could not be decoded"),
    }
    // Test hooks: KROMA_WINDOW=WxH sets the window size, KROMA_STRESS=1 starts the stress test.
    if let Some((w, h)) = std::env::var("KROMA_WINDOW").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    }) {
        app.window().set_size(slint::LogicalSize::new(w, h));
    }
    // Test hook: KROMA_SAFE_AREA=top,bottom,left,right,keyboard simulates a phone's insets.
    if let Ok(v) = std::env::var("KROMA_SAFE_AREA") {
        let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
        app.set_prova_alto(at(0));
        app.set_prova_basso(at(1));
        app.set_prova_sinistra(at(2));
        app.set_prova_destra(at(3));
        app.set_prova_tastiera(at(4));
    }
    if std::env::var("KROMA_STRESS").is_ok_and(|v| v == "1") {
        app.set_stress(true);
    }

    app.set_version(kroma_motore::novita::questa().into());
    if let Some(p) = crate::registro::percorso() {
        app.set_registro(p.display().to_string().into());
    }
    obiettivi(app, config_dir.as_deref());
    crate::pulito::avvia(app, config_dir.as_deref());
    app.on_apri_registro(|| {
        #[cfg(not(target_os = "android"))]
        if let Some(p) = crate::registro::percorso() {
            apri_con_il_sistema(&p);
        }
        #[cfg(target_os = "android")]
        crate::caduta::condividi();
    });
    kroma_motore::intelligenti::diario(crate::registro::annota);
    crate::caduta::controlla(app, config_dir.as_deref());
    let names: Vec<slint::SharedString> =
        i18n::LANGUAGES.iter().map(|(_, n)| (*n).into()).collect();
    app.set_languages(std::rc::Rc::new(slint::VecModel::from(names)).into());
    // Saved preferences: language, background around the photo, diagnostics.
    let saved = Settings::load(config_dir.as_deref());
    crate::acceleratori::avvia(app, config_dir.as_deref(), &saved.neural);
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
    let vettori = app.global::<Vettori>();
    vettori.set_attivi(saved.vectorscope);
    vettori.set_vicino(saved.vectorscope_zoom);
    let weak = app.as_weak();
    vettori.on_cambiati(move || {
        if let Some(app) = weak.upgrade() {
            crate::sviluppo::vettori_cambiati(&app);
            app.invoke_impostazioni_cambiate();
        }
    });
    app.global::<crate::ui::Macchie>()
        .set_a_mano(saved.erase_by_hand);
    app.set_aptica_attiva(saved.haptics);
    app.set_schermo_hdr(saved.hdr_display);
    app.set_scrive_xmp(saved.write_xmp);
    app.set_abbina(saved.pair_raw_jpeg);
    app.set_avanza(saved.auto_advance);
    app.set_provino(saved.filmstrip);
    crate::libreria::ABBINA.store(saved.pair_raw_jpeg, std::sync::atomic::Ordering::Relaxed);
    crate::modifiche::XMP.store(saved.write_xmp, std::sync::atomic::Ordering::Relaxed);
    app.set_misura_miniature(saved.thumbnail_size.clamp(120.0, 400.0));
    let tema = app.global::<Tema>();
    tema.set_android(cfg!(target_os = "android") || std::env::var_os("KROMA_ANDROID").is_some());
    tema.set_movimento_ridotto(saved.reduce_motion);
    tema.set_scelta_tema(saved.theme.clamp(0, 2));
    tema.set_menu_sfocati(!saved.solid_menus);
    app.on_tema_cambiato(|_chiaro| {
        #[cfg(target_os = "android")]
        crate::barre(_chiaro);
    });
    app.invoke_tema_cambiato(app.global::<Tema>().get_chiaro());
    crate::scorciatoie::avvia(app, &saved.shortcuts);
    crate::disposizione::avvia(app, &saved.panel_order, &saved.panel_hidden);
    app.set_benvenuto(!saved.welcomed);
    crate::novita::avvia(
        app,
        saved.check_updates,
        saved.updates_asked,
        &saved.update_seen,
    );
    if saved.welcomed {
        app.global::<crate::ui::Novita>().invoke_chiedi(false);
    }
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
            vectorscope: app.global::<Vettori>().get_attivi(),
            vectorscope_zoom: app.global::<Vettori>().get_vicino(),
            reduce_motion: app.global::<Tema>().get_movimento_ridotto(),
            haptics: app.get_aptica_attiva(),
            hdr_display: app.get_schermo_hdr(),
            thumbnail_size: app.get_misura_miniature(),
            write_xmp: app.get_scrive_xmp(),
            pair_raw_jpeg: app.get_abbina(),
            auto_advance: app.get_avanza(),
            filmstrip: app.get_provino(),
            theme: app.global::<Tema>().get_scelta_tema(),
            solid_menus: !app.global::<Tema>().get_menu_sfocati(),
            shortcuts: crate::scorciatoie::mie(),
            panel_order: crate::disposizione::da_salvare().0,
            panel_hidden: crate::disposizione::da_salvare().1,
            check_updates: app.global::<crate::ui::Novita>().get_cerca(),
            updates_asked: crate::novita::chiesto(),
            update_seen: app.global::<crate::ui::Novita>().get_vista().into(),
            monitor_profile: crate::schermo::salvato(),
            neural: app.global::<crate::ui::Reti>().get_scelta().into(),
            erase_by_hand: app.global::<crate::ui::Macchie>().get_a_mano(),
            welcomed: !app.get_benvenuto(),
        };
        crate::modifiche::XMP.store(s.write_xmp, std::sync::atomic::Ordering::Relaxed);
        if crate::libreria::ABBINA.swap(s.pair_raw_jpeg, std::sync::atomic::Ordering::Relaxed)
            != s.pair_raw_jpeg
        {
            crate::libreria::rileggi(&app, None);
        }
        if let Err(e) = s.save(dir) {
            avviso!("cannot save settings in {}: {e}", dir.display());
        }
    });
    debug_assert_eq!(app.get_languages().row_count(), i18n::LANGUAGES.len());
    let avvio = Instant::now();
    let fotogrammi = Rc::new(std::cell::Cell::new(0u32));
    sviluppo::avvia(app);
    macro_rules! curva {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    curva!(
        on_azzera_sezione,
        |app, i| if let Ok(i) = usize::try_from(i) {
            crate::pannello::azzera_sezione(&app, i);
        }
    );
    crate::pannello::avvia(app);
    crate::lente::avvia(app);
    crate::tela::avvia(app);
    crate::macchie::avvia(app);
    crate::cancella::avvia(app, config_dir.as_deref());
    if let Some(c) = config_dir.as_deref() {
        kroma_motore::cielo::cartella(c.join("cieli"));
        kroma_motore::livelli::cartella(c.join("livelli"));
    }
    crate::maschere::avvia(app);
    crate::profili::carica(config_dir.as_deref());
    crate::selezione::avvia(app);
    crate::gestione::avvia(app);
    crate::pile::avvia(app);
    crate::pannello::ricostruisci(app);
    crate::sorveglia::avvia(app);
    crate::confronto::avvia(app);
    crate::presentazione::avvia(app);
    crate::stile::avvia(app);
    crate::mio_stile::avvia(app, config_dir.clone());
    crate::stampa::avvia(app);
    crate::schermo::avvia(app, config_dir.as_deref(), &saved.monitor_profile);
    #[cfg(not(target_os = "android"))]
    crate::secondo::avvia(app);
    crate::ritaglio::avvia(app);
    crate::raccolte::avvia(app, config_dir.as_deref());
    crate::assistita::avvia(app);
    crate::importazione::avvia(app);
    crate::prova::avvia(app, config_dir.as_deref());
    crate::dispositivi::avvia(app, config_dir.clone());
    crate::libreria::avvia(app, config_dir.clone());
    crate::esportazione::avvia(app, config_dir.clone());
    crate::preset_sviluppo::avvia(app, config_dir.clone());
    crate::storia::avvia(app);
    crate::archivio::avvia(app);
    crate::mappa::avvia(app);
    crate::volti::avvia(app, config_dir.clone());
    curva!(on_applica_preset, |app, i| crate::preset_sviluppo::applica(
        &app, i
    ));
    curva!(on_prova_preset, |app, i| crate::preset_sviluppo::prova(
        &app, i
    ));
    curva!(on_elimina_preset, |app, i| crate::preset_sviluppo::elimina(
        &app, i
    ));
    curva!(on_salva_preset_sviluppo, |app, n| {
        crate::preset_sviluppo::salva(&app, &n)
    });
    curva!(on_copia_impostazioni, |app| crate::preset_sviluppo::copia(
        &app
    ));
    curva!(on_incolla_impostazioni, |app| {
        crate::preset_sviluppo::incolla(&app)
    });
    curva!(on_prima_dopo_cambiato, |app| app.window().request_redraw());
    curva!(on_pizzico_fine, |app| crate::zoom::pizzico_fine(&app));
    curva!(on_zoom_prendi, |app| crate::zoom::prendi(&app));
    curva!(on_zoom_rilascia, |app| crate::zoom::rilascia(&app));
    curva!(on_zoom_tasto, |app, p| crate::zoom::tasto(&app, p));
    curva!(on_pizzico_inizio, |app, x, y| crate::zoom::pizzico_inizio(
        &app, x, y
    ));
    curva!(on_pizzico, |app, k, x, y| crate::zoom::pizzico(
        &app, k, x, y
    ));
    curva!(on_seleziona_miniatura, |app, i, modo| {
        crate::libreria::seleziona(
            &app,
            usize::try_from(i).unwrap_or(usize::MAX),
            match modo {
                1 => crate::libreria::Modo::Aggiungi,
                2 => crate::libreria::Modo::Fino,
                _ => crate::libreria::Modo::Sola,
            },
        );
    });
    curva!(on_muovi_selezione, |app, p, estendi| {
        crate::libreria::muovi_selezione(&app, p, estendi);
    });
    curva!(
        on_apri_selezionata,
        |app| crate::libreria::apri_selezionata(&app)
    );
    curva!(on_segna_stelle, |app, n| crate::libreria::segna(
        &app,
        crate::libreria::Segno::Stelle(u8::try_from(n).unwrap_or(0))
    ));
    curva!(on_segna_bandiera, |app, b| crate::libreria::segna(
        &app,
        crate::libreria::Segno::Bandiera(match b {
            1 => kroma_motore::sidecar::Bandiera::Scelta,
            -1 => kroma_motore::sidecar::Bandiera::Scartata,
            _ => kroma_motore::sidecar::Bandiera::Nessuna,
        })
    ));
    curva!(on_segna_etichetta, |app, e| crate::libreria::segna(
        &app,
        crate::libreria::Segno::Etichetta(e.to_string())
    ));
    curva!(on_filtro_stelle_cambiato, |app, n| crate::libreria::filtra(
        &app,
        |f| f.stelle = u8::try_from(n).unwrap_or(0)
    ));
    curva!(on_filtro_scelte_cambiato, |app, v| crate::libreria::filtra(
        &app,
        |f| f.scelte = v
    ));
    curva!(on_filtro_nascondi_cambiato, |app, v| {
        crate::libreria::filtra(&app, |f| f.nascondi_scartate = v)
    });
    curva!(on_filtro_modificate_cambiato, |app, v| {
        crate::libreria::filtra(&app, |f| f.modificate = v)
    });
    curva!(on_filtro_etichetta_cambiata, |app, e| {
        crate::libreria::filtra(&app, |f| f.etichetta = e.to_string())
    });
    curva!(on_ordina, |app, i| crate::libreria::ordina(&app, i));
    curva!(on_sottocartelle_cambiate, |app, v| {
        crate::libreria::sottocartelle(&app, v)
    });
    curva!(on_esporta_apri, |app| if app.get_in_libreria() {
        crate::esportazione::apri_cartella(&app, app.get_esp_solo_scelte())
    } else {
        crate::esportazione::apri_aperta(&app)
    });
    curva!(on_esp_preset_scelto, |app, i| crate::esportazione::preset(
        &app, i
    ));
    curva!(on_esp_salva_preset, |app, n| {
        crate::esportazione::salva_preset(&app, &n)
    });
    curva!(on_esp_scegli_cartella, |app| {
        crate::esportazione::scegli_cartella(&app)
    });
    curva!(on_esp_solo_scelte_cambiato, |app, v| {
        crate::esportazione::solo_scelte(&app, v)
    });
    curva!(on_esp_avvia, |app| crate::esportazione::avvia_coda(&app));
    curva!(on_esp_ferma, |_app| crate::esportazione::ferma());
    app.on_esp_condividi(crate::esportazione::condividi);
    curva!(on_esp_mostra_cartella, |app| {
        crate::esportazione::mostra_cartella(&app)
    });
    curva!(on_ritaglio_commuta, |app, a| crate::ritaglio::commuta(
        &app, a
    ));
    curva!(on_ritaglio_premi, |app, k, x, y| crate::ritaglio::premi(
        &app, k, x, y
    ));
    curva!(on_ritaglio_muovi, |app, x, y| crate::ritaglio::muovi(
        &app, x, y
    ));
    curva!(on_ritaglio_rilascia, |_app| crate::ritaglio::rilascia());
    curva!(on_ritaglio_intera, |app| crate::ritaglio::intera(&app));
    curva!(on_ritaglio_aspetto, |app, i| crate::ritaglio::aspetto(
        &app, i
    ));
    curva!(on_ritaglio_scambia, |app| crate::ritaglio::scambia(&app));
    curva!(on_ritaglio_angolo, |app, a| crate::ritaglio::angolo(
        &app, a
    ));
    curva!(on_ritaglio_angolo_scritto, |app, t| {
        if let Some(a) = crate::pannello::numero(&t) {
            crate::ritaglio::angolo(&app, a.clamp(-45.0, 45.0) as f32);
        }
    });
    curva!(on_ritaglio_auto, |app| crate::ritaglio::auto(&app));
    curva!(on_ritaglio_ruota, |app, c| crate::ritaglio::ruota(&app, c));
    curva!(on_ritaglio_rifletti, |app| crate::ritaglio::rifletti(&app));
    curva!(on_ritaglio_azzera, |app| crate::ritaglio::azzera(&app));
    curva!(on_zoom_commuta, |app, x, y| crate::zoom::commuta(
        &app, x, y
    ));
    curva!(on_zoom_rotella, |app, p, x, y| crate::zoom::rotella(
        &app, p, x, y
    ));
    curva!(on_zoom_trascina, |app, dx, dy| crate::zoom::trascina(
        &app, dx, dy
    ));
    curva!(on_griglia_scorsa, |_app, da, a| crate::libreria::visibili(
        usize::try_from(da).unwrap_or(0),
        usize::try_from(a).unwrap_or(0)
    ));
    curva!(on_scegli_cartella, |app, i| crate::libreria::scegli(
        &app,
        usize::try_from(i).unwrap_or(0)
    ));
    curva!(on_rimuovi_cartella, |app, i| crate::libreria::rimuovi(
        &app,
        usize::try_from(i).unwrap_or(0)
    ));
    curva!(on_apri_miniatura, |app, i| crate::libreria::apri(
        &app,
        usize::try_from(i).unwrap_or(0)
    ));
    curva!(on_torna_libreria, |app| crate::libreria::torna(&app));
    curva!(on_foto_vicina, |app, p| crate::libreria::vicina(&app, p));
    curva!(on_scelta_entra, |app, i| crate::scelta_cartella::entra(
        &app,
        usize::try_from(i).unwrap_or(0)
    ));
    curva!(on_scelta_su, |app| crate::scelta_cartella::su(&app));
    curva!(on_scelta_usa, |app| crate::scelta_cartella::usa(&app));
    curva!(on_chiedi_accesso, |_app| {
        std::thread::spawn(kroma_android::chiedi_accesso);
    });
    // Back from the system settings: the access page notices the permission.
    let timer_accesso = slint::Timer::default();
    let weak = app.as_weak();
    timer_accesso.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(800),
        move || {
            if let Some(app) = weak.upgrade() {
                crate::scelta_cartella::controlla(&app);
            }
        },
    );
    #[cfg(target_os = "android")]
    curva!(on_aggiungi_cartella, |app| crate::scelta_cartella::apri(
        &app
    ));
    // Test hook: KROMA_SCELTA=1 opens the in-app folder picker (Android's) on desktop.
    if std::env::var("KROMA_SCELTA").is_ok_and(|v| v == "1") {
        crate::scelta_cartella::apri(app);
    }
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        app.on_aggiungi_cartella(move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                if let Some(cartella) = rfd::FileDialog::new().pick_folder() {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(app) = weak.upgrade() {
                            crate::libreria::aggiungi(&app, cartella);
                        }
                    });
                }
            });
        });
    }
    let weak = app.as_weak();
    app.on_annulla(move || {
        if let Some(app) = weak.upgrade() {
            crate::modifiche::passo(&app, true);
        }
    });
    let weak = app.as_weak();
    app.on_ripristina(move || {
        if let Some(app) = weak.upgrade() {
            crate::modifiche::passo(&app, false);
        }
    });
    // Records finished gestures as undo steps and saves them, a moment after the last change.
    let timer_modifiche = slint::Timer::default();
    let weak = app.as_weak();
    timer_modifiche.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(200),
        move || {
            if let Some(app) = weak.upgrade() {
                crate::modifiche::registra(&app, false);
            }
        },
    );
    let weak = app.as_weak();
    app.on_tagli_cambiati(move || {
        if let Some(app) = weak.upgrade() {
            sviluppo::tagli_cambiati(&app);
        }
    });
    let weak = app.as_weak();
    app.on_azzera_tutto(move || {
        let Some(app) = weak.upgrade() else { return };
        crate::modifiche::registra(&app, true);
        let cambiato = STATO.with_borrow_mut(|s| {
            let cambiato = s.impostazioni != s.iniziali;
            s.impostazioni = s.iniziali.clone();
            cambiato
        });
        crate::curva::disegna(&app);
        if cambiato {
            crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
            crate::modifiche::segna_con("@azzera");
            crate::modifiche::registra(&app, true);
        }
        crate::pannello::aggiorna(&app);
        crate::ritaglio::aggiorna(&app);
        crate::tela::aggiorna(&app);
        app.window().request_redraw();
    });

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
    // A photo named on the command line (`kroma photo.cr2`, or "Open with") opens in the
    // develop view; a folder is added to the library.
    if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) {
        if path.is_dir() {
            crate::libreria::aggiungi(app, path);
        } else {
            app.set_in_libreria(false);
            let weak = app.as_weak();
            std::thread::spawn(move || carica(path, weak));
        }
    }

    let weak = app.as_weak();
    let conta = fotogrammi.clone();
    app.window()
        .set_rendering_notifier(move |rendering_state, api| {
            let Some(app) = weak.upgrade() else { return };
            let slint::GraphicsAPI::WGPU30 { device, queue, .. } = api else {
                avviso!("renderer is not wgpu 30 ({api:?}); no preview");
                return;
            };
            match rendering_state {
                slint::RenderingState::RenderingSetup => {
                    sviluppo::dispositivo_pronto(device, queue);
                    #[cfg(target_os = "android")]
                    crate::finestra_pronta();
                }
                slint::RenderingState::BeforeRendering => prima_del_disegno(&app, avvio),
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
            // Hidden counters must not change: every change redraws the window.
            if !app.get_mostra_prestazioni() {
                // Test hook: KROMA_CONTA_FOTOGRAMMI=1 reports the frames drawn (0 when idle).
                if std::env::var_os("KROMA_CONTA_FOTOGRAMMI").is_some() {
                    avviso!(
                        "kroma: {} frames in {:.1} s",
                        fotogrammi.get(),
                        da.elapsed().as_secs_f32()
                    );
                }
                fotogrammi.set(0);
                da = Instant::now();
                STATO.with_borrow_mut(|s| s.sviluppi = 0);
                return;
            }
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

    #[allow(unused_mut)]
    let mut timer = vec![timer_accesso, timer_modifiche, stats_timer];
    #[cfg(target_os = "android")]
    timer.push(_prova_aptica);
    Ok(Tenuta {
        _timer: timer,
        avvio,
    })
}

/// Before each frame: asks for a new preview when the settings or the photo's zone changed,
/// and keeps the halo up to date. Both window paths (Slint's, and the HDR one) call it.
pub(crate) fn prima_del_disegno(app: &MainWindow, avvio: Instant) {
    crate::zoom::passo(app);
    #[cfg(not(target_os = "android"))]
    crate::secondo::segui(app);
    // Ask for a preview whenever the dials or the photo's zone changed.
    let richiesta = STATO.with_borrow(|s| {
        s.foto.as_ref().map(|_| {
            // While cropping, the whole straightened frame is shown under the box.
            let mut impostazioni = if let Some(prova) = &s.prova {
                // A preset under the pointer, not applied yet.
                prova.clone()
            } else if app.get_prima_dopo() {
                // Before: the photo as it was opened, before any edit.
                s.iniziali.clone()
            } else if app.get_ritaglio_attivo() {
                kroma_motore::ritaglio::per_strumento(&s.impostazioni)
            } else {
                s.impostazioni.clone()
            };
            if app.get_stress() {
                // Change every frame so each frame really re-develops.
                let t = avvio.elapsed().as_secs_f64();
                impostazioni.light.exposure += (t * 2.0).sin() * 1.5;
            }
            impostazioni
        })
    });
    if let Some(mut impostazioni) = richiesta {
        crate::gruppi::in_attesa(app, &mut impostazioni);
        if !app.get_ritaglio_attivo() && !app.get_in_libreria() {
            crate::lente::richiedi(app, &impostazioni);
        }
        let scala = app.window().scale_factor();
        let w = (app.get_zona_larghezza() * scala).round() as u32;
        let h = (app.get_zona_altezza() * scala).round() as u32;
        #[cfg(not(target_os = "android"))]
        let (w, h) = crate::secondo::almeno((w, h));
        sviluppo::ridecodifica(app, &impostazioni);
        if let Some(fra) = sviluppo::richiedi(&impostazioni, w, h) {
            let weak = app.as_weak();
            slint::Timer::single_shot(fra, move || {
                if let Some(app) = weak.upgrade() {
                    app.window().request_redraw();
                }
            });
        }
    }
    sviluppo::aggiorna_halo(app);
}

/// Opens a file with the program the system associates with it.
#[cfg(not(target_os = "android"))]
pub fn apri_con_il_sistema(p: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let esito = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(target_os = "macos")]
    let esito = std::process::Command::new("open").arg(p).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let esito = std::process::Command::new("xdg-open").arg(p).spawn();
    if let Err(e) = esito {
        avviso!("cannot open {}: {e}", p.display());
    }
}

/// Lens profiles: use the downloaded database, and download it when asked (Settings).
fn obiettivi(app: &MainWindow, config: Option<&std::path::Path>) {
    use kroma_motore::obiettivi::{self, Scaricamento, Stato};
    obiettivi::avvia(config);
    app.set_obiettivi_mb(i32::try_from(obiettivi::megabyte()).unwrap_or(i32::MAX));
    let Some(config) = config.map(std::path::Path::to_path_buf) else {
        return;
    };
    app.set_obiettivi_stato(if obiettivi::installati(&config) { 2 } else { 0 });
    let weak = app.as_weak();
    app.on_scarica_obiettivi(move || {
        let Some(app) = weak.upgrade() else { return };
        let lavoro = match Scaricamento::avvia(&config) {
            Ok(l) => l,
            Err(e) => {
                avviso!("lens profiles: {e}");
                app.set_obiettivi_stato(3);
                return;
            }
        };
        app.set_obiettivi_avanzamento(0.0);
        app.set_obiettivi_stato(1);
        let timer = std::rc::Rc::new(slint::Timer::default());
        let (t, w) = (std::rc::Rc::downgrade(&timer), weak.clone());
        // The timer keeps itself (and the download) alive until the download ends.
        let tenuta = std::cell::RefCell::new(Some((timer.clone(), lavoro)));
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                let Some(app) = w.upgrade() else { return };
                let stato = tenuta.borrow().as_ref().map(|(_, l)| l.stato());
                match stato {
                    Some(Stato::InCorso(fatti, tot)) => {
                        if tot > 0 {
                            app.set_obiettivi_avanzamento(fatti as f32 / tot as f32);
                        }
                        return;
                    }
                    Some(Stato::Fatto) => {
                        app.set_obiettivi_stato(2);
                        // The open photo looks its lens up again.
                        let aperta = crate::sviluppo::STATO
                            .with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
                        if let Some(p) = aperta {
                            let w = w.clone();
                            let _ = std::thread::Builder::new()
                                .name("kroma-carica".into())
                                .spawn(move || carica(p, w));
                        }
                    }
                    Some(Stato::Errore(e)) => {
                        avviso!("lens profiles: {e}");
                        app.set_obiettivi_stato(3);
                    }
                    None => {}
                }
                if let Some(t) = t.upgrade() {
                    t.stop();
                }
                tenuta.borrow_mut().take();
            },
        );
    });
}
