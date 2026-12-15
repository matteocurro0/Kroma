//! Window glue: runs the develop kernel on Slint's own wgpu device and shows the result
//! as an imported texture, so the preview never goes through the CPU.

use crate::MainWindow;
use crate::pipeline::{DevelopParams, DevelopPipeline};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

struct State {
    pipe: Option<DevelopPipeline>,
    last: Option<DevelopParams>,
    frames: u32,
    develops: u32,
    since: Instant,
    started: Instant,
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

fn read_params(app: &MainWindow, started: Instant) -> DevelopParams {
    let mut p = DevelopParams {
        exposure_ev: app.get_exposure(),
        temperature: app.get_temperature(),
        tint: app.get_tint(),
        contrast: app.get_contrast(),
        highlights: app.get_highlights(),
        shadows: app.get_shadows(),
        saturation: app.get_saturation(),
        _pad: 0.0,
    };
    if app.get_stress() {
        // Change every frame so each frame really re-runs the develop pass.
        let t = started.elapsed().as_secs_f32();
        p.exposure_ev += (t * 2.0).sin() * 1.5;
        p.temperature = (t * 0.7).sin();
    }
    p
}

pub fn run() -> Result<(), slint::PlatformError> {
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

    let app = MainWindow::new()?;
    // Test hooks: KROMA_WINDOW=WxH sets the window size, KROMA_STRESS=1 starts the stress test.
    if let Some((w, h)) = std::env::var("KROMA_WINDOW").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    }) {
        app.window().set_size(slint::LogicalSize::new(w, h));
    }
    if std::env::var("KROMA_STRESS").is_ok_and(|v| v == "1") {
        app.set_stress(true);
    }
    let now = Instant::now();
    let state = Rc::new(RefCell::new(State {
        pipe: None,
        last: None,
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
                    let pipe = DevelopPipeline::new(device, queue, w, h);
                    let p = read_params(&app, s.started);
                    pipe.run(device, queue, &p);
                    match slint::Image::try_from(pipe.output().clone()) {
                        Ok(img) => app.set_preview(img),
                        Err(e) => eprintln!("kroma: texture import failed: {e:?}"),
                    }
                    s.last = Some(p);
                    s.pipe = Some(pipe);
                }
                slint::RenderingState::BeforeRendering => {
                    let p = read_params(&app, s.started);
                    if s.last != Some(p) {
                        if let Some(pipe) = &s.pipe {
                            pipe.run(device, queue, &p);
                        }
                        s.last = Some(p);
                        s.develops += 1;
                    }
                }
                slint::RenderingState::AfterRendering => {
                    s.frames += 1;
                    if app.get_stress() {
                        app.window().request_redraw();
                    }
                }
                slint::RenderingState::RenderingTeardown => {
                    s.pipe = None;
                }
                _ => {}
            }
        })
        .map_err(|e| slint::PlatformError::Other(format!("rendering notifier: {e:?}")))?;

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
