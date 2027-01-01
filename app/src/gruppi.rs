//! The groups that start from the photo itself: automatic light, colours changed on their own,
//! perspective, and what the background blur keeps sharp.

use crate::pannello::{cambiate, come_controllo};
use crate::sviluppo::STATO;
use crate::ui::{Controllo, Gruppi, MainWindow, Pannello, TintaDati, TipoAptico};
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::{
    DevelopSettings, Foto, automatico,
    develop::{Iris, PointColor, SegMask},
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The chosen colour's controls: `punto.` stands for it in the panel.
const PUNTO: [&str; 8] = [
    "hueShift", "satShift", "lumShift", "variance", "range", "hueRange", "satRange", "lumRange",
];

/// The perspective correction that goes by the lines drawn on the photo.
const LINEE: usize = 5;
/// Counts the searches for lines, so that an older one cannot undo a newer choice.
static GIRO_LINEE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static SCELTA: Cell<usize> = const { Cell::new(0) };
    /// The colour the field was painted for.
    static PIANO: Cell<Option<[f64; 3]>> = const { Cell::new(None) };
    /// The map whose distances the panel shows.
    static CAMPO: RefCell<Option<SegMask>> = const { RefCell::new(None) };
}

/// The engine's name of a control of the chosen colour; `None` for any other control.
pub fn vero(id: &str) -> Option<String> {
    if let Some(v) = crate::livelli::vero(id) {
        return Some(v);
    }
    let campo = id.strip_prefix("punto.")?;
    Some(format!("pointColor.{}.{campo}", SCELTA.get()))
}

pub fn avvia(app: &MainWindow) {
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Gruppi>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_scegli_tinta, |app, i| {
        SCELTA.set(i.max(0) as usize);
        aggiorna(&app);
    });
    collega!(on_togli_tinta, |app, i| togli(&app, i.max(0) as usize));
    collega!(on_raddrizza_come, |app, i| raddrizza(
        &app,
        i.max(0) as usize
    ));
    collega!(on_mostra_sdr, |app, v| {
        crate::sviluppo::VEDI_SDR.store(v, std::sync::atomic::Ordering::Relaxed);
        app.global::<Gruppi>().set_vedi_sdr(v);
        app.window().request_redraw();
    });
    collega!(on_metti_fuoco, |app, i| fuoco(&app, i.max(0) as usize));
    collega!(on_sposta_fuoco, |app, x, y| sposta(&app, x, y));
    collega!(on_scegli_iride, |app, i| {
        let iride = Iris::ALL.get(i.max(0) as usize).copied();
        STATO.with_borrow_mut(|st| {
            st.impostazioni.lens_blur.iris = iride.unwrap_or_default();
        });
        cambiate(&app);
    });
    collega!(on_mostra_mappa, |app, v| {
        app.global::<Gruppi>().set_mappa_aperta(v);
        aggiorna(&app);
    });
    let weak = app.as_weak();
    app.global::<Pannello>().on_tono_auto(move || {
        if let Some(app) = weak.upgrade() {
            sul_fondo(&app, automatico::tono, |s, n| {
                s.light = n.light;
                s.color = n.color;
                s.bw_mix = n.bw_mix;
                true
            });
        }
    });
}

/// Works `f` out on the open photo off the UI thread, then takes from it what `prendi` says,
/// unless another photo was opened in between or it says that it is no longer wanted.
fn sul_fondo<R: Into<Esito>>(
    app: &MainWindow,
    f: impl FnOnce(&mut DevelopSettings, &Foto) -> R + Send + 'static,
    prendi: impl FnOnce(&mut DevelopSettings, DevelopSettings) -> bool + Send + 'static,
) {
    let Some((foto, mut s)) =
        STATO.with_borrow(|st| Some((st.foto.clone()?, st.impostazioni.clone())))
    else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito: Esito = f(&mut s, &foto).into();
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.global::<Gruppi>().set_cerca_linee(false);
            let ancora = STATO.with_borrow_mut(|st| {
                let ancora = st.foto.as_ref().is_some_and(|f| Arc::ptr_eq(f, &foto));
                ancora && prendi(&mut st.impostazioni, s)
            });
            if ancora {
                app.global::<Gruppi>().set_senza_linee(!esito.0);
                crate::aptica::vibra(TipoAptico::Conferma);
                cambiate(&app);
            }
        });
    });
}

/// Whether there was something to go by.
struct Esito(bool);
impl From<()> for Esito {
    fn from((): ()) -> Self {
        Self(true)
    }
}
impl From<bool> for Esito {
    fn from(b: bool) -> Self {
        Self(b)
    }
}

/// Another photo is open.
pub fn nuova_foto(app: &MainWindow) {
    SCELTA.set(0);
    PIANO.set(None);
    crate::livelli::nuova_foto();
    let g = app.global::<Gruppi>();
    g.set_senza_linee(false);
    g.set_cerca_linee(false);
}

/// Shows the groups as the photo's settings have them.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Gruppi>();
    let sep = crate::pannello::separatore_di(app);
    STATO.with_borrow(|st| {
        let Some(foto) = st.foto.as_ref() else { return };
        let s = &st.impostazioni;
        // The picked colours.
        let tinte: Vec<TintaDati> = s
            .point_colors
            .iter()
            .map(|p| TintaDati {
                prima: colore(automatico::tinta(p, false)),
                dopo: colore(automatico::tinta(p, true)),
            })
            .collect();
        SCELTA.set(SCELTA.get().min(tinte.len().saturating_sub(1)));
        let i = SCELTA.get();
        if g.get_tinte().iter().ne(tinte.iter().cloned()) {
            g.set_tinte(ModelRc::new(VecModel::from(tinte)));
        }
        let scelto = s.point_colors.get(i);
        g.set_tinta(if scelto.is_some() { i as i32 } else { -1 });
        let punto: Vec<Controllo> = scelto
            .map(|_| {
                PUNTO
                    .iter()
                    .filter_map(|campo| {
                        let id = format!("pointColor.{i}.{campo}");
                        let spec = kroma_motore::specifica(foto, &id)?;
                        let v = kroma_motore::valore(s, foto, &id)?;
                        Some(Controllo {
                            id: format!("punto.{campo}").into(),
                            ..come_controllo(&spec, v, &sep)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let righe = g.get_punto();
        if righe.row_count() == punto.len() {
            for (j, c) in punto.into_iter().enumerate() {
                if righe.row_data(j).as_ref() != Some(&c) {
                    righe.set_row_data(j, c);
                }
            }
        } else {
            g.set_punto(ModelRc::new(VecModel::from(punto)));
        }
        if let Some(p) = scelto {
            let di = [p.lum, p.chroma, p.hue];
            if PIANO.get() != Some(di) {
                PIANO.set(Some(di));
                g.set_piano(piano(p));
            }
        }
        g.set_guide(automatico::quante_guide(s) as i32);
        g.set_schermo_hdr(crate::sviluppo::HDR.load(std::sync::atomic::Ordering::Relaxed));
        g.set_raddrizza(automatico::raddrizzata(s) as i32);
        let fuoco = automatico::fuoco(s);
        // (while the distances are being measured the choice is made already)
        g.set_fuoco(if g.get_soggetto() == 3 {
            0
        } else {
            fuoco as i32
        });
        let iride = Iris::ALL.iter().position(|i| *i == s.lens_blur.iris);
        g.set_iride(iride.unwrap_or(0) as i32);
        profondita(app, &g, s, foto);
        if let Some((x, y, rx, ry)) = automatico::dove_fuoco(s, foto) {
            // In the zoomed view too: the small photo shows the whole of it.
            g.set_fuoco_x(x as f32);
            g.set_fuoco_y(y as f32);
            g.set_fuoco_rx(rx as f32);
            g.set_fuoco_ry(ry as f32);
        }
    });
}

/// Bars the distances are shown with.
const BARRE: usize = 44;

/// The distances of the photo, and their map when it is looked at.
fn profondita(app: &MainWindow, g: &Gruppi<'_>, s: &DevelopSettings, foto: &Foto) {
    let mappa = &s.lens_blur.depth;
    CAMPO.with_borrow_mut(|c| {
        if c != mappa {
            c.clone_from(mappa);
            let b = kroma_motore::sfocatura::distanze(s.lens_blur.depth.as_ref(), BARRE);
            g.set_campo(ModelRc::new(VecModel::from(b)));
        }
    });
    if !g.get_mappa_aperta() || mappa.is_none() {
        return;
    }
    let p = app.global::<Pannello>().get_anteprima().size();
    let (w, h) = (p.width.max(1) as usize, p.height.max(1) as usize);
    let (w, h) = (320, (320 * h / w).clamp(1, 960));
    if let Some(i) = kroma_motore::sfocatura::veduta(s, foto, w, h) {
        g.set_mappa(slint::Image::from_rgba8(
            slint::SharedPixelBuffer::clone_from_slice(i.data.as_flattened(), w as u32, h as u32),
        ));
    }
}

fn colore([r, g, b]: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

/// The hues around a colour: its hue shift across, its saturation up.
fn piano(p: &PointColor) -> slint::Image {
    const W: u32 = 128;
    const H: u32 = 64;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(W, H);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % W, i as u32 / W);
        let c = automatico::tinta(
            &PointColor {
                hue_shift: f64::from(x) / f64::from(W - 1) * 200.0 - 100.0,
                sat_shift: 100.0 - f64::from(y) / f64::from(H - 1) * 200.0,
                lum_shift: 0.0,
                ..*p
            },
            true,
        );
        *px = slint::Rgba8Pixel::new(c[0], c[1], c[2], 255);
    }
    slint::Image::from_rgba8(buf)
}

/// The eyedropper took the colour at (`x`, `y`) of the photo.
pub fn pizzica(app: &MainWindow, x: f64, y: f64) {
    let preso = STATO.with_borrow_mut(|st| {
        let foto = st.foto.clone()?;
        automatico::pizzica(&mut st.impostazioni, &foto, x, y)
    });
    if let Some(i) = preso {
        SCELTA.set(i);
        cambiate(app);
    }
}

fn togli(app: &MainWindow, i: usize) {
    STATO.with_borrow_mut(|st| {
        if i < st.impostazioni.point_colors.len() {
            st.impostazioni.point_colors.remove(i);
        }
    });
    cambiate(app);
}

fn raddrizza(app: &MainWindow, modo: usize) {
    let g = app.global::<Gruppi>();
    if modo == LINEE {
        // Drawn on the photo, with a tool of their own.
        crate::tela::apri(app, crate::tela::GUIDE);
        return;
    }
    g.set_senza_linee(false);
    // Shown at once: the lines take a moment to find.
    g.set_raddrizza(modo as i32);
    g.set_cerca_linee(modo > 0);
    // Another choice may come while the lines are looked for: only the last one counts.
    let giro = GIRO_LINEE.fetch_add(1, Ordering::Relaxed) + 1;
    sul_fondo(
        app,
        move |s, foto| automatico::raddrizza(s, foto, modo),
        move |s, n| {
            if GIRO_LINEE.load(Ordering::Relaxed) != giro {
                return false;
            }
            s.geometry.upright = n.geometry.upright;
            s.geometry.upright_transform = n.geometry.upright_transform;
            // Straightened, the photo leaves empty corners: they are cut away.
            s.geometry.constrain_crop |= modo > 0;
            true
        },
    );
}

/// Keeps a shape in focus, or the subject once it is found.
fn fuoco(app: &MainWindow, su: usize) {
    STATO.with_borrow_mut(|st| automatico::metti_fuoco(&mut st.impostazioni, su));
    accendi();
    match su {
        0 => distanza(app, None),
        1 => soggetto(app),
        _ => crate::maschere::smetti(app),
    }
    cambiate(app);
}

/// Choosing what stays sharp asks for a blur: some of it, when there is none.
fn accendi() {
    STATO.with_borrow_mut(|st| {
        let b = &mut st.impostazioni.lens_blur;
        if b.amount <= 0.0 {
            b.amount = 40.0;
        }
        b.enabled = true;
    });
}

/// Nothing to keep in focus yet, and something is being looked for: until then the photo stays as
/// it is, not blurred around a guess.
pub fn in_attesa(app: &MainWindow, s: &mut kroma_motore::DevelopSettings) {
    let b = &mut s.lens_blur;
    if b.enabled
        && b.depth.is_none()
        && b.focus_mask.is_none()
        && matches!(app.global::<Gruppi>().get_soggetto(), 1 | 3)
    {
        b.enabled = false;
    }
}

/// Measures how far everything is, and puts in focus the subject, or what is at `dove` of the shown
/// picture.
pub fn distanza(app: &MainWindow, dove: Option<(f32, f32)>) {
    crate::maschere::cerca(
        app,
        11,
        |f| f(Ricerca::Sfocatura).and_then(Trovato::impostazioni),
        move |app, s| {
            let Some(n) = s else { return };
            let misurata = n.lens_blur.depth.is_some();
            let trovato = misurata || n.lens_blur.focus_mask.is_some();
            app.global::<Gruppi>()
                .set_soggetto(if trovato { 0 } else { 2 });
            STATO.with_borrow_mut(|st| {
                let s = &mut st.impostazioni;
                if misurata {
                    automatico::lascia(s);
                    let (b, n) = (&mut s.lens_blur, n.lens_blur);
                    (b.depth, b.shape, b.area) = (n.depth, n.shape, n.area);
                    (b.focal_distance, b.focal_range) = (n.focal_distance, n.focal_range);
                    if let (Some((x, y)), Some(foto)) = (dove, &st.foto) {
                        kroma_motore::sfocatura::a_fuoco(s, foto, f64::from(x), f64::from(y));
                    }
                } else if let Some(c) = n.lens_blur.focus_mask.and_then(|id| {
                    let m = n.masks.iter().find(|m| m.id == id)?;
                    m.components.first().map(|c| c.shape.clone())
                }) {
                    // As flat as a wall: what is in front of it is cut out.
                    automatico::fuoco_su(s, c);
                }
            });
            cambiate(app);
        },
    );
    app.global::<Gruppi>().set_soggetto(3);
}

/// Looks for the subject and keeps it sharp. It becomes one of the photo's masks: there it can
/// be corrected with the brush.
pub fn soggetto(app: &MainWindow) {
    crate::maschere::cerca(
        app,
        10,
        |f| {
            f(Ricerca::Maschera(
                kroma_motore::intelligenti::Cosa::Soggetto,
            ))?
            .forma()
        },
        |app, forma| {
            let nessuno = if forma.is_none() { 2 } else { 0 };
            app.global::<Gruppi>().set_soggetto(nessuno);
            if let Some(forma) = forma {
                STATO.with_borrow_mut(|st| automatico::fuoco_su(&mut st.impostazioni, forma));
                cambiate(app);
            }
        },
    );
    app.global::<Gruppi>().set_soggetto(1);
}

/// Puts in focus what is at (`x`, `y`) of the shown picture.
pub fn sposta(app: &MainWindow, x: f32, y: f32) {
    if app.global::<Gruppi>().get_fuoco() == 0 {
        accendi();
        let fatto = STATO.with_borrow_mut(|st| {
            let Some(foto) = st.foto.clone() else {
                return true;
            };
            let (x, y) = (f64::from(x), f64::from(y));
            kroma_motore::sfocatura::a_fuoco(&mut st.impostazioni, &foto, x, y)
        });
        if !fatto {
            distanza(app, Some((x, y)));
        }
        cambiate(app);
        return;
    }
    STATO.with_borrow_mut(|st| {
        if let Some(foto) = st.foto.clone() {
            automatico::fuoco_qui(&mut st.impostazioni, &foto, f64::from(x), f64::from(y));
        }
    });
    accendi();
    crate::maschere::smetti(app);
    cambiate(app);
}
