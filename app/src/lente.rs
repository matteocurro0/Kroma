//! The loupe of the detail group: a square of the photo at 100 %, developed with the current
//! settings by a worker of its own, so it never delays the preview.

use crate::sviluppo::{STATO, in_immagine};
use crate::trattenute::Posto;
use crate::ui::{MainWindow, Pannello};
use kroma_motore::{DevelopSettings, Finestra, Foto, StageCache};
use slint::ComponentHandle;
use std::sync::{Arc, mpsc};

/// The loupe's state for the open photo.
pub struct Lente {
    /// What it looks at, fractions of the developed photo.
    cx: f64,
    cy: f64,
    cache: Arc<StageCache>,
    inviato: Option<(DevelopSettings, Finestra)>,
    /// How many pictures were asked of the computer, and which one is shown.
    chiesta: u64,
    giunta: u64,
}

impl Lente {
    /// What it looks at, in parts of the developed photo's sides.
    pub fn centro(&self) -> (f64, f64) {
        (self.cx, self.cy)
    }
}

impl Default for Lente {
    fn default() -> Self {
        Self {
            cx: 0.5,
            cy: 0.5,
            cache: Arc::new(StageCache::default()),
            inviato: None,
            chiesta: 0,
            giunta: 0,
        }
    }
}

impl Lente {
    /// Whether the computer's picture, the better one, is the one shown.
    fn dal_computer(&self) -> bool {
        self.giunta > 0 && self.giunta == self.chiesta
    }

    /// The photo changed under the same settings: its picture is asked for anew, where it was.
    pub fn rifai(&mut self) {
        self.cache = Arc::new(StageCache::default());
        self.inviato = None;
    }
}

struct Lavoro {
    foto: Arc<Foto>,
    impostazioni: DevelopSettings,
    finestra: Finestra,
    cache: Arc<StageCache>,
}

thread_local! {
    static LAVORI: std::cell::RefCell<Option<mpsc::Sender<Lavoro>>> =
        const { std::cell::RefCell::new(None) };
}

/// Starts the loupe's worker.
pub fn avvia(app: &MainWindow) {
    let (tx, rx) = mpsc::channel::<Lavoro>();
    let weak = app.as_weak();
    let partito = std::thread::Builder::new()
        .name("kroma-lente".into())
        .spawn(move || {
            while let Ok(mut l) = rx.recv() {
                while let Ok(nuovo) = rx.try_recv() {
                    l = nuovo;
                }
                let (intero, f) = l.finestra;
                let r =
                    kroma_motore::sviluppa_finestra(&l.foto, &l.impostazioni, intero, f, &l.cache);
                let foto = l.foto;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let img = STATO.with_borrow(|s| {
                        // Still this photo?
                        s.piena
                            .as_ref()
                            .is_some_and(|p| Arc::ptr_eq(p, &foto) && !s.lente.dal_computer())
                            .then(|| {
                                let (img, texture) = in_immagine(s.gpu(), r);
                                s.posa(Posto::Lente, texture.as_ref());
                                img
                            })
                            .flatten()
                    });
                    if let Some(img) = img {
                        let g = app.global::<Pannello>();
                        g.set_lente(img);
                        g.set_lente_pronta(true);
                    }
                });
            }
        });
    match partito {
        Ok(_) => LAVORI.set(Some(tx)),
        Err(e) => avviso!("no loupe: {e}"),
    }
}

/// Asks the computer, which has the photo whole, for the loupe's picture.
fn chiedi_lontano(foto: &Arc<Foto>, s: &DevelopSettings, f: Finestra, n: u64) {
    let percorso = foto.percorso.clone();
    crate::lontano::sviluppa(crate::lontano::Chiesta {
        foto: percorso.clone(),
        impostazioni: s.clone(),
        misura: (f.1.2, f.1.3),
        finestra: Some(f),
        sopra: kroma_motore::Sopra::default(),
        hdr: false,
        lente: true,
        poi: Box::new(move |mut immagine, _, _| {
            let istogramma = kroma_motore::trasmetti::istogramma(&immagine, None);
            kroma_motore::schermo::adatta(&mut immagine);
            crate::dispositivi::sulla_finestra(move |app| {
                let img = STATO.with_borrow_mut(|st| {
                    let sua = st.foto.as_ref().is_some_and(|f| f.percorso == percorso);
                    if !sua || st.lente.chiesta != n {
                        return None;
                    }
                    st.lente.giunta = n;
                    let r = kroma_motore::Risultato::Pixel {
                        immagine,
                        istogramma,
                    };
                    let (img, texture) = in_immagine(st.gpu(), r);
                    st.posa(Posto::Lente, texture.as_ref());
                    img
                });
                if let Some(img) = img {
                    let g = app.global::<Pannello>();
                    g.set_lente(img);
                    g.set_lente_pronta(true);
                }
            });
        }),
    });
}

/// Before each frame: asks for the loupe's picture when it is open and something changed.
pub fn richiedi(app: &MainWindow, impostazioni: &DevelopSettings) {
    let g = app.global::<Pannello>();
    if !g.get_lente_aperta() {
        return;
    }
    let lato = (g.get_lente_lato() * app.window().scale_factor()).round() as u32;
    if lato < 16 {
        return;
    }
    let manca = STATO.with_borrow_mut(|s| {
        let Some(foto) = s.piena.clone() else {
            return s.foto.is_some();
        };
        let (pw, ph) = kroma_motore::dimensioni_piene(&foto, impostazioni);
        let intero = (pw.max(1.0) as u32, ph.max(1.0) as u32);
        let (w, h) = (lato.min(intero.0), lato.min(intero.1));
        let dove = |c: f64, tutto: u32, parte: u32| {
            ((c * f64::from(tutto)) as i64 - i64::from(parte) / 2)
                .clamp(0, i64::from(tutto - parte)) as u32
        };
        let l = &mut s.lente;
        let finestra = (
            intero,
            (dove(l.cx, intero.0, w), dove(l.cy, intero.1, h), w, h),
        );
        if l.inviato
            .as_ref()
            .is_some_and(|(i, f)| i == impostazioni && *f == finestra)
        {
            return false;
        }
        l.inviato = Some((impostazioni.clone(), finestra));
        l.giunta = 0;
        if crate::lontano::sviluppa_lui(&foto.percorso, impostazioni) {
            l.chiesta += 1;
            chiedi_lontano(&foto, impostazioni, finestra, l.chiesta);
        }
        LAVORI.with_borrow(|tx| {
            if let Some(tx) = tx {
                let _ = tx.send(Lavoro {
                    foto,
                    impostazioni: impostazioni.clone(),
                    finestra,
                    cache: l.cache.clone(),
                });
            }
        });
        false
    });
    if manca {
        g.set_lente_pronta(false);
        crate::zoom::carica_piena(app);
    }
}

/// The glass was dragged by (`dx`, `dy`) logical pixels: the photo follows the pointer.
pub fn muovi(app: &MainWindow, dx: f32, dy: f32) {
    let scala = f64::from(app.window().scale_factor());
    STATO.with_borrow_mut(|s| {
        let Some((_, (intero, (_, _, w, h)))) = s.lente.inviato else {
            return;
        };
        let nuovo = |c: f64, d: f32, tutto: u32, parte: u32| {
            let t = f64::from(tutto);
            // Never past the edge, or the way back would start with nothing moving.
            let m = (f64::from(parte) / 2.0 / t).min(0.5);
            (c - f64::from(d) * scala / t).clamp(m, 1.0 - m)
        };
        s.lente.cx = nuovo(s.lente.cx, dx, intero.0, w);
        s.lente.cy = nuovo(s.lente.cy, dy, intero.1, h);
    });
    app.window().request_redraw();
}

/// Looks at the middle of the photo again.
pub fn centra(app: &MainWindow) {
    STATO.with_borrow_mut(|s| (s.lente.cx, s.lente.cy) = (0.5, 0.5));
    app.window().request_redraw();
}
