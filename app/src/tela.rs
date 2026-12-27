//! What the tools that work on the photo itself share (retouching, masks): which one is open,
//! the pointer's positions on the whole picture, and the outlines drawn over it.
//!
//! Slint sends the pointer in fractions of what is shown and draws the outlines it is given;
//! where things are is decided here.

use crate::sviluppo::{STATO, Stato};
use crate::ui::{MainWindow, PuntoTela, SegnoTela, Tela, TipoAptico};
use kroma_motore::inquadratura::Inquadratura;
use kroma_motore::{DevelopSettings, Foto};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// The tools, as `Tela.strumento` numbers them.
pub const NESSUNO: i32 = 0;
pub const MACCHIE: i32 = 1;
pub const MASCHERE: i32 = 2;
pub const GUIDE: i32 = 3;

/// A pointer event.
#[derive(Clone, Copy, Debug)]
pub struct Colpo {
    /// Alt is held: the brush erases.
    pub alt: bool,
    /// Where, in fractions of the whole picture (it may be outside, dragging).
    pub x: f64,
    pub y: f64,
    /// How near is on something, as a fraction of the picture's width.
    pub presa: f64,
}

/// The pointer's shape over the photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Puntatore {
    /// The brush's ring.
    Punta = 0,
    Sposta = 1,
    Misura = 2,
    /// Something is about to be drawn or picked.
    Mira = 3,
    /// Nothing to do here.
    Niente = 4,
}

/// What an outline stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tratto {
    /// Something not chosen.
    Altro = 0,
    /// The chosen thing.
    Scelto = 1,
    /// Where it takes from.
    Sorgente = 2,
    /// A line between things.
    Filo = 3,
}

const TRATTI: usize = 4;

/// Units of the overlay's view box across what is shown.
const UNITA: f64 = 10_000.0;

/// The part of the picture shown: x, y, width and height as fractions.
type Parte = (f64, f64, f64, f64);

/// The outlines being drawn. Points are fractions of the whole picture, lengths fractions of its
/// width.
pub struct Disegno {
    vie: [String; TRATTI],
    punti: Vec<PuntoTela>,
    parte: Parte,
    aspetto: f64,
}

impl Disegno {
    fn nuovo(parte: Parte, aspetto: f64) -> Self {
        Self {
            vie: Default::default(),
            punti: Vec::new(),
            parte,
            aspetto,
        }
    }

    fn posto(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (px, py, pw, _) = self.parte;
        (UNITA * (x - px) / pw, UNITA * (y - py) / self.aspetto / pw)
    }

    fn lungo(&self, r: f64) -> f64 {
        UNITA * r / self.parte.2
    }

    /// The outline of a round brush of radius `r` passed over `punti`.
    pub fn contorno(&mut self, tratto: Tratto, punti: &[(f64, f64)], r: f64) {
        let v: Vec<_> = punti.iter().map(|&p| self.posto(p)).collect();
        let r = self.lungo(r).max(1.0);
        let via = &mut self.vie[tratto as usize];
        match v[..] {
            [] => {}
            [(x, y)] => cerchio(via, x, y, r),
            _ => sagoma(via, &v, r),
        }
    }

    /// A line from the edge of the circle at `da` to that of the one at `a`, both of radius `r`.
    pub fn freccia(&mut self, da: (f64, f64), a: (f64, f64), r: f64) {
        let ((x0, y0), (x1, y1)) = (self.posto(da), self.posto(a));
        let r = self.lungo(r);
        let d = (x1 - x0).hypot(y1 - y0);
        if d > 2.0 * r {
            let (ux, uy) = ((x1 - x0) / d * r, (y1 - y0) / d * r);
            let _ = write!(
                self.vie[Tratto::Filo as usize],
                "M{:.1} {:.1}L{:.1} {:.1}",
                x0 + ux,
                y0 + uy,
                x1 - ux,
                y1 - uy
            );
        }
    }
}

impl Disegno {
    /// A line through `punti`.
    pub fn linea(&mut self, tratto: Tratto, punti: impl IntoIterator<Item = (f64, f64)>) {
        for (i, p) in punti.into_iter().enumerate() {
            // Far outside the view it only has to go the right way.
            let (x, y) = self.posto(p);
            let lim = |v: f64| v.clamp(-20.0 * UNITA, 20.0 * UNITA);
            let _ = write!(
                self.vie[tratto as usize],
                "{}{:.1} {:.1}",
                if i == 0 { 'M' } else { 'L' },
                lim(x),
                lim(y)
            );
        }
    }

    /// Something to hold.
    pub fn punto(&mut self, p: (f64, f64), scelto: bool) {
        let (px, py, pw, ph) = self.parte;
        self.punti.push(PuntoTela {
            px: ((p.0 - px) / pw) as f32,
            py: ((p.1 - py) / ph) as f32,
            scelto,
        });
    }
}

fn cerchio(via: &mut String, x: f64, y: f64, r: f64) {
    let _ = write!(
        via,
        "M{:.1} {y:.1}A{r:.1} {r:.1} 0 1 0 {:.1} {y:.1}A{r:.1} {r:.1} 0 1 0 {:.1} {y:.1}Z",
        x - r,
        x + r,
        x - r
    );
}

/// How far `p` is from the segment `a`–`b`.
fn dal_segmento(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t =
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// The line `r` away from a painted path, traced on a grid (marching squares): it stays one clean
/// outline however the path crosses itself.
fn sagoma(via: &mut String, v: &[(f64, f64)], r: f64) {
    let lim = |f: fn(&(f64, f64)) -> f64| {
        v.iter()
            .map(f)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), k| {
                (a.min(k), b.max(k))
            })
    };
    let ((x0, x1), (y0, y1)) = (lim(|p| p.0), lim(|p| p.1));
    let lato = (r / 7.0).max((x1 - x0 + 2.4 * r).max(y1 - y0 + 2.4 * r) / 180.0);
    let (ox, oy) = (x0 - 1.2 * r, y0 - 1.2 * r);
    let nx = ((x1 - x0 + 2.4 * r) / lato).ceil() as usize + 1;
    let ny = ((y1 - y0 + 2.4 * r) / lato).ceil() as usize + 1;
    let mut d = vec![f64::INFINITY; nx * ny];
    for s in v.windows(2) {
        // Only the nodes the segment can reach.
        let da =
            |a: f64, b: f64, o: f64| ((a.min(b) - 2.0 * r - o) / lato).floor().max(0.0) as usize;
        let fino = |a: f64, b: f64, o: f64, n: usize| {
            (((a.max(b) + 2.0 * r - o) / lato).ceil().max(0.0) as usize).min(n - 1)
        };
        for j in da(s[0].1, s[1].1, oy)..=fino(s[0].1, s[1].1, oy, ny) {
            for i in da(s[0].0, s[1].0, ox)..=fino(s[0].0, s[1].0, ox, nx) {
                let p = (ox + i as f64 * lato, oy + j as f64 * lato);
                let k = &mut d[j * nx + i];
                *k = k.min(dal_segmento(p, s[0], s[1]) - r);
            }
        }
    }
    // Far nodes only need a sign.
    d.iter_mut().for_each(|k| *k = k.min(r));
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (a, b) = (d[j * nx + i], d[j * nx + i + 1]);
            let (c, e) = (d[(j + 1) * nx + i], d[(j + 1) * nx + i + 1]);
            let (x, y) = (ox + i as f64 * lato, oy + j as f64 * lato);
            let t = |p: f64, q: f64| p / (p - q);
            let mut tagli = Vec::with_capacity(4);
            if (a < 0.0) != (b < 0.0) {
                tagli.push((x + t(a, b) * lato, y));
            }
            if (b < 0.0) != (e < 0.0) {
                tagli.push((x + lato, y + t(b, e) * lato));
            }
            if (c < 0.0) != (e < 0.0) {
                tagli.push((x + t(c, e) * lato, y + lato));
            }
            if (a < 0.0) != (c < 0.0) {
                tagli.push((x, y + t(a, c) * lato));
            }
            for s in tagli.as_chunks::<2>().0 {
                let _ = write!(
                    via,
                    "M{:.1} {:.1}L{:.1} {:.1}",
                    s[0].0, s[0].1, s[1].0, s[1].1
                );
            }
        }
    }
}

/// What the framing depends on, for the photo it was made for.
type Chiave = (
    Arc<Foto>,
    kroma_motore::develop::Crop,
    kroma_motore::develop::Geometry,
    kroma_motore::develop::Optics,
    kroma_motore::macchie::Orientation,
);

thread_local! {
    static CORNICE: RefCell<Option<(Chiave, Rc<Inquadratura>)>> = const { RefCell::new(None) };
    /// A drag of the photo, and where it last was.
    static TRASCINA: Cell<bool> = const { Cell::new(false) };
    /// When a tool was last pressed on the photo, and the settings before it.
    static PRIMA: RefCell<Option<(Instant, DevelopSettings)>> = const { RefCell::new(None) };
}

/// How the open photo is framed, made again only when something it depends on changes.
pub fn cornice(s: &Stato) -> Option<Rc<Inquadratura>> {
    let foto = s.foto.as_ref()?;
    let i: &DevelopSettings = &s.impostazioni;
    CORNICE.with_borrow_mut(|c| {
        if let Some((k, q)) = c
            && Arc::ptr_eq(&k.0, foto)
            && k.1 == i.crop
            && k.2 == i.geometry
            && k.3 == i.optics
            && k.4 == i.orientation
        {
            return Some(q.clone());
        }
        let q = Rc::new(Inquadratura::nuova(foto, i));
        *c = Some((
            (
                foto.clone(),
                i.crop,
                i.geometry.clone(),
                i.optics,
                i.orientation,
            ),
            q.clone(),
        ));
        Some(q)
    })
}

/// [`cornice`] of the photo now open.
pub fn inquadratura() -> Option<Rc<Inquadratura>> {
    STATO.with_borrow(cornice)
}

/// Pixels of the photo's long edge where the whole developed picture is `intera` wide.
pub fn lungo_mostrato(s: &Stato, intera: f64) -> f64 {
    cornice(s).map_or(intera, |q| q.larghezza(1.0) * intera)
}

/// Opens a tool, or closes the one open.
pub fn apri(app: &MainWindow, strumento: i32) {
    let g = app.global::<Tela>();
    let prima = g.get_strumento();
    let nuovo = if prima == strumento {
        NESSUNO
    } else {
        strumento
    };
    if nuovo != NESSUNO {
        if app.get_ritaglio_attivo() {
            crate::ritaglio::commuta(app, false);
        }
        app.global::<crate::ui::Pannello>().set_contagocce(0);
        app.set_prima_dopo(false);
        app.set_solo_foto(false);
        g.set_nascosti(false);
    }
    g.set_strumento(nuovo);
    crate::maschere::inizia(app);
    if nuovo == MACCHIE {
        crate::macchie::inizia(app);
    }
    if nuovo == GUIDE {
        crate::guide::inizia(app);
    }
    crate::sviluppo::polvere_cambiata(app);
    ridisegna(app);
    app.window().request_redraw();
}

/// Closes whichever tool is open (another photo, the crop tool).
pub fn chiudi(app: &MainWindow) {
    let s = app.global::<Tela>().get_strumento();
    if s != NESSUNO {
        apri(app, s);
    }
}

/// The photo or its settings changed under the tools (undo, paste, reset).
pub fn aggiorna(app: &MainWindow) {
    match app.global::<Tela>().get_strumento() {
        MACCHIE => crate::macchie::aggiorna(app),
        GUIDE => crate::guide::aggiorna(app),
        MASCHERE => crate::maschere::aggiorna(app),
        _ => {}
    }
}

/// The brush's ring: radius in long edges, feather 0…100.
pub fn punta(app: &MainWindow, misura: f64, sfumatura: f64) {
    let raggio = STATO
        .with_borrow(|s| cornice(s).map_or(0.0, |q| q.larghezza(misura) / s.parte_mostrata().2));
    let g = app.global::<Tela>();
    g.set_raggio(raggio as f32);
    g.set_raggio_dentro((raggio * (1.0 - sfumatura / 100.0)) as f32);
}

/// A second finger landed: the first was not painting but about to zoom, so the dab it left goes.
pub fn era_un_pizzico(app: &MainWindow) {
    let Some((quando, prima)) = PRIMA.take() else {
        return;
    };
    if quando.elapsed() > std::time::Duration::from_millis(400)
        || app.global::<Tela>().get_strumento() == NESSUNO
    {
        return;
    }
    let cambiata = STATO.with_borrow_mut(|s| {
        let cambiata = s.impostazioni != prima;
        s.impostazioni = prima;
        cambiata
    });
    if cambiata {
        aggiorna(app);
        ridisegna(app);
        app.window().request_redraw();
    }
}

/// The view moved over the photo: the outlines and the brush follow it.
pub fn vista_mossa(app: &MainWindow) {
    match app.global::<Tela>().get_strumento() {
        NESSUNO => {}
        MACCHIE => {
            crate::macchie::ripunta(app);
            ridisegna(app);
        }
        MASCHERE => {
            crate::maschere::ripunta(app);
            ridisegna(app);
        }
        _ => ridisegna(app),
    }
}

/// Draws the open tool's outlines over the photo.
pub fn ridisegna(app: &MainWindow) {
    let g = app.global::<Tela>();
    let strumento = g.get_strumento();
    if strumento == NESSUNO {
        g.set_segni(ModelRc::default());
        g.set_punti(ModelRc::default());
        return;
    }
    let Some((q, parte)) = STATO.with_borrow(|s| Some((cornice(s)?, s.parte_mostrata()))) else {
        return;
    };
    let mut d = Disegno::nuovo(parte, q.aspetto());
    match strumento {
        MACCHIE if crate::cancella::attiva(app) => crate::cancella::disegna(&mut d, &q),
        MACCHIE if crate::occhi::attivi(app) => crate::occhi::disegna(&mut d, &q),
        MACCHIE => crate::macchie::disegna(&mut d, &q),
        GUIDE => crate::guide::disegna(&mut d, &q),
        _ => crate::maschere::disegna(&mut d, &q, presa(app, parte.2)),
    }
    let segni: Vec<SegnoTela> = d
        .vie
        .into_iter()
        .enumerate()
        .filter(|(_, v)| !v.is_empty())
        .map(|(i, v)| SegnoTela {
            comandi: v.into(),
            tipo: i as i32,
        })
        .collect();
    g.set_segni(ModelRc::new(VecModel::from(segni)));
    g.set_punti(ModelRc::new(VecModel::from(d.punti)));
}

/// How near something counts as under the pointer, as a share of the photo's width.
fn presa(app: &MainWindow, larghezza: f64) -> f64 {
    let dito = if cfg!(target_os = "android") || app.global::<crate::ui::Tema>().get_android() {
        24.0
    } else {
        12.0
    };
    dito / f64::from(app.get_riquadro_w()).max(1.0) * larghezza
}

fn colpo(app: &MainWindow, x: f32, y: f32) -> Colpo {
    let (x, y, pw) = STATO.with_borrow(|s| {
        let (x, y) = s.sulla_foto(f64::from(x), f64::from(y));
        (x, y, s.parte_mostrata().2)
    });
    Colpo {
        alt: app.global::<Tela>().get_alt(),
        x,
        y,
        presa: presa(app, pw),
    }
}

/// Connects the overlay.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Tela>();
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $corpo:expr) => {{
            let weak = app.as_weak();
            g.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $corpo;
                }
            });
        }};
    }
    collega!(on_apri, |app, s| {
        crate::aptica::vibra(TipoAptico::Tocco);
        apri(&app, s);
    });
    let quale = |app: &MainWindow| app.global::<Tela>().get_strumento();
    collega!(on_premi, |app, x, y, trascina| {
        let trascina = trascina || crate::zoom::appena_pizzicato();
        TRASCINA.set(trascina);
        if !trascina {
            let prima = STATO.with_borrow(|s| s.impostazioni.clone());
            PRIMA.set(Some((Instant::now(), prima)));
            let c = colpo(&app, x, y);
            match quale(&app) {
                MACCHIE => crate::macchie::premi(&app, &c),
                GUIDE => crate::guide::premi(&app, &c),
                MASCHERE => crate::maschere::premi(&app, &c),
                _ => {}
            }
        }
    });
    collega!(on_muovi, |app, x, y| {
        if !TRASCINA.get() {
            let c = colpo(&app, x, y);
            match quale(&app) {
                MACCHIE => crate::macchie::muovi(&app, &c),
                GUIDE => crate::guide::muovi(&app, &c),
                MASCHERE => crate::maschere::muovi(&app, &c),
                _ => {}
            }
        }
    });
    collega!(on_rilascia, |app| {
        if !TRASCINA.replace(false) {
            match quale(&app) {
                MACCHIE => crate::macchie::rilascia(&app),
                GUIDE => crate::guide::rilascia(&app),
                MASCHERE => crate::maschere::rilascia(&app),
                _ => {}
            }
        }
    });
    collega!(on_lascia, |app| {
        TRASCINA.set(false);
        match quale(&app) {
            MACCHIE => crate::macchie::lascia(&app),
            GUIDE => crate::guide::lascia(&app),
            MASCHERE => crate::maschere::lascia(&app),
            _ => {}
        }
    });
    collega!(on_passa, |app, x, y| {
        let g = app.global::<Tela>();
        let c = colpo(&app, x, y);
        let p = match quale(&app) {
            MASCHERE => crate::maschere::puntatore(&c, g.get_nascosti()),
            GUIDE => crate::guide::puntatore(&c),
            MACCHIE if g.get_nascosti() => Puntatore::Punta,
            MACCHIE if crate::cancella::attiva(&app) => crate::cancella::puntatore(&c),
            MACCHIE if crate::occhi::attivi(&app) => crate::occhi::puntatore(&c),
            MACCHIE => crate::macchie::puntatore(&c),
            _ => Puntatore::Punta,
        };
        g.set_puntatore(p as i32);
    });
    collega!(on_ingrandisci, |app, passi| match quale(&app) {
        MACCHIE => crate::macchie::ingrandisci(&app, f64::from(passi)),
        MASCHERE => crate::maschere::ingrandisci(&app, f64::from(passi)),
        _ => {}
    });
    collega!(on_elimina, |app| match quale(&app) {
        MACCHIE => crate::macchie::elimina(&app),
        GUIDE => crate::guide::elimina(&app),
        MASCHERE => crate::maschere::elimina(&app),
        _ => {}
    });
    // Escape: first nothing chosen, then out of the tool.
    collega!(on_esci, |app| {
        let scelto = match quale(&app) {
            MACCHIE => crate::macchie::deseleziona(&app),
            GUIDE => crate::guide::deseleziona(&app),
            MASCHERE => crate::maschere::indietro(&app),
            _ => false,
        };
        if !scelto {
            chiudi(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn punti(via: &str) -> Vec<(f64, f64)> {
        via.split(['M', 'L'])
            .filter(|s| !s.is_empty())
            .map(|s| {
                let (x, y) = s.split_once(' ').expect("two numbers");
                (x.parse().expect("x"), y.parse().expect("y"))
            })
            .collect()
    }

    #[test]
    fn a_painted_path_is_outlined_at_the_brush_radius() {
        // A path that crosses itself.
        let v = [
            (1000.0, 1000.0),
            (3000.0, 1000.0),
            (3000.0, 2500.0),
            (2000.0, 2500.0),
            (2000.0, 500.0),
        ];
        let mut via = String::new();
        sagoma(&mut via, &v, 200.0);
        let trovati = punti(&via);
        assert!(trovati.len() > 40);
        for p in trovati {
            let d = v
                .windows(2)
                .map(|s| dal_segmento(p, s[0], s[1]))
                .fold(f64::INFINITY, f64::min);
            assert!((d - 200.0).abs() < 25.0, "{p:?}: {d}");
        }
    }

    #[test]
    fn a_zoomed_view_moves_and_enlarges_the_outlines() {
        // A 2:1 picture, of which the middle half is shown.
        let d = Disegno::nuovo((0.25, 0.25, 0.5, 0.5), 2.0);
        assert_eq!(d.posto((0.25, 0.25)), (0.0, 0.0));
        assert_eq!(d.posto((0.75, 0.75)), (UNITA, UNITA / 2.0));
        assert_eq!(d.lungo(0.1), 0.2 * UNITA);
    }
}
