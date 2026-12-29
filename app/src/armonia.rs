//! The colour harmony's own things: its wheel, and the main colour found on the photo.

use crate::sviluppo::STATO;
use crate::ui::{Armonia, MainWindow};
use kroma_motore::armonia;
use slint::ComponentHandle;

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Armonia>();
    g.set_ruota(ruota());
    let weak = app.as_weak();
    g.on_dalla_foto(move || {
        if let Some(app) = weak.upgrade() {
            cerca(&app);
        }
    });
}

/// The hues the harmony goes by, evenly light to the eye; faint towards the middle.
fn ruota() -> slint::Image {
    const L: usize = 360;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(L as u32, L as u32);
    let r = L as f32 / 2.0;
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % L) as f32 + 0.5 - r, r - (i / L) as f32 - 0.5);
        let d = x.hypot(y);
        let h = y.atan2(x).to_degrees();
        // A bright ring, and inside it the same colours in the dark.
        let anello = ((d - r * 0.86) / 1.5).clamp(0.0, 1.0);
        let s = (d / (r * 0.86)).min(1.0);
        let [a, b, c] = armonia::tinta(
            h,
            0.075 * s + 0.055 * anello,
            0.27 + 0.10 * s + 0.36 * anello,
        );
        let alfa = ((r - d).clamp(0.0, 1.0) * 255.0) as u8;
        *px = slint::Rgba8Pixel::new(a, b, c, alfa);
    }
    slint::Image::from_rgba8(buf)
}

/// Turns the harmony to the colours the photo already has.
fn cerca(app: &MainWindow) {
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let trovata = armonia::dalla_foto(&foto, &s, s.harmony.scheme.max(0.0) as usize);
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.global::<Armonia>().set_senza_colori(trovata.is_none());
            let Some(h) = trovata else { return };
            let sua = STATO.with_borrow_mut(|st| {
                let sua = st
                    .foto
                    .as_ref()
                    .is_some_and(|f| f.percorso == foto.percorso)
                    && st.impostazioni.harmony == s.harmony;
                if sua {
                    let a = &mut st.impostazioni.harmony;
                    a.hue = h;
                    if a.amount <= 0.0 {
                        a.amount = 50.0;
                    }
                }
                sua
            });
            if sua {
                crate::pannello::cambiate(&app);
            }
        });
    });
}
