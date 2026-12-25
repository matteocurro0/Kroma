//! Colour profiles in the panel: a small print of the open photo in each, made off the UI thread
//! while their group is in view and made again when the photo's other adjustments settle.

use crate::sviluppo::STATO;
use crate::ui::{Importa, MainWindow, Mancante, Pannello, ProfiloDati};
use kroma_motore::{DevelopSettings, Foto, miei_profili, profili};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Long edge of a print, in pixels.
const LATO: usize = 240;

/// The newest set of prints asked for: older ones stop.
static GIRO: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// What the prints shown were made from.
    static FATTI: RefCell<Option<(Arc<Foto>, DevelopSettings)>> = const { RefCell::new(None) };
    /// The profiles listed, by id: ours, then the user's that suit the open photo.
    static VOCI: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Where the copies of the user's profiles are kept.
static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// The group of the user's own profiles, after the built-in ones.
const MIEI: i32 = 5;

/// Makes the user's profiles ready, before any photo is developed.
pub fn carica(config: Option<&Path>) {
    if let Some(c) = config {
        let c = CARTELLA.get_or_init(|| c.join("profili"));
        miei_profili::carica(c);
    }
}

/// Lists the profiles: the user's camera profiles only when they are for the photo's camera.
fn elenca(app: &MainWindow) {
    let foto = STATO.with_borrow(|s| s.foto.clone());
    let mut voci: Vec<ProfiloDati> = profili::elenco()
        .into_iter()
        .map(|(id, gruppo)| ProfiloDati {
            id: id.into(),
            gruppo: gruppo as i32,
            immagine: slint::Image::default(),
            nome: Default::default(),
        })
        .collect();
    let mut nascosti = 0;
    for p in miei_profili::elenco() {
        let adatto = foto.as_ref().is_none_or(|f| {
            let di = |t: &Option<String>| t.clone().unwrap_or_default();
            miei_profili::adatto(&p, &di(&f.meta.make), &di(&f.meta.model))
        });
        if adatto {
            voci.push(ProfiloDati {
                id: p.id.into(),
                gruppo: MIEI,
                immagine: slint::Image::default(),
                nome: p.nome.into(),
            });
        } else {
            nascosti += 1;
        }
    }
    let id: Vec<String> = voci.iter().map(|v| v.id.to_string()).collect();
    let g = app.global::<Pannello>();
    g.set_profili_altrui(nascosti);
    if VOCI.with_borrow(|v| *v == id) && g.get_profili().row_count() == voci.len() {
        return;
    }
    VOCI.set(id);
    FATTI.set(None);
    g.set_profili(ModelRc::new(VecModel::from(voci)));
}

/// Copies profiles from `percorsi` and makes them ready, on a worker; tells how it went.
pub fn importa(app: &MainWindow, percorsi: Vec<PathBuf>) {
    let Some(cartella) = CARTELLA.get() else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let (quanti, falliti) = miei_profili::importa(&percorsi, cartella);
        let _ = weak.upgrade_in_event_loop(move |app| {
            FATTI.set(None);
            elenca(&app);
            aggiorna_scelta(&app);
            aggiorna(&app);
            let g = app.global::<Importa>();
            g.set_profili(true);
            g.set_letti(i32::try_from(quanti).unwrap_or(i32::MAX));
            g.set_mancanti(ModelRc::default());
            let falliti: Vec<Mancante> = falliti
                .into_iter()
                .map(|(nome, perche)| Mancante {
                    nome: nome.into(),
                    quanti: 0,
                    preset: perche.into(),
                })
                .collect();
            g.set_falliti(ModelRc::new(VecModel::from(falliti)));
            g.set_rapporto(true);
        });
    });
}

/// Takes one of the user's profiles away. Photos that use it show without.
fn togli(app: &MainWindow, i: i32) {
    if let Some(id) = id(i) {
        miei_profili::togli(&id);
        STATO.with_borrow_mut(|s| s.prova = None);
        elenca(app);
        aggiorna_scelta(app);
        aggiorna(app);
        app.window().request_redraw();
    }
}

/// Connects the profiles.
pub fn avvia(app: &MainWindow) {
    elenca(app);
    let g = app.global::<Pannello>();
    let weak = app.as_weak();
    g.on_togli_profilo(move |i| {
        if let Some(app) = weak.upgrade() {
            togli(&app, i);
        }
    });
    let weak = app.as_weak();
    #[cfg(target_os = "android")]
    g.on_importa_profili(move |_| {
        if let Some(app) = weak.upgrade() {
            crate::scelta_cartella::apri_per(&app, crate::scelta_cartella::Scopo::Profili);
        }
    });
    #[cfg(not(target_os = "android"))]
    g.on_importa_profili(move |titolo| {
        if std::env::var("KROMA_SCELTA").is_ok_and(|v| v == "2") {
            if let Some(app) = weak.upgrade() {
                crate::scelta_cartella::apri_per(&app, crate::scelta_cartella::Scopo::Profili);
            }
            return;
        }
        let (weak, titolo) = (weak.clone(), titolo.to_string());
        std::thread::spawn(move || {
            let scelti = rfd::FileDialog::new()
                .set_title(&titolo)
                .add_filter(titolo, miei_profili::ESTENSIONI)
                .pick_files();
            if let Some(p) = scelti {
                let _ = weak.upgrade_in_event_loop(move |app| importa(&app, p));
            }
        });
    });
    let weak = app.as_weak();
    g.on_scegli_profilo(move |i| {
        if let Some(app) = weak.upgrade() {
            scegli(&app, i);
        }
    });
    let weak = app.as_weak();
    g.on_azzera_profilo(move || {
        if let Some(app) = weak.upgrade() {
            STATO.with_borrow_mut(|s| {
                s.prova = None;
                s.impostazioni.profile = s.iniziali.profile.clone();
            });
            crate::pannello::cambiate(&app);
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

fn id(i: i32) -> Option<String> {
    let i = usize::try_from(i).ok()?;
    VOCI.with_borrow(|v| v.get(i).cloned())
}

fn scegli(app: &MainWindow, i: i32) {
    let Some(id) = id(i) else { return };
    STATO.with_borrow_mut(|s| {
        s.prova = None;
        if s.impostazioni.profile.id != id {
            s.impostazioni.profile.id = id;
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
                p.profile.id = id;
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
            VOCI.with_borrow(|v| v.iter().position(|id| *id == s.profile.id)),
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
    elenca(app);
    aggiorna_scelta(app);
    if !g.get_profili_in_vista() {
        return;
    }
    // The prints differ from the photo only in this.
    s.profile = Default::default();
    s.masks.clear();
    s.spots.clear();
    let uguali = FATTI.with_borrow(|f| {
        f.as_ref()
            .is_some_and(|(f, t)| f.percorso == foto.percorso && *t == s)
    });
    if uguali {
        return;
    }
    FATTI.with_borrow_mut(|f| *f = Some((foto.clone(), s.clone())));
    let giro = GIRO.fetch_add(1, Ordering::SeqCst) + 1;
    let weak = app.as_weak();
    let voci = VOCI.with_borrow(Clone::clone);
    std::thread::spawn(move || {
        // Decoded without a camera profile, as the built-in ones start from.
        let di = |id: &str| {
            let mut s = DevelopSettings::default();
            s.profile.id = id.to_owned();
            kroma_motore::carica_per(&foto.percorso, LATO * 2, &s)
                .ok()
                .map(|f| profili::ridotta(&f, LATO))
        };
        let base = if foto.profilo.is_empty() {
            profili::ridotta(&foto, LATO)
        } else if let Some(f) = di("") {
            f
        } else {
            return;
        };
        for (i, id) in voci.iter().enumerate() {
            if GIRO.load(Ordering::SeqCst) != giro {
                return;
            }
            let sua = miei_profili::di_fotocamera(id).then(|| di(id)).flatten();
            let img = profili::provino(sua.as_ref().unwrap_or(&base), &s, id, LATO);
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
