//! The colours of the monitor: photos go through its ICC profile. Which one: what the system
//! says of the monitor the window is on, none, or a file the user chose.
//!
//! Where the system itself converts (the HDR window, Windows with HDR or automatic colour
//! management, a Wayland compositor, Android) nothing is done here: it would be done twice.

use crate::sviluppo::{HDR, STATO};
use crate::ui::{MainWindow, Schermo as Globale, TipoAptico};
use kroma_motore::schermo::{self, Schermo};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// No profile, in the settings; an empty one is the system's.
const NESSUNO: &str = "-";

thread_local! {
    /// What the settings say: empty, [`NESSUNO`] or a file in [`CARTELLA`].
    static SCELTO: RefCell<String> = const { RefCell::new(String::new()) };
    static CARTELLA: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static GUARDIA: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// What the settings keep.
pub fn salvato() -> String {
    SCELTO.with_borrow(Clone::clone)
}

pub fn avvia(app: &MainWindow, config: Option<&Path>, scelto: &str) {
    CARTELLA.set(config.map(|c| c.join("schermo")));
    SCELTO.set(scelto.to_owned());
    let g = app.global::<Globale>();
    g.set_scelta(match scelto {
        "" => 0,
        NESSUNO => 1,
        _ => 2,
    });
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $corpo:expr) => {{
            let weak = app.as_weak();
            g.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $corpo;
                }
            });
        }};
    }
    collega!(on_cambiata, |app| cambiata(&app));
    collega!(on_guarda, |app| guarda_hdr(&app));
    guarda_hdr(app);
    collega!(on_scegli, |app, titolo| scegli(&app, &titolo));
    // The window's own monitor is known only once it is open, and the HDR window says it is one
    // after this.
    let weak = app.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(300), move || {
        if let Some(app) = weak.upgrade() {
            applica(&app);
        }
    });
}

/// Whether a screen can show HDR: asked again when one may have been plugged in. Where a Linux
/// driver does not say, it is offered: else a screen that can would have no way to it.
pub fn guarda_hdr(app: &MainWindow) {
    app.global::<crate::ui::Gruppi>()
        .set_puo_hdr(kroma_schermo::hdr().unwrap_or(cfg!(target_os = "linux")));
}

/// Reads the profile the settings ask for, and keeps an eye on the system's.
fn applica(app: &MainWindow) {
    let g = app.global::<Globale>();
    GUARDIA.set(None);
    if cfg!(target_os = "android") {
        return;
    }
    let hdr = HDR.load(Ordering::Relaxed);
    g.set_hdr(hdr);
    let scelto = salvato();
    if hdr || scelto == NESSUNO {
        usa(app, None);
    } else if scelto.is_empty() {
        #[cfg(any(target_os = "linux", windows))]
        {
            sistema::chiedi(app);
            let t = slint::Timer::default();
            let weak = app.as_weak();
            t.start(
                slint::TimerMode::Repeated,
                std::time::Duration::from_secs(3),
                move || {
                    if let Some(app) = weak.upgrade() {
                        sistema::chiedi(&app);
                    }
                },
            );
            GUARDIA.set(Some(t));
        }
    } else if let Some(p) = CARTELLA.with_borrow(|c| Some(c.as_ref()?.join(&scelto))) {
        match Schermo::apri(&p) {
            Ok(s) => usa(app, Some(s)),
            Err(e) => {
                avviso!("cannot use the monitor profile: {e}");
                g.set_errore(e.into());
                usa(app, None);
            }
        }
    }
}

/// Photos are for this screen from now on.
fn usa(app: &MainWindow, s: Option<Schermo>) {
    let s = s.map(Arc::new);
    let g = app.global::<Globale>();
    g.set_nome(s.as_ref().map(|s| s.nome().into()).unwrap_or_default());
    if schermo::ora() == s {
        return;
    }
    if let Some(s) = &s {
        avviso!(
            "kroma: photos shown through the monitor profile \"{}\"",
            s.nome()
        );
    }
    schermo::usa(s);
    STATO.with_borrow_mut(|s| s.sopra.schermo += 1);
    crate::sviluppo::rifai();
    crate::libreria::rileggi(app, None);
    app.window().request_redraw();
}

fn cambiata(app: &MainWindow) {
    let g = app.global::<Globale>();
    g.set_errore("".into());
    SCELTO.set(
        match g.get_scelta() {
            0 => "",
            _ => NESSUNO,
        }
        .to_owned(),
    );
    crate::aptica::vibra(TipoAptico::Tocco);
    applica(app);
    app.invoke_impostazioni_cambiate();
}

/// Asks for a profile file.
fn scegli(app: &MainWindow, titolo: &str) {
    #[cfg(not(target_os = "android"))]
    {
        let (weak, titolo) = (app.as_weak(), titolo.to_owned());
        std::thread::spawn(move || {
            let scelto = std::env::var_os("KROMA_PROFILO_MONITOR")
                .map(PathBuf::from)
                .or_else(|| {
                    rfd::FileDialog::new()
                        .set_title(&titolo)
                        .add_filter(titolo, &["icc", "icm", "ICC", "ICM"])
                        .pick_file()
                });
            let _ = weak.upgrade_in_event_loop(move |app| tieni(&app, scelto));
        });
    }
    #[cfg(target_os = "android")]
    let _ = (app, titolo);
}

/// Copies the file chosen beside the settings and uses it; without one, all stays as it was.
#[cfg(not(target_os = "android"))]
fn tieni(app: &MainWindow, scelto: Option<PathBuf>) {
    let g = app.global::<Globale>();
    let fatto = scelto.map(|p| {
        Schermo::apri(&p)?;
        let nome = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("?")?
            .to_owned();
        let d = CARTELLA.with_borrow(Clone::clone).ok_or("?")?;
        std::fs::create_dir_all(&d)
            .and_then(|()| std::fs::copy(&p, d.join(&nome)))
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(nome)
    });
    match fatto {
        Some(Ok(nome)) => {
            g.set_errore("".into());
            SCELTO.set(nome);
        }
        Some(Err(e)) => g.set_errore(e.into()),
        None => {}
    }
    g.set_scelta(SCELTO.with_borrow(|s| match s.as_str() {
        "" => 0,
        NESSUNO => 1,
        _ => 2,
    }));
    applica(app);
    app.invoke_impostazioni_cambiate();
}

/// What the system says of the monitor the window is on.
#[cfg(any(target_os = "linux", windows))]
mod sistema {
    use super::{Schermo, usa};
    use crate::ui::MainWindow;
    use slint::ComponentHandle;
    use slint::winit_030::WinitWindowAccessor;
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// Being asked now.
        static CHIEDE: Cell<bool> = const { Cell::new(false) };
        /// The bytes of the profile in use.
        static LETTO: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    }

    pub fn chiedi(app: &MainWindow) {
        if CHIEDE.get() {
            return;
        }
        let Some(dove) = app.window().with_winit_window(dove).flatten() else {
            return;
        };
        CHIEDE.set(true);
        let weak = app.as_weak();
        std::thread::spawn(move || {
            let icc = leggi(dove);
            let _ = weak.upgrade_in_event_loop(move |app| {
                CHIEDE.set(false);
                // Changed meanwhile: the answer is no longer wanted.
                if !super::salvato().is_empty() {
                    return;
                }
                if LETTO.with_borrow(|l| *l == icc)
                    && kroma_motore::schermo::ora().is_some() == icc.is_some()
                {
                    return;
                }
                let s = icc.as_deref().and_then(|b| {
                    Schermo::da_byte(b)
                        .inspect_err(|e| avviso!("cannot use the monitor's profile: {e}"))
                        .ok()
                });
                LETTO.set(icc);
                usa(&app, s);
            });
        });
    }

    #[cfg(windows)]
    fn dove(w: &winit::window::Window) -> Option<isize> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    #[cfg(windows)]
    fn leggi(hwnd: isize) -> Option<Vec<u8>> {
        use lightcraft_wincolor::{MonitorColor, monitor_color};
        match monitor_color(hwnd) {
            MonitorColor::Profile(p) => std::fs::read(p).ok(),
            _ => None,
        }
    }

    /// The middle of the window; nothing on Wayland, where the compositor converts.
    #[cfg(target_os = "linux")]
    fn dove(w: &winit::window::Window) -> Option<(i32, i32)> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if !matches!(
            w.window_handle().ok()?.as_raw(),
            RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
        ) {
            return None;
        }
        let (p, s) = (w.outer_position().ok()?, w.outer_size());
        Some((
            p.x + (s.width / 2).cast_signed(),
            p.y + (s.height / 2).cast_signed(),
        ))
    }

    /// The profile X11 keeps for the monitor under `(x, y)`: `_ICC_PROFILE` for the first one,
    /// `_ICC_PROFILE_1` for the second and so on ("ICC Profiles in X").
    #[cfg(target_os = "linux")]
    fn leggi((x, y): (i32, i32)) -> Option<Vec<u8>> {
        use x11rb::connection::Connection;
        use x11rb::protocol::randr::ConnectionExt as _;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
        let (c, n) = x11rb::connect(None).ok()?;
        let root = c.setup().roots.get(n)?.root;
        let quale = c
            .randr_get_monitors(root, true)
            .ok()
            .and_then(|r| r.reply().ok())
            .and_then(|r| {
                r.monitors.iter().position(|m| {
                    let (mx, my) = (i32::from(m.x), i32::from(m.y));
                    (mx..mx + i32::from(m.width)).contains(&x)
                        && (my..my + i32::from(m.height)).contains(&y)
                })
            })
            .unwrap_or(0);
        let nome = if quale == 0 {
            "_ICC_PROFILE".to_owned()
        } else {
            format!("_ICC_PROFILE_{quale}")
        };
        let atomo = c
            .intern_atom(true, nome.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        if atomo == 0 {
            return None;
        }
        let r = c
            .get_property(false, root, atomo, AtomEnum::ANY, 0, u32::MAX / 4)
            .ok()?
            .reply()
            .ok()?;
        (r.value.len() > 128).then_some(r.value)
    }
}
