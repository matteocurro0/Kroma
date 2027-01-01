//! The photos selected, compared side by side: each is opened large enough to judge its
//! sharpness, first as the camera made it, then as it is edited.

use crate::libreria::{self, Segno};
use crate::ui::{Confronto, ConfrontoDati, MainWindow, TipoAptico};
use kroma_motore::DevelopSettings;
use kroma_motore::miniature::{di, rapida};
use kroma_motore::sidecar::Bandiera;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Photos compared at once, at most.
pub const MASSIMO: usize = 6;

/// The long edge they are opened at.
const LATO: u32 = if cfg!(target_os = "android") {
    2000
} else {
    3200
};

#[derive(Default)]
struct Stato {
    foto: Vec<PathBuf>,
    righe: Rc<VecModel<ConfrontoDati>>,
    /// Stops the worker of photos no longer compared.
    ferma: Arc<AtomicBool>,
}

thread_local! {
    static STATO: RefCell<Stato> = RefCell::default();
    static GIRO: Cell<u64> = const { Cell::new(0) };
}

pub fn avvia(app: &MainWindow) {
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Confronto>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_apri, |app| apri(&app));
    collega!(on_chiudi, |app| chiudi(&app));
    collega!(on_togli, |app, i| {
        STATO.with_borrow_mut(|s| {
            let i = i.max(0) as usize;
            if i < s.foto.len() && s.foto.len() > 1 {
                s.foto.remove(i);
                s.righe.remove(i);
            }
        });
        crate::aptica::vibra(TipoAptico::Tocco);
        app.window().request_redraw();
    });
    collega!(on_stelle, |app, i, n| {
        // The star it has already takes one away, as in the bar.
        let ora = STATO.with_borrow(|s| s.righe.row_data(i.max(0) as usize).map(|r| r.valutazione));
        let n = if ora == Some(n) { n - 1 } else { n };
        segna(&app, i, Segno::Stelle(n.clamp(0, 5) as u8));
    });
    collega!(on_bandiera, |app, i, b| {
        let ora = STATO.with_borrow(|s| s.righe.row_data(i.max(0) as usize).map(|r| r.bandiera));
        segna(
            &app,
            i,
            Segno::Bandiera(match b {
                _ if ora == Some(b) => Bandiera::Nessuna,
                b if b > 0 => Bandiera::Scelta,
                _ => Bandiera::Scartata,
            }),
        );
    });
}

fn segna(app: &MainWindow, i: i32, segno: Segno) {
    let i = i.max(0) as usize;
    let Some(p) = STATO.with_borrow(|s| s.foto.get(i).cloned()) else {
        return;
    };
    libreria::segna_una(app, &p, segno);
    let Some((stelle, bandiera)) = libreria::segni_di(&p) else {
        return;
    };
    STATO.with_borrow(|s| {
        if let Some(mut r) = s.righe.row_data(i) {
            r.valutazione = stelle;
            r.bandiera = bandiera;
            s.righe.set_row_data(i, r);
        }
    });
}

/// Opens the photos selected in the grid.
fn apri(app: &MainWindow) {
    let foto: Vec<PathBuf> = libreria::da_trattare(app)
        .into_iter()
        .map(|g| g.foto)
        .take(MASSIMO)
        .collect();
    if foto.len() < 2 || !app.get_in_libreria() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    let giro = GIRO.get() + 1;
    GIRO.set(giro);
    let righe: Vec<ConfrontoDati> = foto
        .iter()
        .map(|p| {
            let (valutazione, bandiera) = libreria::segni_di(p).unwrap_or_default();
            ConfrontoDati {
                nome: p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .as_ref()
                    .into(),
                immagine: libreria::miniatura_di(p).unwrap_or_default(),
                nitida: false,
                valutazione,
                bandiera,
            }
        })
        .collect();
    let righe = Rc::new(VecModel::from(righe));
    let ferma = Arc::new(AtomicBool::new(false));
    STATO.with_borrow_mut(|s| {
        s.ferma.store(true, Ordering::Relaxed);
        *s = Stato {
            foto: foto.clone(),
            righe: righe.clone(),
            ferma: ferma.clone(),
        };
    });
    let g = app.global::<Confronto>();
    g.set_foto(ModelRc::from(righe));
    g.set_aperto(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let modificata = |p: &Path| {
            kroma_motore::segni::leggi(p)
                .ok()
                .flatten()
                .map(|f| f.impostazioni)
                .filter(|s| *s != DevelopSettings::default())
        };
        let consegna = |p: &Path, mut img: kroma_motore::Rgba8, nitida: bool| {
            kroma_motore::schermo::adatta(&mut img);
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                img.data.as_flattened(),
                img.width as u32,
                img.height as u32,
            );
            let p = p.to_path_buf();
            let _ = weak.upgrade_in_event_loop(move |app| {
                if GIRO.get() != giro {
                    return;
                }
                STATO.with_borrow(|s| {
                    if let Some(i) = s.foto.iter().position(|x| *x == p)
                        && let Some(mut r) = s.righe.row_data(i)
                    {
                        r.immagine = slint::Image::from_rgba8(buf);
                        r.nitida = nitida;
                        s.righe.set_row_data(i, r);
                    }
                });
                app.window().request_redraw();
            });
        };
        // What the cameras made is there at once; the developments follow, one at a time.
        let mut lente = Vec::new();
        for p in foto {
            if ferma.load(Ordering::Relaxed) {
                return;
            }
            let Ok(bytes) = kroma_motore::copie::byte(&p) else {
                continue;
            };
            let s = modificata(&p);
            match rapida(&bytes, LATO) {
                Some(img) => {
                    consegna(&p, img, s.is_none());
                    if let Some(s) = s {
                        lente.push((p, s));
                    }
                }
                None => lente.push((p, s.unwrap_or_default())),
            }
        }
        for (p, s) in lente {
            if ferma.load(Ordering::Relaxed) {
                return;
            }
            let img = match crate::lontano::sviluppata(&p, &s, LATO) {
                Some(i) => Ok(i),
                None => kroma_motore::copie::byte(&p)
                    .map_err(|e| e.to_string())
                    .and_then(|b| di(&p, b, &s, LATO)),
            };
            match img {
                Ok(img) => consegna(&p, img, true),
                Err(e) => avviso!("cannot open {} to compare it: {e}", p.display()),
            }
        }
    });
}

/// Back to the grid; the memory of the large photos is given back.
fn chiudi(app: &MainWindow) {
    let g = app.global::<Confronto>();
    g.set_aperto(false);
    g.set_foto(ModelRc::default());
    GIRO.set(GIRO.get() + 1);
    STATO.with_borrow_mut(|s| {
        s.ferma.store(true, Ordering::Relaxed);
        *s = Stato::default();
    });
    app.window().request_redraw();
}
