//! The photo alone, large, in a window of its own: on the second monitor when there is one. It
//! follows the photo being developed, and in the library the one selected.
//!
//! In Slint's own window path it is a second Slint window; in the HDR one it is drawn by `hdr.rs`.

use crate::sviluppo::{HDR, STATO};
use crate::ui::{MainWindow, Secondo as Globale, SecondoSchermo};
use slint::ComponentHandle;
use slint::wgpu_30::wgpu;
use slint::winit_030::{WinitWindowAccessor, winit};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use winit::window::{Fullscreen, Window};

/// The longest side a photo of the library is shown at.
const LATO: u32 = 2560;

thread_local! {
    static FINESTRA: RefCell<Option<SecondoSchermo>> = const { RefCell::new(None) };
    static APERTA: Cell<bool> = const { Cell::new(false) };
    /// The window's size, in pixels: the photo is developed at least that large.
    static MISURA: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    /// The library's photo shown there, and the one being made.
    static SCELTA: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static FOTO: RefCell<Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>> = const { RefCell::new(None) };
    static TEXTURE: RefCell<Option<wgpu::Texture>> = const { RefCell::new(None) };
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Globale>();
    let weak = app.as_weak();
    g.on_commuta(move || {
        let Some(app) = weak.upgrade() else { return };
        let si = !APERTA.get();
        apri(&app, si);
    });
    // The app ends with its main window.
    app.window().on_close_requested(|| {
        FINESTRA.with_borrow_mut(|f| {
            if let Some(f) = f.take() {
                let _ = f.hide();
            }
        });
        slint::CloseRequestResponse::HideWindow
    });
}

/// Whether the window is asked for.
pub fn aperta() -> bool {
    APERTA.get()
}

/// Opens the window, or closes it.
pub fn apri(app: &MainWindow, si: bool) {
    if APERTA.replace(si) == si {
        return;
    }
    app.global::<Globale>().set_aperto(si);
    SCELTA.set(None);
    if !si {
        MISURA.set((0, 0));
        FOTO.set(None);
        TEXTURE.set(None);
        if let Some(f) = FINESTRA.take() {
            let _ = f.hide();
        }
        app.window().request_redraw();
        return;
    }
    // The HDR window's loop sees `aperta` and opens its own.
    if !HDR.load(Ordering::Relaxed) {
        match finestra(app) {
            Ok(f) => FINESTRA.set(Some(f)),
            Err(e) => {
                avviso!("cannot open the second window: {e}");
                APERTA.set(false);
                app.global::<Globale>().set_aperto(false);
            }
        }
    }
    app.window().request_redraw();
}

fn finestra(app: &MainWindow) -> Result<SecondoSchermo, slint::PlatformError> {
    let f = SecondoSchermo::new()?;
    f.set_icona_finestra(app.get_icona_finestra());
    let weak = app.as_weak();
    f.on_chiudi(move || {
        if let Some(app) = weak.upgrade() {
            apri(&app, false);
        }
    });
    let weak = f.as_weak();
    f.on_piena(move || {
        if let Some(f) = weak.upgrade() {
            let w = f.window();
            w.set_fullscreen(!w.is_fullscreen());
        }
    });
    let weak = app.as_weak();
    f.window().on_close_requested(move || {
        if let Some(app) = weak.upgrade() {
            APERTA.set(false);
            app.global::<Globale>().set_aperto(false);
            MISURA.set((0, 0));
            app.window().request_redraw();
        }
        slint::CloseRequestResponse::HideWindow
    });
    f.show()?;
    // Where the main window is not, once both are really there.
    let (qui, li) = (app.as_weak(), f.as_weak());
    slint::Timer::single_shot(std::time::Duration::from_millis(120), move || {
        let (Some(app), Some(f)) = (qui.upgrade(), li.upgrade()) else {
            return;
        };
        let mio = app
            .window()
            .with_winit_window(Window::current_monitor)
            .flatten();
        f.window().with_winit_window(|w| altrove(w, mio.as_ref()));
    });
    Ok(f)
}

/// Puts `w` over the whole of a monitor other than `mio`, if there is one.
pub fn altrove(w: &Window, mio: Option<&winit::monitor::MonitorHandle>) {
    let altro = w.available_monitors().find(|m| Some(m) != mio);
    if let Some(m) = altro
        && mio.is_some()
    {
        w.set_fullscreen(Some(Fullscreen::Borderless(Some(m))));
    }
}

/// The window is this large, in pixels.
pub fn misura(w: u32, h: u32) {
    MISURA.set((w, h));
}

/// The size to develop at, for a photo that has `(w, h)` in the main window.
pub fn almeno((w, h): (u32, u32)) -> (u32, u32) {
    let (a, b) = MISURA.get();
    (w.max(a), h.max(b))
}

/// Before each frame of the main window: the other one shows what it should.
pub fn segui(app: &MainWindow) {
    if !APERTA.get() {
        return;
    }
    let scelta = app
        .get_in_libreria()
        .then(crate::libreria::attiva)
        .flatten();
    if SCELTA.with_borrow(|s| *s != scelta) {
        SCELTA.set(scelta.clone());
        if let Some(p) = scelta {
            prepara(app, p);
        } else {
            FOTO.set(None);
            TEXTURE.set(None);
        }
    }
    FINESTRA.with_borrow(|f| {
        let Some(f) = f else { return };
        let s = f.window().size();
        misura(s.width, s.height);
        if app.get_in_libreria() {
            if let Some(b) = FOTO.take() {
                f.set_foto(slint::Image::from_rgba8(b));
            }
        } else {
            f.set_foto(app.get_preview());
        }
    });
}

fn prepara(app: &MainWindow, p: PathBuf) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let img = crate::presentazione::fai(&p, LATO);
        let _ = weak.upgrade_in_event_loop(move |app| {
            if SCELTA.with_borrow(|s| s.as_deref() != Some(p.as_path())) {
                return;
            }
            let Some(img) = img else { return };
            if HDR.load(Ordering::Relaxed) {
                TEXTURE.set(carica(&img));
            } else {
                FOTO.set(Some(img));
            }
            app.window().request_redraw();
        });
    });
}

fn carica(img: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Option<wgpu::Texture> {
    STATO.with_borrow(|s| {
        let (d, q) = s.gpu()?;
        Some(crate::sviluppo::carica_texture(
            d,
            q,
            img.as_bytes(),
            img.width(),
            img.height(),
        ))
    })
}

/// What the HDR path's window shows: the picture, and whether it is an ordinary one.
pub fn da_mostrare(app: &MainWindow) -> Option<(wgpu::Texture, bool)> {
    if app.get_in_libreria() {
        return TEXTURE.with_borrow(|t| Some((t.clone()?, true)));
    }
    STATO.with_borrow(|s| Some((s.foto_hdr.clone()?, s.foto_hdr_srgb)))
}
