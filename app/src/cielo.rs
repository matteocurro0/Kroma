//! Another sky for the open photo: the skies there are, the one chosen, and the search for where
//! the photo's own is, on a worker.

use crate::sviluppo::STATO;
use crate::ui::{Cieli, CieloDati, MainWindow, TipoAptico};
use kroma_motore::cielo;
use kroma_motore::intelligenti::Cosa;
use kroma_motore::ricerca::Ricerca;
use slint::{ComponentHandle, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;

/// The small skies, in pixels.
const PICCOLA: (usize, usize) = (128, 108);

#[derive(Default)]
struct Lavoro {
    /// The skies listed, by name; none until the group is seen.
    voci: Vec<String>,
    cerca: bool,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

pub fn avvia(app: &MainWindow) {
    let g = app.global::<Cieli>();
    let weak = app.as_weak();
    g.on_in_vista(move || {
        if let Some(app) = weak.upgrade()
            && LAVORO.with_borrow(|l| l.voci.is_empty())
        {
            elenca(&app);
        }
    });
    let weak = app.as_weak();
    g.on_scegli(move |i| {
        let Some(app) = weak.upgrade() else { return };
        let nome = LAVORO.with_borrow(|l| {
            usize::try_from(i)
                .ok()
                .and_then(|i| l.voci.get(i).cloned())
                .unwrap_or_default()
        });
        metti(&app, nome);
    });
    let weak = app.as_weak();
    g.on_specchia(move || {
        if let Some(app) = weak.upgrade() {
            STATO.with_borrow_mut(|s| s.impostazioni.sky.flip = !s.impostazioni.sky.flip);
            crate::pannello::cambiate(&app);
        }
    });
    let weak = app.as_weak();
    g.on_togli(move |i| {
        let Some(app) = weak.upgrade() else { return };
        let nome = LAVORO.with_borrow(|l| l.voci.get(i as usize).cloned());
        if let Some(n) = nome {
            cielo::togli(&n);
            if STATO.with_borrow(|s| s.impostazioni.sky.image == n) {
                metti(&app, String::new());
            }
            elenca(&app);
        }
    });
    let weak = app.as_weak();
    g.on_da_libreria(move || {
        if let Some(app) = weak.upgrade()
            && let Some(p) = crate::libreria::scelte().into_iter().next()
        {
            aggiungi(&app, p, false);
        }
    });
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        g.on_da_file(move |titolo| {
            let (weak, titolo) = (weak.clone(), titolo.to_string());
            std::thread::spawn(move || {
                if let Some(p) = rfd::FileDialog::new().set_title(&titolo).pick_file() {
                    let _ = weak.upgrade_in_event_loop(move |app| aggiungi(&app, p, true));
                }
            });
        });
    }
}

/// The open photo takes the sky `nome`; an empty one gives it its own back.
fn metti(app: &MainWindow, nome: String) {
    STATO.with_borrow_mut(|s| {
        if s.foto.is_some() {
            s.impostazioni.sky.image = nome;
        }
    });
    crate::pannello::cambiate(app);
}

/// Keeps the sky of the photo `p`; `usa`: the open photo takes it.
fn aggiungi(app: &MainWindow, p: PathBuf, usa: bool) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = cielo::aggiungi(&p);
        let _ = weak.upgrade_in_event_loop(move |app| match esito {
            Ok(nome) => {
                crate::aptica::vibra(TipoAptico::Conferma);
                elenca(&app);
                if usa {
                    metti(&app, nome);
                }
            }
            Err(e) => avviso!("cannot keep the sky of {}: {e}", p.display()),
        });
    });
}

/// Lists the skies, with a small picture of each made on a worker.
fn elenca(app: &MainWindow) {
    let nomi: Vec<String> = cielo::miei()
        .into_iter()
        .chain(cielo::PRONTI.map(str::to_owned))
        .collect();
    LAVORO.with_borrow_mut(|l| l.voci.clone_from(&nomi));
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let (w, h) = PICCOLA;
        let figure: Vec<_> = nomi
            .into_iter()
            .map(|n| {
                let px = cielo::anteprima(&n, w, h).unwrap_or_else(|| vec![[40; 4]; w * h]);
                (n, px)
            })
            .collect();
        let _ = weak.upgrade_in_event_loop(move |app| {
            // Another list was asked for meanwhile.
            let ancora = LAVORO.with_borrow(|l| l.voci.iter().eq(figure.iter().map(|f| &f.0)));
            if !ancora {
                return;
            }
            let voci: Vec<CieloDati> = figure
                .into_iter()
                .map(|(n, px)| {
                    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
                    for (a, p) in b.make_mut_slice().iter_mut().zip(px) {
                        *a = Rgba8Pixel::new(p[0], p[1], p[2], p[3]);
                    }
                    CieloDati {
                        mio: !n.starts_with('@'),
                        id: n.into(),
                        immagine: slint::Image::from_rgba8(b),
                    }
                })
                .collect();
            app.global::<Cieli>()
                .set_voci(ModelRc::new(VecModel::from(voci)));
            aggiorna(&app);
        });
    });
}

/// Shows which sky the open photo has, and looks for its own when it has another.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Cieli>();
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let scelto = LAVORO.with_borrow(|l| l.voci.iter().position(|v| *v == s.sky.image));
    g.set_scelto(scelto.map_or(-1, |i| i as i32));
    g.set_specchiato(s.sky.flip);
    let serve = !cielo::pronto(&foto.percorso, &s);
    g.set_al_lavoro(serve);
    g.set_niente(!s.sky.image.is_empty() && cielo::senza_cielo(&foto.percorso, &s));
    if !serve || LAVORO.with_borrow_mut(|l| std::mem::replace(&mut l.cerca, true)) {
        return;
    }
    let weak = app.as_weak();
    crate::lavoro::rete("sky", move || {
        cielo::assicura_con(&foto, &s, &|| {
            crate::ricerca::trova(&foto, &s, &Ricerca::Maschera(Cosa::Cielo))?.forma()
        });
        let _ = weak.upgrade_in_event_loop(|app| {
            LAVORO.with_borrow_mut(|l| l.cerca = false);
            crate::sviluppo::rifai();
            app.window().request_redraw();
            aggiorna(&app);
        });
    });
}
