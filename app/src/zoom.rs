//! Zooming into the photo and moving it.
//!
//! What moves is the picture already on the screen: the whole photo's preview, stretched and
//! shifted by the GPU at every frame, so it stays under the fingers however long a render takes.
//! The sharp picture of the part in view is developed when the view rests (see
//! [`crate::sviluppo::richiedi`]) and laid over it.
//!
//! Double click (or double tap, or Z) switches between the whole photo and 100 % where it was
//! pressed; the wheel and two fingers zoom around where they are, up to 800 %; a drag moves the
//! photo, which glides on when let go and gives a little past its edges.
//!
//! Lengths here are output pixels, measured from the middle of the photo's zone.

use crate::sviluppo::{STATO, Vista};
use crate::ui::{MainWindow, Tema};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MASSIMA: f64 = 8.0;
/// How long a glide takes to lose most of its speed.
const FRENATA: f64 = 0.33;
/// A view that has not moved for this long is at rest.
const QUIETE: Duration = Duration::from_millis(70);

/// The zone's size, the whole photo's (at 100 %), and output pixels per logical one.
#[derive(Clone, Copy)]
struct Misure {
    zona: (f64, f64),
    foto: (f64, f64),
    k: f64,
}

impl Misure {
    fn di(app: &MainWindow) -> Option<Self> {
        let k = f64::from(app.window().scale_factor());
        let foto = STATO.with_borrow(|s| {
            let f = s.foto.as_ref()?;
            Some(kroma_motore::dimensioni_piene(f, &s.impostazioni))
        })?;
        Some(Self {
            zona: (
                (f64::from(app.get_zona_larghezza()) * k).max(1.0),
                (f64::from(app.get_zona_altezza()) * k).max(1.0),
            ),
            foto: (foto.0.max(1.0), foto.1.max(1.0)),
            k,
        })
    }

    /// The scale at which the whole photo fits the zone.
    fn adatta(&self) -> f64 {
        (self.zona.0 / self.foto.0).min(self.zona.1 / self.foto.1)
    }

    fn intera(&self) -> Rett {
        Rett::nuovo(self, self.adatta(), (0.5, 0.5), (0.0, 0.0))
    }

    fn vista(&self, r: Rett) -> Vista {
        Vista {
            scala: r.w / self.foto.0,
            cx: -r.x / r.w,
            cy: -r.y / r.h,
        }
    }

    fn rett(&self, v: Vista) -> Rett {
        Rett::nuovo(self, v.scala, (v.cx, v.cy), (0.0, 0.0))
    }
}

/// Where the whole photo lies.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rett {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// How far a side may move: the photo fills the zone where it can, else it stays in the middle.
fn limiti(foto: f64, zona: f64) -> (f64, f64) {
    if foto <= zona {
        (-foto / 2.0, -foto / 2.0)
    } else {
        (zona / 2.0 - foto, -zona / 2.0)
    }
}

/// `v` past its limits follows less and less, never by more than half the zone.
fn gomma(v: f64, (da, a): (f64, f64), zona: f64) -> f64 {
    let cede = |o: f64| (1.0 - 1.0 / (o / zona + 1.0)) * zona * 0.5;
    if v < da {
        da - cede(da - v)
    } else if v > a {
        a + cede(v - a)
    } else {
        v
    }
}

impl Rett {
    /// The photo at `scala` with its point `p` (fractions) at `d`.
    fn nuovo(m: &Misure, scala: f64, p: (f64, f64), d: (f64, f64)) -> Self {
        let (w, h) = (m.foto.0 * scala, m.foto.1 * scala);
        Self {
            x: d.0 - p.0 * w,
            y: d.1 - p.1 * h,
            w,
            h,
        }
    }

    /// The photo's point at `d`.
    fn sotto(&self, d: (f64, f64)) -> (f64, f64) {
        ((d.0 - self.x) / self.w, (d.1 - self.y) / self.h)
    }

    /// Within its limits.
    fn fermo(self, m: &Misure) -> Self {
        let (lx, ly) = (limiti(self.w, m.zona.0), limiti(self.h, m.zona.1));
        Self {
            x: self.x.max(lx.0).min(lx.1),
            y: self.y.max(ly.0).min(ly.1),
            ..self
        }
    }

    /// Past its limits as far as it gives.
    fn elastico(self, m: &Misure) -> Self {
        Self {
            x: gomma(self.x, limiti(self.w, m.zona.0), m.zona.0),
            y: gomma(self.y, limiti(self.h, m.zona.1), m.zona.1),
            ..self
        }
    }

    /// On whole pixels, where the sharp picture shows as it was developed.
    fn in_pixel(self) -> Self {
        let w = self.w.round().max(1.0);
        Self {
            x: self.x.round(),
            y: self.y.round(),
            w,
            h: self.h * w / self.w,
        }
    }

    /// Between this and `b` at `t`: the zoom goes at an even pace and one point stays put.
    fn verso(self, b: Self, t: f64) -> Self {
        let w = self.w * (b.w / self.w).powf(t);
        let u = if (b.w - self.w).abs() < 0.5 {
            t
        } else {
            (w - self.w) / (b.w - self.w)
        };
        let tra = |a: f64, b: f64| a + (b - a) * u;
        Self {
            x: tra(self.x, b.x),
            y: tra(self.y, b.y),
            w: tra(self.w, b.w),
            h: tra(self.h, b.h),
        }
    }

    /// The part of the photo inside the zone: x, y, width and height as fractions.
    fn parte(&self, m: &Misure) -> (f64, f64, f64, f64) {
        let lato = |x: f64, w: f64, z: f64| {
            let da = (-z / 2.0 - x).clamp(0.0, w);
            let a = (z / 2.0 - x).clamp(da, w);
            (da / w, ((a - da) / w).max(1e-6))
        };
        let (x, w) = lato(self.x, self.w, m.zona.0);
        let (y, h) = lato(self.y, self.h, m.zona.1);
        (x, y, w, h)
    }
}

/// How the view moves by itself.
#[derive(Clone, Copy)]
enum Moto {
    Fermo,
    /// Towards a view (`intera`: the whole photo, where the zoom ends).
    Verso {
        da: Rett,
        a: Rett,
        intera: bool,
        inizio: Instant,
        durata: Duration,
    },
    /// Let go while moving: gliding at this speed (pixels a second).
    Lancio {
        vx: f64,
        vy: f64,
        ultimo: Instant,
    },
}

/// Where the photo was at a moment of a drag.
type Orma = (Instant, f64, f64);

thread_local! {
    /// When the last pinch ended.
    static PIZZICATO: Cell<Option<Instant>> = const { Cell::new(None) };
    static MOTO: Cell<Moto> = const { Cell::new(Moto::Fermo) };
    /// When the view last moved.
    static MOSSA: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The scale when a pinch began, and the photo's point between the fingers.
    static BASE: Cell<Option<(f64, (f64, f64))>> = const { Cell::new(None) };
    /// While dragging: where the photo would be if it did not give, and where it was lately.
    static PRESA: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
    static TRACCIA: RefCell<VecDeque<Orma>> = const { RefCell::new(VecDeque::new()) };
}

/// The view is moving, or was until a moment ago: how long until it can be at rest.
pub fn in_moto() -> Option<Duration> {
    if BASE.get().is_some() || !matches!(MOTO.get(), Moto::Fermo) {
        return Some(QUIETE);
    }
    let da = MOSSA.get()?.elapsed();
    (da < QUIETE).then(|| QUIETE - da)
}

/// Two fingers have just left: the one still down, if any, was zooming too.
pub fn appena_pizzicato() -> bool {
    BASE.get().is_some()
        || PIZZICATO
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
}

/// Shows the photo at `r`, or whole.
fn mostra(app: &MainWindow, m: Option<&Misure>, r: Option<Rett>) {
    let vista = m.zip(r).map(|(m, r)| m.vista(r));
    let parte = m.zip(r).map(|(m, r)| r.parte(m));
    let uguale = STATO.with_borrow_mut(|s| {
        // (the same view worked out again differs in its last digits)
        let vicini = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let uguale = match (s.vista, vista) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                vicini(a.scala, b.scala)
                    && vicini(a.cx, b.cx)
                    && vicini(a.cy, b.cy)
                    && s.parte.zip(parte).is_some_and(|(a, b)| {
                        vicini(a.0, b.0) && vicini(a.1, b.1) && vicini(a.2, b.2) && vicini(a.3, b.3)
                    })
            }
            _ => false,
        };
        if uguale {
            return true;
        }
        s.vista = vista;
        s.parte = parte;
        uguale
    });
    if uguale {
        return;
    }
    MOSSA.set(Some(Instant::now()));
    if let (Some(m), Some(r), Some(v)) = (m, r, vista) {
        app.set_vista_cx(v.cx as f32);
        app.set_vista_cy(v.cy as f32);
        app.set_vista_w((r.w / m.k) as f32);
        app.set_vista_h((r.h / m.k) as f32);
        app.set_zoom_testo(format!("{:.0} %", v.scala * 100.0).into());
        carica_piena(app);
    }
    app.set_zoom_attivo(vista.is_some());
    if vista.is_none() {
        app.set_parte_nitida(crate::ui::ParteFoto::default());
        STATO.with_borrow_mut(|s| s.senza_nitida());
    }
    crate::tela::vista_mossa(app);
    app.window().request_redraw();
}

fn attuale(m: &Misure) -> Rett {
    STATO
        .with_borrow(|s| s.vista)
        .map_or_else(|| m.intera(), |v| m.rett(v))
}

/// Goes to `a`, or to the whole photo, in `ms`.
fn vai(app: &MainWindow, m: &Misure, a: Option<Rett>, ms: u64) {
    let da = attuale(m);
    let intera = a.is_none();
    let a = a.map_or_else(|| m.intera(), Rett::in_pixel);
    let vicino = (da.w - a.w).abs() + (da.x - a.x).abs() + (da.y - a.y).abs() < 1.5;
    if vicino || app.global::<Tema>().get_movimento_ridotto() {
        MOTO.set(Moto::Fermo);
        mostra(app, Some(m), (!intera).then_some(a));
        return;
    }
    MOTO.set(Moto::Verso {
        da,
        a,
        intera,
        inizio: Instant::now(),
        durata: Duration::from_millis(ms),
    });
    app.window().request_redraw();
}

/// Before each frame: moves the view on when it moves by itself.
pub fn passo(app: &MainWindow) {
    let Some(m) = Misure::di(app) else { return };
    match MOTO.get() {
        Moto::Fermo => {
            // The zone, or the photo's crop, may have changed under a view at rest.
            if PRESA.get().is_none()
                && BASE.get().is_none()
                && let Some(v) = STATO.with_borrow(|s| s.vista)
            {
                if v.scala <= m.adatta() * 1.001 {
                    mostra(app, None, None);
                } else {
                    mostra(app, Some(&m), Some(m.rett(v).fermo(&m).in_pixel()));
                }
            }
            return;
        }
        Moto::Verso {
            da,
            a,
            intera,
            inizio,
            durata,
        } => {
            let t = inizio.elapsed().as_secs_f64() / durata.as_secs_f64().max(1e-3);
            if t >= 1.0 {
                MOTO.set(Moto::Fermo);
                mostra(app, Some(&m), (!intera).then_some(a));
            } else {
                // Quick off the mark, soft at the end.
                let e = 1.0 - (1.0 - t).powi(3);
                mostra(app, Some(&m), Some(da.verso(a, e)));
            }
        }
        Moto::Lancio { vx, vy, ultimo } => {
            let dt = ultimo.elapsed().as_secs_f64().min(0.05);
            let resta = (-dt / FRENATA).exp();
            let via = FRENATA * (1.0 - resta);
            let r = attuale(&m);
            let libero = Rett {
                x: r.x + vx * via,
                y: r.y + vy * via,
                ..r
            };
            let nuovo = libero.fermo(&m);
            // An edge stops it on that side.
            let v = |v: f64, a: f64, b: f64| if (a - b).abs() > 0.01 { 0.0 } else { v * resta };
            let (vx, vy) = (v(vx, libero.x, nuovo.x), v(vy, libero.y, nuovo.y));
            if vx.hypot(vy) < 25.0 * m.k {
                MOTO.set(Moto::Fermo);
                mostra(app, Some(&m), Some(nuovo.in_pixel()));
            } else {
                MOTO.set(Moto::Lancio {
                    vx,
                    vy,
                    ultimo: Instant::now(),
                });
                mostra(app, Some(&m), Some(nuovo));
            }
        }
    }
    if !matches!(MOTO.get(), Moto::Fermo) {
        let weak = app.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(app) = weak.upgrade() {
                app.window().request_redraw();
            }
        });
    }
}

/// Loads the open photo at full resolution (once), for sharp zoomed views.
pub fn carica_piena(app: &MainWindow) {
    let percorso = STATO.with_borrow_mut(|s| {
        if s.piena.is_some() || s.caricando_piena {
            return None;
        }
        s.caricando_piena = true;
        s.foto
            .as_ref()
            .map(|f| (f.percorso.clone(), s.impostazioni.clone()))
    });
    let Some((percorso, impostazioni)) = percorso else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let inizio = Instant::now();
        let esito = kroma_motore::carica_per(&percorso, usize::MAX, &impostazioni);
        match &esito {
            Ok(f) => avviso!(
                "kroma: full resolution {}x{} in {:.0} ms",
                f.sorgente.width,
                f.sorgente.height,
                inizio.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => avviso!("full resolution failed: {e}"),
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            STATO.with_borrow_mut(|s| {
                s.caricando_piena = false;
                // Still the same photo?
                if let (Ok(f), Some(aperta)) = (esito, s.foto.as_ref())
                    && aperta.percorso == f.percorso
                    && aperta.profilo == f.profilo
                {
                    s.piena = Some(Arc::new(f));
                }
            });
            app.window().request_redraw();
        });
    });
}

/// (`x`, `y`) logical pixels from the middle of the zone, in output pixels.
fn punto(m: &Misure, x: f32, y: f32) -> (f64, f64) {
    (f64::from(x) * m.k, f64::from(y) * m.k)
}

/// Double click at (`x`, `y`): whole photo ↔ 100 % there.
pub fn commuta(app: &MainWindow, x: f32, y: f32) {
    let Some(m) = Misure::di(app) else { return };
    // Pressed again on its way: it turns back.
    let ingrandita = match MOTO.get() {
        Moto::Verso { intera, .. } => !intera,
        _ => STATO.with_borrow(|s| s.vista.is_some()),
    };
    if ingrandita {
        vai(app, &m, None, 240);
        return;
    }
    let d = punto(&m, x, y);
    // A small photo is already near 100 % when whole: twice that, then.
    let adatta = m.adatta();
    let scala = if adatta > 0.7 { adatta * 2.0 } else { 1.0 }.min(MASSIMA.max(adatta));
    let a = Rett::nuovo(&m, scala, attuale(&m).sotto(d), d).fermo(&m);
    vai(app, &m, Some(a), 260);
}

/// The wheel turned by `passi` notches (up zooms in) at (`x`, `y`).
pub fn rotella(app: &MainWindow, passi: f32, x: f32, y: f32) {
    let Some(m) = Misure::di(app) else { return };
    let d = punto(&m, x, y);
    let ora = attuale(&m);
    // Notches in quick succession add up.
    let meta = match MOTO.get() {
        Moto::Verso { a, .. } => a,
        _ => ora,
    };
    let minima = m.adatta();
    let scala = (meta.w / m.foto.0 * 1.25_f64.powf(f64::from(passi))).min(MASSIMA.max(minima));
    if scala <= minima * 1.01 {
        vai(app, &m, None, 140);
    } else {
        let a = Rett::nuovo(&m, scala, ora.sotto(d), d).fermo(&m);
        vai(app, &m, Some(a), 140);
    }
}

/// Zooms by `passi` notches around the middle (the keyboard); 0 shows the whole photo.
pub fn tasto(app: &MainWindow, passi: f32) {
    if passi == 0.0 {
        if let Some(m) = Misure::di(app) {
            vai(app, &m, None, 240);
        }
    } else {
        rotella(app, passi, 0.0, 0.0);
    }
}

/// A finger or the mouse took the photo: it stops gliding.
pub fn prendi(app: &MainWindow) {
    let Some(m) = Misure::di(app) else { return };
    if matches!(MOTO.get(), Moto::Lancio { .. }) {
        MOTO.set(Moto::Fermo);
    }
    let r = attuale(&m);
    PRESA.set(Some((r.x, r.y)));
    TRACCIA.with_borrow_mut(VecDeque::clear);
}

/// A drag while zoomed moved by (`dx`, `dy`) logical pixels.
pub fn trascina(app: &MainWindow, dx: f32, dy: f32) {
    let (Some(m), Some((x, y))) = (Misure::di(app), PRESA.get()) else {
        return;
    };
    if STATO.with_borrow(|s| s.vista.is_none()) || matches!(MOTO.get(), Moto::Verso { .. }) {
        // It goes on from wherever that ends.
        let r = attuale(&m);
        PRESA.set(Some((r.x, r.y)));
        return;
    }
    let d = punto(&m, dx, dy);
    let (x, y) = (x + d.0, y + d.1);
    PRESA.set(Some((x, y)));
    TRACCIA.with_borrow_mut(|t| {
        let ora = Instant::now();
        t.push_back((ora, x, y));
        while t
            .front()
            .is_some_and(|p| ora - p.0 > Duration::from_millis(90))
        {
            t.pop_front();
        }
    });
    let ora = attuale(&m);
    // A side that is all in view has nowhere to go.
    let lungo = |v: f64, foto: f64, zona: f64| if foto <= zona { -foto / 2.0 } else { v };
    let r = Rett {
        x: lungo(x, ora.w, m.zona.0),
        y: lungo(y, ora.h, m.zona.1),
        ..ora
    };
    mostra(app, Some(&m), Some(r.elastico(&m)));
}

/// The photo was let go: it glides on, or goes back within its edges.
pub fn rilascia(app: &MainWindow) {
    if PRESA.take().is_none() || !matches!(MOTO.get(), Moto::Fermo) {
        return;
    }
    let Some(m) = Misure::di(app) else { return };
    if STATO.with_borrow(|s| s.vista.is_none()) {
        return;
    }
    let r = attuale(&m);
    let dentro = r.fermo(&m);
    if (r.x - dentro.x).abs() + (r.y - dentro.y).abs() > 0.5 {
        vai(app, &m, Some(dentro), 200);
        return;
    }
    let velocita = TRACCIA.with_borrow_mut(|t| {
        let (a, b) = (*t.front()?, *t.back()?);
        t.clear();
        let dt = (b.0 - a.0).as_secs_f64();
        // Held still before letting go: no throw.
        (dt > 0.008 && b.0.elapsed() < Duration::from_millis(50))
            .then_some(((b.1 - a.1) / dt, (b.2 - a.2) / dt))
    });
    if let Some((vx, vy)) = velocita
        && vx.hypot(vy) > 120.0 * m.k
        && !app.global::<Tema>().get_movimento_ridotto()
    {
        let massima = 6000.0 * m.k;
        let freno = (massima / vx.hypot(vy)).min(1.0);
        MOTO.set(Moto::Lancio {
            vx: vx * freno,
            vy: vy * freno,
            ultimo: Instant::now(),
        });
        app.window().request_redraw();
    } else {
        mostra(app, Some(&m), Some(r.in_pixel()));
    }
}

/// Back to the whole photo at once (a new photo, the library).
pub fn azzera(app: &MainWindow) {
    MOTO.set(Moto::Fermo);
    BASE.set(None);
    PRESA.set(None);
    mostra(app, None, None);
}

/// Two fingers are down around (`x`, `y`): the photo's point between them stays there.
pub fn pizzico_inizio(app: &MainWindow, x: f32, y: f32) {
    let Some(m) = Misure::di(app) else { return };
    MOTO.set(Moto::Fermo);
    PRESA.set(None);
    crate::tela::era_un_pizzico(app);
    let r = attuale(&m);
    BASE.set(Some((r.w / m.foto.0, r.sotto(punto(&m, x, y)))));
}

/// The fingers are `fattore` times as far apart as at the start, around (`x`, `y`).
pub fn pizzico(app: &MainWindow, fattore: f32, x: f32, y: f32) {
    let (Some(m), Some((base, p))) = (Misure::di(app), BASE.get()) else {
        return;
    };
    let minima = m.adatta();
    let massima = MASSIMA.max(minima);
    let voluta = base * f64::from(fattore).max(0.01);
    // Past either end it gives a little.
    let scala = if voluta < minima {
        minima * (voluta / minima).powf(0.35)
    } else if voluta > massima {
        massima * (voluta / massima).powf(0.25)
    } else {
        voluta
    };
    let r = Rett::nuovo(&m, scala, p, punto(&m, x, y));
    mostra(app, Some(&m), Some(r.elastico(&m)));
}

/// The fingers left: the view settles within its limits.
pub fn pizzico_fine(app: &MainWindow) {
    if BASE.take().is_none() {
        return;
    }
    PIZZICATO.set(Some(Instant::now()));
    let Some(m) = Misure::di(app) else { return };
    let r = attuale(&m);
    let minima = m.adatta();
    let scala = r.w / m.foto.0;
    if scala <= minima * 1.03 {
        vai(app, &m, None, 180);
        return;
    }
    let massima = MASSIMA.max(minima);
    let a = if scala > massima {
        Rett::nuovo(&m, massima, r.sotto((0.0, 0.0)), (0.0, 0.0))
    } else {
        r
    };
    vai(app, &m, Some(a.fermo(&m)), 180);
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Misure = Misure {
        zona: (400.0, 300.0),
        foto: (6000.0, 4000.0),
        k: 1.0,
    };

    #[test]
    fn the_whole_photo_sits_in_the_middle() {
        let r = M.intera();
        assert_eq!((r.w, r.x), (400.0, -200.0));
        assert_eq!(r.parte(&M), (0.0, 0.0, 1.0, 1.0));
        assert_eq!(r.fermo(&M), r);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_finger() {
        let d = (120.0, -40.0);
        let p = M.intera().sotto(d);
        let r = Rett::nuovo(&M, 1.0, p, d);
        let q = r.sotto(d);
        assert!((p.0 - q.0).abs() < 1e-9 && (p.1 - q.1).abs() < 1e-9);
        // And on the way there.
        let meta = M.intera().verso(r, 0.4).sotto(d);
        assert!((meta.0 - p.0).abs() < 1e-6 && (meta.1 - p.1).abs() < 1e-6);
    }

    #[test]
    fn the_edges_give_less_the_further_they_are_pulled() {
        let r = Rett::nuovo(&M, 1.0, (0.0, 0.5), (-200.0, 0.0));
        let tira = |d: f64| Rett { x: r.x + d, ..r }.elastico(&M).x - r.x;
        assert!(tira(50.0) > 0.0 && tira(50.0) < 50.0);
        assert!(tira(400.0) - tira(350.0) < tira(50.0));
        assert!(tira(1e6) <= M.zona.0 / 2.0);
        assert_eq!(Rett { x: r.x + 50.0, ..r }.fermo(&M).x, r.x);
    }

    #[test]
    fn a_zoomed_view_shows_the_zones_part() {
        let r = Rett::nuovo(&M, 1.0, (0.5, 0.5), (0.0, 0.0));
        let (x, y, w, h) = r.parte(&M);
        assert!((w - 400.0 / 6000.0).abs() < 1e-9 && (h - 300.0 / 4000.0).abs() < 1e-9);
        assert!((x + w / 2.0 - 0.5).abs() < 1e-9 && (y + h / 2.0 - 0.5).abs() < 1e-9);
    }
}
