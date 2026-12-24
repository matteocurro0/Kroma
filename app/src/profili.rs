//! Colour profiles in the panel: a small print of the open photo in each, made off the UI thread
//! while their group is in view and made again when the photo's other adjustments settle.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Pannello, ProfiloDati};
use kroma_motore::{DevelopSettings, Foto, profili};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Long edge of a print, in pixels.
const LATO: usize = 240;

/// The newest set of prints asked for: older ones stop.
static GIRO: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// What the prints shown were made from.
    static FATTI: RefCell<Option<(Arc<Foto>, DevelopSettings)>> = const { RefCell::new(None) };
}

/// Lists the profiles and connects them.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Pannello>();
    let voci: Vec<ProfiloDati> = profili::elenco()
        .into_iter()
        .map(|(id, gruppo)| ProfiloDati {
            id: id.into(),
            gruppo: gruppo as i32,
            immagine: slint::Image::default(),
        })
        .collect();
    g.set_profili(ModelRc::new(VecModel::from(voci)));
    let weak = app.as_weak();
    g.on_scegli_profilo(move |i| {
        if let Some(app) = weak.upgrade() {
            scegli(&app, i);
        }
    });
    let weak = app.as_weak();
    g.on_prova_profilo(move |i| {
        if let Some(app) = weak.upgrade() {
            prova(&app, i);
        }
    });
    let weak = app.as_weak();
    g.on_profili_mostrati(move || {
        if let Some(app) = weak.upgrade() {
            aggiorna(&app);
        }
    });
}

fn id(i: i32) -> Option<&'static str> {
    profili::elenco()
        .get(usize::try_from(i).ok()?)
        .map(|(id, _)| *id)
}

fn scegli(app: &MainWindow, i: i32) {
    let Some(id) = id(i) else { return };
    STATO.with_borrow_mut(|s| {
        s.prova = None;
        if s.impostazioni.profile.id != id {
            s.impostazioni.profile.id = id.into();
            s.impostazioni.profile.amount = 100.0;
        }
    });
    crate::pannello::cambiate(app);
}

/// Shows profile `i` on the photo without choosing it; −1 goes back.
fn prova(app: &MainWindow, i: i32) {
    STATO.with_borrow_mut(|s| {
        s.prova = id(i).filter(|_| s.foto.is_some()).map(|id| {
            let mut p = s.impostazioni.clone();
            if p.profile.id != id {
                p.profile.id = id.into();
                p.profile.amount = 100.0;
            }
            p
        });
    });
    app.window().request_redraw();
}

/// Marks the photo's profile.
pub fn aggiorna_scelta(app: &MainWindow) {
    let g = app.global::<Pannello>();
    let (scelto, grigi) = STATO.with_borrow(|s| {
        let s = &s.impostazioni;
        (
            profili::elenco()
                .iter()
                .position(|(id, _)| *id == s.profile.id),
            profili::in_grigi(s),
        )
    });
    g.set_profilo(scelto.map_or(-1, |i| i as i32));
    g.set_in_grigi(grigi);
}

/// Makes the prints again if the photo looks different.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Pannello>();
    let Some((foto, mut s)) =
        STATO.with_borrow(|s| Some((s.foto.clone()?, s.impostazioni.clone())))
    else {
        return;
    };
    if !g.get_profili_in_vista() {
        return;
    }
    // The prints differ from the photo only in this.
    s.profile = Default::default();
    s.masks.clear();
    s.spots.clear();
    let uguali = FATTI.with_borrow(|f| {
        f.as_ref()
            .is_some_and(|(f, t)| Arc::ptr_eq(f, &foto) && *t == s)
    });
    if uguali {
        return;
    }
    FATTI.with_borrow_mut(|f| *f = Some((foto.clone(), s.clone())));
    let giro = GIRO.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let piccola = profili::ridotta(&foto, LATO);
        for (i, (id, _)) in profili::elenco().into_iter().enumerate() {
            if GIRO.load(Ordering::SeqCst) != giro {
                return;
            }
            let img = profili::provino(&piccola, &s, id, LATO);
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                img.data.as_flattened(),
                img.width as u32,
                img.height as u32,
            );
            let _ = weak.upgrade_in_event_loop(move |app| {
                if GIRO.load(Ordering::SeqCst) != giro {
                    return;
                }
                let m = app.global::<Pannello>().get_profili();
                if let Some(mut v) = m.row_data(i) {
                    v.immagine = slint::Image::from_rgba8(buf);
                    m.set_row_data(i, v);
                }
            });
        }
    });
}
