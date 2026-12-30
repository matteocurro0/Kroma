//! Pointing the phone's camera at the code a computer shows.

use crate::ui::{Dispositivi, MainWindow};
use kroma_android::camera::{self, Errore, Fotogramma};
use kroma_rete::codice;
use slint::ComponentHandle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Which look is under way: another number ends it.
static GIRO: AtomicU64 = AtomicU64::new(0);

/// Starts looking, or stops.
pub fn commuta(app: &MainWindow, si: bool) {
    let giro = GIRO.fetch_add(1, Ordering::SeqCst) + 1;
    let g = app.global::<Dispositivi>();
    if !si {
        g.set_camera(0);
        g.set_ripresa(slint::Image::default());
        return;
    }
    g.set_errore(slint::SharedString::new());
    g.set_camera(1);
    #[cfg(target_os = "android")]
    if !camera::permessa() {
        crate::ATTIVITA.with_borrow(|a| {
            if let Some(a) = a {
                camera::chiedi(a.activity_as_ptr());
            }
        });
    }
    std::thread::spawn(move || {
        // The answer to the system's question comes to nobody: it is looked for.
        let da = Instant::now();
        while !camera::permessa() && da.elapsed() < Duration::from_secs(120) && mio(giro) {
            if !cfg!(target_os = "android") {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        let r = camera::riprendi(&mut |f| guarda(giro, f));
        if let Err(e) = r {
            avviso!("camera: {e:?}");
            stato(giro, if e == Errore::Permesso { 3 } else { 4 });
        }
    });
}

fn mio(giro: u64) -> bool {
    GIRO.load(Ordering::SeqCst) == giro
}

fn stato(giro: u64, n: i32) {
    crate::dispositivi::sulla_finestra(move |app| {
        if mio(giro) {
            app.global::<Dispositivi>().set_camera(n);
        }
    });
}

/// Shows a frame, and looks for the code in it; whether to go on.
fn guarda(giro: u64, f: Fotogramma) -> bool {
    if !mio(giro) {
        return false;
    }
    let invito = codice::trova(f.w, f.h, &f.grigi);
    let (w, h) = ((f.w / 2) as u32, (f.h / 2) as u32);
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&f.colori, w, h);
    let trovato = invito.is_some();
    crate::dispositivi::sulla_finestra(move |app| {
        if !mio(giro) {
            return;
        }
        let g = app.global::<Dispositivi>();
        g.set_ripresa(slint::Image::from_rgba8(buf));
        g.set_camera(2);
        if let Some(i) = invito {
            commuta(&app, false);
            crate::dispositivi::associa_codice(&app, i);
        }
        app.window().request_redraw();
    });
    !trovato
}
