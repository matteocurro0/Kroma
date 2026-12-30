//! The pictures over the open photo: the ones it has, the one being changed, and those there are
//! to choose from.

use crate::pannello::{cambiate, come_controllo};
use crate::sviluppo::STATO;
use crate::ui::{CieloDati, Controllo, Livelli, MainWindow, Punto2, TipoAptico};
use kroma_motore::{DevelopSettings, Foto, livelli};
use slint::{ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

/// The small pictures, in pixels.
const PICCOLA: (usize, usize) = (128, 108);
/// The controls of the chosen layer: `livello.` stands for it in the panel.
const CONTROLLI: [&str; 5] = ["opacity", "size", "angle", "x", "y"];

thread_local! {
    static SCELTO: Cell<usize> = const { Cell::new(0) };
    /// The pictures listed, by name; none until the group is seen.
    static VOCI: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FIGURE: RefCell<HashMap<String, slint::Image>> = RefCell::default();
}

/// The engine's name of a control of the chosen layer; `None` for any other control.
pub fn vero(id: &str) -> Option<String> {
    let campo = id.strip_prefix("livello.")?;
    Some(format!("layer.{}.{campo}", SCELTO.get()))
}

pub fn avvia(app: &MainWindow) {
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Livelli>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_in_vista, |app| {
        if VOCI.with_borrow(Vec::is_empty) {
            elenca(&app);
        }
    });
    collega!(on_scegli, |app, i| {
        SCELTO.set(i.max(0) as usize);
        aggiorna(&app);
    });
    collega!(on_aggiungi, |app, i| {
        if let Some(n) = VOCI.with_borrow(|v| v.get(i.max(0) as usize).cloned()) {
            dopo(&app, move |app| metti(app, &n));
        }
    });
    collega!(on_butta, |app, i| {
        if let Some(n) = VOCI.with_borrow(|v| v.get(i.max(0) as usize).cloned()) {
            livelli::togli(&n);
            elenca(&app);
        }
    });
    collega!(on_togli, |app| dopo(&app, |app| cambia(app, |s, _, i| {
        s.layers.remove(i);
        SCELTO.set(i.saturating_sub(1));
    })));
    collega!(on_fondi, |app, k| cambia(&app, |s, _, i| {
        if let Some(b) = livelli::FUSIONI.get(k.max(0) as usize) {
            s.layers[i].blend = *b;
        }
    }));
    collega!(on_fusione_sua, |app| cambia(&app, |s, _, i| {
        let l = &mut s.layers[i];
        l.blend = livelli::PRONTI
            .iter()
            .find(|p| p.0 == l.image)
            .map_or(livelli::Blend::Normal, |p| p.1);
    }));
    collega!(on_ribalta, |app| cambia(&app, |s, _, i| {
        s.layers[i].flip = !s.layers[i].flip;
    }));
    collega!(on_sali, |app, di| cambia(&app, |s, _, i| {
        let a = i.saturating_add_signed(di as isize);
        if a < s.layers.len() {
            s.layers.swap(i, a);
            SCELTO.set(a);
        }
    }));
    collega!(on_sposta, |app, x, y| cambia(&app, |s, f, i| {
        livelli::sposta(s, f, i, f64::from(x), f64::from(y));
    }));
    collega!(on_tira, |app, k, x, y| cambia(&app, |s, f, i| {
        livelli::tira(s, f, i, k.max(1) as usize, f64::from(x), f64::from(y));
    }));
    collega!(on_rimetti, |app| cambia(&app, |s, _, i| {
        kroma_motore::livelli::rimetti(s, i);
    }));
    collega!(on_da_libreria, |app| {
        if let Some(p) = crate::libreria::scelte().into_iter().next() {
            aggiungi(&app, p, false);
        }
    });
    #[cfg(not(target_os = "android"))]
    collega!(on_da_file, |app, titolo| {
        let (weak, titolo) = (app.as_weak(), titolo.to_string());
        std::thread::spawn(move || {
            // The tests cannot press the system's window.
            let gia = std::env::var_os("KROMA_LIVELLO").map(PathBuf::from);
            if let Some(p) = gia.or_else(|| rfd::FileDialog::new().set_title(&titolo).pick_file()) {
                let _ = weak.upgrade_in_event_loop(move |app| aggiungi(&app, p, true));
            }
        });
    });
}

/// Does `f` once the press that asked for it is over: it puts other controls where the finger is,
/// and they would take the end of that press as theirs.
fn dopo(app: &MainWindow, f: impl FnOnce(&MainWindow) + 'static) {
    let weak = app.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(40), move || {
        if let Some(app) = weak.upgrade() {
            f(&app);
        }
    });
}

/// Changes the chosen layer, if there is one.
fn cambia(app: &MainWindow, f: impl FnOnce(&mut DevelopSettings, &Foto, usize)) {
    let fatto = STATO.with_borrow_mut(|st| {
        let Some(foto) = st.foto.clone() else {
            return false;
        };
        let i = SCELTO.get();
        let c_e = i < st.impostazioni.layers.len();
        if c_e {
            f(&mut st.impostazioni, &foto, i);
        }
        c_e
    });
    if fatto {
        cambiate(app);
    }
}

/// Another photo is open.
pub fn nuova_foto() {
    SCELTO.set(usize::MAX);
}

/// The open photo gets the picture `nome` over it.
fn metti(app: &MainWindow, nome: &str) {
    let dove = STATO.with_borrow_mut(|s| {
        s.foto.as_ref()?;
        livelli::metti(&mut s.impostazioni, nome)
    });
    if let Some(i) = dove {
        SCELTO.set(i);
        app.global::<Livelli>().set_sceglie(false);
        crate::aptica::vibra(TipoAptico::Conferma);
        cambiate(app);
    }
}

/// Keeps the picture `p`; `usa`: the open photo gets it.
fn aggiungi(app: &MainWindow, p: PathBuf, usa: bool) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = livelli::aggiungi(&p);
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.global::<Livelli>().set_fallito(esito.is_err());
            match esito {
                Ok(nome) => {
                    crate::aptica::vibra(TipoAptico::Conferma);
                    elenca(&app);
                    if usa {
                        metti(&app, &nome);
                    }
                }
                Err(e) => avviso!("cannot keep the picture {}: {e}", p.display()),
            }
        });
    });
}

/// Lists the pictures, with a small one of each made on a worker.
fn elenca(app: &MainWindow) {
    let nomi: Vec<String> = livelli::miei()
        .into_iter()
        .chain(livelli::PRONTI.iter().map(|p| p.0.to_owned()))
        .collect();
    VOCI.set(nomi.clone());
    let fatte: Vec<String> = FIGURE.with_borrow(|f| f.keys().cloned().collect());
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let (w, h) = PICCOLA;
        let nuove: Vec<_> = nomi
            .iter()
            .filter(|n| !fatte.contains(n))
            .map(|n| (n.clone(), livelli::anteprima(n, w, h)))
            .collect();
        let _ = weak.upgrade_in_event_loop(move |app| {
            FIGURE.with_borrow_mut(|f| {
                for (n, px) in nuove {
                    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
                    for (a, p) in b.make_mut_slice().iter_mut().zip(px.unwrap_or_default()) {
                        *a = Rgba8Pixel::new(p[0], p[1], p[2], p[3]);
                    }
                    f.insert(n, slint::Image::from_rgba8(b));
                }
            });
            let voci: Vec<CieloDati> = VOCI.with_borrow(|v| v.iter().map(|n| voce(n)).collect());
            app.global::<Livelli>()
                .set_voci(ModelRc::new(VecModel::from(voci)));
            aggiorna(&app);
        });
    });
}

fn voce(nome: &str) -> CieloDati {
    CieloDati {
        mio: !nome.starts_with('@'),
        id: nome.into(),
        immagine: FIGURE.with_borrow(|f| f.get(nome).cloned().unwrap_or_default()),
    }
}

/// Shows the layers of the open photo and the chosen one.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Livelli>();
    let sep = crate::pannello::separatore_di(app);
    STATO.with_borrow(|st| {
        let Some(foto) = st.foto.as_ref() else { return };
        let s = &st.impostazioni;
        let pila: Vec<CieloDati> = s.layers.iter().map(|l| voce(&l.image)).collect();
        if g.get_pila().iter().ne(pila.iter().cloned()) {
            g.set_pila(ModelRc::new(VecModel::from(pila)));
        }
        let i = SCELTO.get().min(s.layers.len().saturating_sub(1));
        SCELTO.set(i);
        let Some(l) = s.layers.get(i) else {
            g.set_scelto(-1);
            return;
        };
        g.set_scelto(i as i32);
        g.set_ribaltato(l.flip);
        g.set_manca(livelli::manca(l));
        g.set_fusione(
            livelli::FUSIONI
                .iter()
                .position(|b| *b == l.blend)
                .map_or(0, |k| k as i32),
        );
        let controlli: Vec<Controllo> = CONTROLLI
            .iter()
            .filter_map(|campo| {
                let id = format!("layer.{i}.{campo}");
                let mut spec = kroma_motore::specifica(foto, &id)?;
                spec.default = kroma_motore::livelli::di_serie(s, &id)?;
                let v = kroma_motore::valore(s, foto, &id)?;
                Some(Controllo {
                    id: format!("livello.{campo}").into(),
                    ..come_controllo(&spec, v, &sep)
                })
            })
            .collect();
        let righe = g.get_controlli();
        if righe.row_count() == controlli.len() {
            for (j, c) in controlli.into_iter().enumerate() {
                if righe.row_data(j).as_ref() != Some(&c) {
                    righe.set_row_data(j, c);
                }
            }
        } else {
            g.set_controlli(ModelRc::new(VecModel::from(controlli)));
        }
        let punti = livelli::dove(s, foto, i).unwrap_or_default();
        let punti = punti.map(|p| Punto2 {
            a: p.0 as f32,
            b: p.1 as f32,
        });
        let righe = g.get_punti();
        if righe.row_count() == punti.len() {
            for (j, p) in punti.into_iter().enumerate() {
                if righe.row_data(j).as_ref() != Some(&p) {
                    righe.set_row_data(j, p);
                }
            }
        } else {
            g.set_punti(ModelRc::new(VecModel::from(punti.to_vec())));
        }
    });
}
