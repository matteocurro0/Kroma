//! Noise taken out of the photo: made once per photo, in the background, the first time it is
//! asked for. The photo is then read again with it.

use crate::sviluppo::STATO;
use crate::ui::{MainWindow, Pulito};
use kroma_motore::pulito::{self, Avanzamento, Errore, Metodo};
use kroma_motore::{DevelopSettings, grana, reti};
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The ways to clean, as the interface counts them.
const MODI: [Metodo; 3] = [Metodo::Filtro, Metodo::Rete, Metodo::Dettagli];

#[derive(Default)]
struct Lavoro {
    /// The photo being cleaned, by what, and how it is going.
    ora: Option<(PathBuf, Metodo, Arc<Avanzamento>)>,
    /// The last one that could not be, by what, and why: it is not tried again by itself.
    guasta: Option<(PathBuf, Metodo, Errore)>,
    /// Stops the network's download, while there is one.
    scarico: Option<Arc<AtomicBool>>,
    orologio: Timer,
}

thread_local! {
    static LAVORO: RefCell<Lavoro> = RefCell::default();
}

pub fn avvia(app: &MainWindow, config: Option<&std::path::Path>) {
    if let Some(c) = config {
        pulito::cartella(c.join("puliti"));
        reti::cartella(c.join("reti"));
    }
    let weak = app.as_weak();
    app.global::<Pulito>().on_ferma(move || {
        LAVORO.with_borrow(|l| {
            if let Some((_, _, a)) = &l.ora {
                a.ferma();
            }
        });
        // Nothing to wait for any more: the photo as it is.
        STATO.with_borrow_mut(|s| s.impostazioni.enhance.denoise = 0.0);
        if let Some(app) = weak.upgrade() {
            crate::pannello::cambiate(&app);
        }
    });
    let weak = app.as_weak();
    app.global::<Pulito>().on_scegli(move |modo| {
        let Some(app) = weak.upgrade() else { return };
        let modo = MODI[modo.clamp(0, 2) as usize];
        if STATO.with_borrow(|s| pulito::voluto(&s.impostazioni)) == modo {
            return;
        }
        crate::aptica::vibra(crate::ui::TipoAptico::Tocco);
        STATO.with_borrow_mut(|s| pulito::scegli(&mut s.impostazioni, modo));
        crate::pannello::cambiate(&app);
    });
    let weak = app.as_weak();
    app.global::<Pulito>().on_scarica(move || {
        if let Some(app) = weak.upgrade() {
            scarica(&app);
        }
    });
}

/// Whether the network that `metodo` may ask for is here, and how many MB it is.
fn rete(metodo: Metodo) -> (bool, i32) {
    match metodo {
        Metodo::Foto => (grana::pronta(), 72),
        _ => (reti::rumore_pronta(), 131),
    }
}

/// Downloads the network the open photo needs, or stops doing it.
fn scarica(app: &MainWindow) {
    let g = app.global::<Pulito>();
    if let Some(f) = LAVORO.with_borrow_mut(|l| l.scarico.take()) {
        f.store(true, Ordering::Relaxed);
        g.set_scarico(-1.0);
        return;
    }
    let colori = g.get_colori();
    let ferma = Arc::new(AtomicBool::new(false));
    LAVORO.with_borrow_mut(|l| l.scarico = Some(ferma.clone()));
    g.set_scarico_fallito(false);
    g.set_scarico(0.0);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut detto = 0;
        let mut avanza = |a: f32| {
            let cento = (a * 100.0) as i32;
            if cento != detto {
                detto = cento;
                let ferma = ferma.clone();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !ferma.load(Ordering::Relaxed) {
                        app.global::<Pulito>().set_scarico(a);
                    }
                });
            }
        };
        let r = if colori {
            grana::scarica(&ferma, &mut avanza)
        } else {
            reti::scarica_rumore(&ferma, &mut avanza)
        };
        let _ = weak.upgrade_in_event_loop(move |app| {
            if ferma.load(Ordering::Relaxed) {
                return;
            }
            LAVORO.with_borrow_mut(|l| l.scarico = None);
            let g = app.global::<Pulito>();
            g.set_scarico(-1.0);
            if let Err(e) = r {
                avviso!("cannot download the network: {e}");
                g.set_scarico_fallito(true);
            }
            aggiorna(&app);
            app.window().request_redraw();
        });
    });
}

/// Starts what the open photo needs, and shows how it is going.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Pulito>();
    let Some((foto, s, guardata, fatta)) = STATO.with_borrow(|s| {
        let f = s.foto.as_ref()?;
        Some((
            f.percorso.clone(),
            s.impostazioni.clone(),
            guardata(s, f),
            f.pulita.as_ref().filter(|p| !p.parte).map(|p| p.metodo),
        ))
    }) else {
        return;
    };
    let (voluta, modo, metodo) = (
        pulito::quanto(&s) > 0.0,
        pulito::voluto(&s),
        pulito::per(&foto, &s),
    );
    let fatta = fatta == Some(metodo);
    LAVORO.with_borrow_mut(|l| {
        if l.guasta
            .as_ref()
            .is_some_and(|(p, m, _)| *p != foto || *m != metodo || !voluta)
        {
            l.guasta = None;
        }
        // Another photo is open: its turn, the other one can wait to be opened again.
        if let Some((p, m, a)) = &l.ora
            && (*p != foto || *m != metodo)
        {
            a.ferma();
        }
    });
    let (qui, mega) = rete(metodo);
    g.set_colori(metodo == Metodo::Foto);
    g.set_rete_pronta(qui);
    g.set_mega(mega);
    g.set_modo(MODI.iter().position(|m| *m == modo).unwrap_or(0) as i32);
    let serve = voluta && !fatta && (qui || metodo != Metodo::Foto) && !pulito::pronta(&foto, &s);
    let guasto = LAVORO.with_borrow(|l| match l.guasta.as_ref().map(|(_, _, e)| e) {
        None => 0,
        Some(Errore::NonAdatta) => 1,
        Some(Errore::SenzaScheda) => 3,
        Some(_) => 2,
    });
    g.set_guasto(guasto);
    let libero = LAVORO.with_borrow(|l| l.ora.is_none());
    if serve && guasto == 0 && libero {
        inizia(app, foto.clone(), s, metodo, guardata);
    }
    let sua = LAVORO.with_borrow(|l| l.ora.as_ref().is_some_and(|(p, ..)| *p == foto));
    g.set_lavora(sua && serve);
}

/// What of `foto` is being looked at, in parts of its sides: the middle of the view when it is
/// zoomed, what the loupe shows otherwise.
fn guardata(s: &crate::sviluppo::Stato, foto: &kroma_motore::Foto) -> (f64, f64) {
    let (x, y) = s
        .vista
        .as_ref()
        .map_or_else(|| s.lente.centro(), |v| (v.cx, v.cy));
    let p = kroma_motore::inquadratura::Inquadratura::nuova(foto, &s.impostazioni).a_sorgente(x, y);
    (p.x, p.y)
}

fn inizia(app: &MainWindow, foto: PathBuf, s: DevelopSettings, metodo: Metodo, (x, y): (f64, f64)) {
    let a = Arc::new(Avanzamento::da(x, y));
    let g = app.global::<Pulito>();
    g.set_quanto(0.0);
    g.set_manca(0);
    g.set_parte(false);
    let weak = app.as_weak();
    LAVORO.with_borrow_mut(|l| {
        l.ora = Some((foto.clone(), metodo, a.clone()));
        let (w, a) = (weak.clone(), a.clone());
        l.orologio.start(
            TimerMode::Repeated,
            std::time::Duration::from_millis(120),
            move || {
                let Some(app) = w.upgrade() else { return };
                let g = app.global::<Pulito>();
                g.set_quanto(a.quanto());
                g.set_manca(a.manca().map_or(0, |t| t.as_secs() as i32));
                if a.parte() && !g.get_parte() {
                    // The part being looked at shows now.
                    g.set_parte(true);
                    let s = STATO.with_borrow(|s| s.impostazioni.clone());
                    crate::sviluppo::ridecodifica(&app, &s);
                }
            },
        );
    });
    std::thread::spawn(move || {
        let esito = pulito::fai(&foto, &s, &a);
        let _ = weak.upgrade_in_event_loop(move |app| {
            LAVORO.with_borrow_mut(|l| {
                l.orologio.stop();
                l.ora = None;
                match esito {
                    Ok(()) => crate::aptica::vibra(crate::ui::TipoAptico::Conferma),
                    Err(Errore::Fermata) => {}
                    Err(e) => {
                        avviso!("cannot clean {}: {e}", foto.display());
                        l.guasta = Some((foto, metodo, e));
                    }
                }
            });
            aggiorna(&app);
            app.window().request_redraw();
        });
    });
}
