//! The masks tool: the photo's masks, the parts of the one being edited, its shapes drawn and moved
//! on the photo, its adjustments and its veil.

use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno, Puntatore, Tratto};
use crate::ui::{Controllo, MainWindow, MascheraDati, Maschere, ParteDati, TipoAptico};
use kroma_motore::develop::SegMask;
use kroma_motore::inquadratura::Inquadratura;
use kroma_motore::intelligenti::{self, Cosa, Vista};
use kroma_motore::maschere::{self, MISURA, Mask, MaskOp, MaskShape, Point, Punta, Tipo};
use kroma_motore::ricerca::{Ricerca, Trovato};
use kroma_motore::{DevelopSettings, Foto, Velo};
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

/// Where a shape about to be drawn goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dove {
    /// A mask of its own.
    Nuova,
    /// Another part of the chosen one.
    Parte(MaskOp),
}

/// What the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Presa {
    Dipinge,
    /// A line around an object, or a touch if it goes nowhere.
    Contorna,
    /// A gradient being drawn from this point.
    Disegna(Point),
    /// A linear gradient's ends.
    Inizio,
    Fine,
    /// The whole shape, taken this far from its centre (shown fractions).
    Tutto(f64, f64),
    /// An ellipse's radii and its turn.
    RaggioX,
    RaggioY,
    Giro,
}

struct Stato {
    /// The chosen mask's id and part.
    scelta: Option<u32>,
    parte: usize,
    attesa: Option<(Tipo, Dove)>,
    punta: Punta,
    cancella: bool,
    presa: Option<Presa>,
    /// The masks before the gesture, to go back if it turns out to be another one.
    prima: Vec<Mask>,
    velo: bool,
    /// The veil came up by itself with a new mask: the first adjustment takes it away.
    velo_da_solo: bool,
    colore: usize,
}

thread_local! {
    static LAVORO: RefCell<Stato> = const { RefCell::new(Stato {
        scelta: None,
        parte: 0,
        attesa: None,
        punta: Punta { misura: 0.04, sfumatura: 60.0, flusso: 100.0, densita: 100.0, automatica: false },
        cancella: false,
        presa: None,
        prima: Vec::new(),
        velo: false,
        velo_da_solo: false,
        colore: 0,
    }) };
}

/// What the models look at, ready for the open photo: preparing it takes longer than a touch.
static OCCHIO: Mutex<Option<Occhio>> = Mutex::new(None);

/// The photo, its [`intelligenti::segno`], and what the models look at.
type Occhio = (Arc<Foto>, u64, Arc<Vista>);

thread_local! {
    /// The search under way, by number: an older one that ends late counts for nothing.
    static CERCA: Cell<u32> = const { Cell::new(0) };
    /// The line being drawn around an object, and the press it began with.
    static LINEA: RefCell<(Vec<Point>, Option<Colpo>)> = const { RefCell::new((Vec::new(), None)) };
    /// The map whose distances the panel shows.
    static CAMPO: RefCell<Option<SegMask>> = const { RefCell::new(None) };
    /// The touches being looked at, shown before the answer.
    static PUNTI: RefCell<(Vec<Point>, Vec<Point>)> =
        const { RefCell::new((Vec::new(), Vec::new())) };
}

pub fn occhio(foto: &Arc<Foto>, s: &DevelopSettings) -> Arc<Vista> {
    let giro = intelligenti::segno(foto, s);
    let mut o = OCCHIO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((f, g, v)) = &*o
        && *g == giro
        && Arc::ptr_eq(f, foto)
    {
        return v.clone();
    }
    let v = Arc::new(intelligenti::vista(foto, s));
    *o = Some((foto.clone(), giro, v.clone()));
    v
}

/// Runs `f` on the open photo off the UI thread, then `poi` with what it found, unless another
/// search or another photo came in between. `tipo` is what the panel shows as being looked for.
pub fn cerca<T: Send + 'static>(
    app: &MainWindow,
    tipo: i32,
    f: impl FnOnce(&dyn Fn(Ricerca) -> Option<Trovato>) -> Option<T> + Send + 'static,
    poi: impl FnOnce(&MainWindow, Option<T>) + Send + 'static,
) {
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let n = CERCA.get().wrapping_add(1);
    CERCA.set(n);
    let g = app.global::<Maschere>();
    g.set_cercando(tipo);
    g.set_niente(-1);
    let weak = app.as_weak();
    crate::lavoro::rete("mask", move || {
        let r = f(&|r| crate::ricerca::trova(&foto, &s, &r));
        let _ = weak.upgrade_in_event_loop(move |app| {
            let aperta =
                STATO.with_borrow(|s| s.foto.as_ref().is_some_and(|f| f.percorso == foto.percorso));
            if CERCA.get() != n || !aperta {
                return;
            }
            let g = app.global::<Maschere>();
            g.set_cercando(-1);
            if r.is_none() {
                g.set_niente(tipo);
            }
            crate::aptica::vibra(if r.is_some() {
                TipoAptico::Conferma
            } else {
                TipoAptico::Scatto
            });
            poi(&app, r);
        });
    });
}

/// The search under way counts for nothing any more.
pub fn smetti(app: &MainWindow) {
    app.global::<crate::ui::Gruppi>().set_soggetto(0);
    PUNTI.set((Vec::new(), Vec::new()));
    CERCA.set(CERCA.get().wrapping_add(1));
    let g = app.global::<Maschere>();
    g.set_cercando(-1);
    g.set_niente(-1);
}

/// The veil's colours, as `Maschere.colori` shows them.
const COLORI: [[u8; 3]; 4] = [
    [226, 52, 40],
    [48, 200, 90],
    [60, 120, 255],
    [240, 240, 240],
];

const LUCE: &[&str] = &[
    "mask.exposure",
    "mask.contrast",
    "mask.highlights",
    "mask.shadows",
    "mask.whites",
    "mask.blacks",
];
const COLORE: &[&str] = &[
    "mask.temp",
    "mask.tint",
    "mask.hue",
    "mask.saturation",
    "mask.color_hue",
    "mask.color_sat",
];
const DETTAGLIO: &[&str] = &[
    "mask.texture",
    "mask.clarity",
    "mask.dehaze",
    "mask.sharpness",
    "mask.noise",
    "mask.moire",
    "mask.defringe",
];
const FORZA: &[&str] = &["mask.amount", "mask.refine"];

fn a_cursore(misura: f64) -> f64 {
    100.0 * (misura / MISURA.0).ln() / (MISURA.1 / MISURA.0).ln()
}

fn da_cursore(v: f64) -> f64 {
    MISURA.0 * (MISURA.1 / MISURA.0).powf(v.clamp(0.0, 100.0) / 100.0)
}

fn numero(t: Option<Tipo>) -> i32 {
    match t {
        Some(Tipo::Oggetto) => 5,
        Some(Tipo::Distanza) => 7,
        Some(Tipo::Trovata(c)) => 10 + Cosa::TUTTE.iter().position(|u| *u == c).unwrap_or(0) as i32,
        t => t
            .and_then(|t| Tipo::TUTTI.iter().position(|u| *u == t))
            .map_or(6, |i| i as i32),
    }
}

/// The other way.
fn da_numero(t: i32) -> Tipo {
    let i = t.max(0) as usize;
    match i {
        0..=4 => Tipo::TUTTI[i],
        5 => Tipo::Oggetto,
        7 => Tipo::Distanza,
        _ => Tipo::Trovata(Cosa::TUTTE[(i.max(10) - 10).min(Cosa::TUTTE.len() - 1)]),
    }
}

fn segno(op: MaskOp) -> i32 {
    match op {
        MaskOp::Add => 0,
        MaskOp::Subtract => 1,
        MaskOp::Intersect => 2,
    }
}

/// Where the chosen mask is in the photo's list.
fn indice(s: &DevelopSettings, l: &Stato) -> Option<usize> {
    let id = l.scelta?;
    s.masks.iter().position(|m| m.id == id)
}

/// Applies `f` to the photo's masks.
fn modifica<R>(app: &MainWindow, f: impl FnOnce(&mut DevelopSettings, &mut Stato) -> R) -> R {
    let (r, cambiato) = LAVORO.with_borrow_mut(|l| {
        STATO.with_borrow_mut(|s| {
            let prima = s.impostazioni.masks.clone();
            let r = f(&mut s.impostazioni, l);
            (r, s.impostazioni.masks != prima)
        })
    });
    if cambiato {
        crate::modifiche::segna();
        crate::modifiche::aggiorna_pulsanti(app);
    }
    aggiorna(app);
    r
}

/// Applies `f` to the chosen mask.
fn alla_scelta(app: &MainWindow, f: impl FnOnce(&mut Mask, &mut Stato)) {
    modifica(app, |s, l| {
        if let Some(i) = indice(s, l) {
            f(&mut s.masks[i], l);
        }
    });
}

/// Applies `f` to the chosen part's shape.
fn alla_forma(app: &MainWindow, f: impl FnOnce(&mut MaskShape)) {
    alla_scelta(app, |m, l| {
        if let Some(c) = m.components.get_mut(l.parte) {
            f(&mut c.shape);
        }
    });
}

/// The tool opened or closed.
pub fn inizia(app: &MainWindow) {
    LAVORO.with_borrow_mut(|l| {
        l.scelta = None;
        l.parte = 0;
        l.attesa = None;
        l.presa = None;
        l.velo = false;
    });
    app.global::<Maschere>().set_scegliendo(-1);
    smetti(app);
    aggiorna(app);
}

/// Replaces a model's rows, keeping those that did not change: sliders being dragged stay.
fn riempi<T: Clone + PartialEq + 'static>(modello: ModelRc<T>, v: Vec<T>) -> Option<ModelRc<T>> {
    if modello.row_count() != v.len() {
        return Some(ModelRc::new(VecModel::from(v)));
    }
    for (i, r) in v.into_iter().enumerate() {
        if modello.row_data(i).as_ref() != Some(&r) {
            modello.set_row_data(i, r);
        }
    }
    None
}

macro_rules! mostra {
    ($g:ident, $get:ident, $set:ident, $v:expr) => {
        if let Some(m) = riempi($g.$get(), $v) {
            $g.$set(m);
        }
    };
}

/// The brush's ring at the size the photo is now shown.
pub fn ripunta(app: &MainWindow) {
    let p = LAVORO.with_borrow(|l| l.punta);
    tela::punta(app, p.misura, p.sfumatura);
}

/// Shows the masks, the chosen one and what can be done.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Maschere>();
    let aperto = app.global::<crate::ui::Tela>().get_strumento() == tela::MASCHERE;
    let sep = crate::pannello::separatore_di(app);
    let (elenco, scelta, dati) = LAVORO.with_borrow_mut(|l| {
        STATO.with_borrow_mut(|st| {
            let s = &st.impostazioni;
            let i = indice(s, l);
            if i.is_none() {
                l.scelta = None;
            }
            let velo = (aperto && l.velo)
                .then_some(l.scelta)
                .flatten()
                .map(|maschera| Velo {
                    maschera,
                    colore: COLORI[l.colore],
                });
            st.sopra.velo = velo;
            let elenco: Vec<_> = s
                .masks
                .iter()
                .map(|m| MascheraDati {
                    nome: if let Some(i) = kroma_motore::migliora::quale(m) {
                        match i {
                            kroma_motore::migliora::NEBBIA => "@nebbia".into(),
                            kroma_motore::migliora::LUCE_VICINA => "@vicino".into(),
                            kroma_motore::migliora::LUCE_LONTANA => "@lontano".into(),
                            _ => "@migliora".into(),
                        }
                    } else if m.name == format!("Mask {}", m.id) {
                        slint::SharedString::default()
                    } else {
                        m.name.as_str().into()
                    },
                    numero: m.id as i32,
                    tipo: numero(m.components.first().and_then(|c| Tipo::di(&c.shape))),
                    parti: m.components.len() as i32,
                    visibile: m.visible,
                    modificata: !maschere::neutra(m),
                })
                .collect();
            let m = i.map(|i| s.masks[i].clone());
            if let Some(m) = &m {
                l.parte = l.parte.min(m.components.len().saturating_sub(1));
            }
            (elenco, i, m)
        })
    });
    mostra!(g, get_elenco, set_elenco, elenco);
    g.set_scelta(scelta.map_or(-1, |i| i as i32));
    let righe = |ids: &[&str], m: &Mask| -> Vec<Controllo> {
        ids.iter()
            .filter_map(|id| {
                let spec = maschere::specifica(id)?;
                Some(crate::pannello::come_controllo(
                    spec,
                    maschere::valore(m, id)?,
                    &sep,
                ))
            })
            .collect()
    };
    let m = dati.unwrap_or_default();
    mostra!(g, get_luce, set_luce, righe(LUCE, &m));
    mostra!(g, get_colore, set_colore, righe(COLORE, &m));
    mostra!(g, get_dettaglio, set_dettaglio, righe(DETTAGLIO, &m));
    mostra!(g, get_forza, set_forza, righe(FORZA, &m));
    g.set_inversa(m.invert);
    let (parte, attesa, punta, cancella, velo, colore) =
        LAVORO.with_borrow(|l| (l.parte, l.attesa, l.punta, l.cancella, l.velo, l.colore));
    let parti: Vec<_> = m
        .components
        .iter()
        .map(|c| ParteDati {
            tipo: numero(Tipo::di(&c.shape)),
            segno: segno(c.op),
        })
        .collect();
    mostra!(g, get_parti, set_parti, parti);
    g.set_parte(parte as i32);
    g.set_attesa(attesa.map_or(-1, |(t, _)| numero(Some(t))));
    let c = m.components.get(parte);
    g.set_tipo(match attesa {
        Some((t, _)) => numero(Some(t)),
        None => c.map_or(-1, |c| numero(Tipo::di(&c.shape))),
    });
    g.set_parte_inversa(c.is_some_and(|c| c.invert));
    match c.map(|c| &c.shape) {
        Some(MaskShape::Object { edge, .. } | MaskShape::Prompt { edge, .. }) => {
            g.set_bordo(*edge as f32);
        }
        Some(MaskShape::Radial { feather, .. }) => g.set_sfuma_radiale(*feather as f32),
        Some(MaskShape::ColorRange { samples, refine }) => {
            g.set_affina(*refine as f32);
            let v: Vec<Color> = samples
                .iter()
                .map(|c| {
                    let [r, g, b] = maschere::in_srgb(*c);
                    Color::from_rgb_u8(r, g, b)
                })
                .collect();
            mostra!(g, get_campioni, set_campioni, v);
        }
        Some(MaskShape::DepthRange {
            lo,
            hi,
            feather: lo_feather,
            hi_feather,
            depth,
        }) => {
            CAMPO.with_borrow_mut(|c| {
                if c != depth {
                    c.clone_from(depth);
                    let b = kroma_motore::sfocatura::distanze(depth.as_ref(), 44);
                    g.set_distanze(ModelRc::new(VecModel::from(b)));
                }
            });
            g.set_basso(*lo as f32);
            g.set_alto(*hi as f32);
            g.set_sfuma_basso(*lo_feather as f32);
            g.set_sfuma_alto(*hi_feather as f32);
        }
        Some(MaskShape::LuminanceRange {
            lo,
            hi,
            lo_feather,
            hi_feather,
        }) => {
            g.set_basso(*lo as f32);
            g.set_alto(*hi as f32);
            g.set_sfuma_basso(*lo_feather as f32);
            g.set_sfuma_alto(*hi_feather as f32);
        }
        _ => {}
    }
    g.set_misura(a_cursore(punta.misura) as f32);
    g.set_sfumatura(punta.sfumatura as f32);
    g.set_flusso(punta.flusso as f32);
    g.set_densita(punta.densita as f32);
    g.set_automatica(punta.automatica);
    g.set_cancella(cancella);
    g.set_velo(velo);
    g.set_colore_velo(colore as i32);
    if aperto {
        tela::punta(app, punta.misura, punta.sfumatura);
    }
    tela::ridisegna(app);
    app.window().request_redraw();
}

/// An adjustment of the chosen mask changed.
pub fn regola(app: &MainWindow, id: &str, v: f64) {
    alla_scelta(app, |m, l| {
        maschere::imposta(m, id, v);
        // The veil would hide what the adjustment does.
        if l.velo_da_solo && !FORZA.contains(&id) {
            l.velo = false;
            l.velo_da_solo = false;
        }
    });
}

/// Starts a new mask or part: drawn on the photo, but for a brightness range, which starts whole.
fn nuova(app: &MainWindow, tipo: Tipo, dove: Dove) {
    app.global::<Maschere>().set_scegliendo(-1);
    LAVORO.with_borrow_mut(|l| {
        if dove == Dove::Nuova {
            l.scelta = None;
        }
        l.cancella = false;
        l.attesa = Some((tipo, dove));
    });
    smetti(app);
    if let Tipo::Trovata(cosa) = tipo {
        cerca(
            app,
            numero(Some(tipo)),
            move |f| f(Ricerca::Maschera(cosa))?.forma(),
            |app, f| match f {
                Some(f) => metti(app, f),
                None => {
                    // Back to where it was asked from, with the reason shown there.
                    LAVORO.with_borrow_mut(|l| l.attesa = None);
                    aggiorna(app);
                }
            },
        );
        aggiorna(app);
    } else if tipo == Tipo::Distanza {
        // The map is the same for the whole photo: the one the blur or another mask has will do.
        let gia = mappa_nota();
        cerca(
            app,
            7,
            move |f| gia.or_else(|| f(Ricerca::Distanze)?.mappa()),
            |app, d| match d {
                Some(d) => metti(app, vicine(Some(d))),
                None => {
                    LAVORO.with_borrow_mut(|l| l.attesa = None);
                    aggiorna(app);
                }
            },
        );
        aggiorna(app);
    } else if tipo == Tipo::Luminanza {
        metti(
            app,
            MaskShape::LuminanceRange {
                lo: 0.65,
                hi: 1.0,
                lo_feather: 0.12,
                hi_feather: 0.0,
            },
        );
    } else {
        aggiorna(app);
    }
}

/// What a new mask by distance takes: the nearer things.
fn vicine(depth: Option<SegMask>) -> MaskShape {
    MaskShape::DepthRange {
        lo: 0.65,
        hi: 1.0,
        feather: 0.15,
        hi_feather: 0.0,
        depth,
    }
}

/// The open photo's map of distances, if something measured it already.
fn mappa_nota() -> Option<SegMask> {
    STATO.with_borrow(|s| {
        let s = &s.impostazioni;
        let maschera = |c: &maschere::MaskComponent| match &c.shape {
            MaskShape::DepthRange { depth, .. } => depth.clone(),
            _ => None,
        };
        s.lens_blur.depth.clone().or_else(|| {
            s.masks
                .iter()
                .flat_map(|m| &m.components)
                .find_map(maschera)
        })
    })
}

/// Puts the awaited shape in its place and chooses it.
fn metti(app: &MainWindow, forma: MaskShape) {
    modifica(app, |s, l| {
        let Some((_, dove)) = l.attesa.take() else {
            return;
        };
        match (dove, indice(s, l)) {
            (Dove::Parte(op), Some(i)) => {
                l.parte = maschere::aggiungi_parte(&mut s.masks[i], op, forma);
            }
            _ => {
                let i = maschere::aggiungi(s, forma);
                l.scelta = Some(s.masks[i].id);
                l.parte = 0;
            }
        }
        if !l.velo {
            l.velo_da_solo = true;
        }
        l.velo = true;
    });
}

/// The chosen part's shape, while nothing else is about to be drawn.
fn forma_scelta(s: &DevelopSettings, l: &Stato) -> Option<MaskShape> {
    if l.attesa.is_some() {
        return None;
    }
    let m = &s.masks[indice(s, l)?];
    Some(m.components.get(l.parte)?.shape.clone())
}

fn mezzo(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

/// The point of an ellipse at angle `t` and `k` of its radii.
fn sull_ellisse(q: &Inquadratura, f: &MaskShape, t: f64, k: f64) -> Point {
    let MaskShape::Radial {
        center,
        rx,
        ry,
        angle,
        ..
    } = f
    else {
        return Point::new(0.0, 0.0);
    };
    let (cx, cy) = q.a_lunghi(*center);
    let (s, c) = angle.to_radians().sin_cos();
    let (x, y) = (k * rx * t.cos(), k * ry * t.sin());
    q.da_lunghi(cx + x * c - y * s, cy + x * s + y * c)
}

/// Where the handle that turns an ellipse stands: outside it, clear of the one on its edge.
fn giro(q: &Inquadratura, f: &MaskShape, presa: f64) -> (f64, f64) {
    let bordo = q.da_maschere(sull_ellisse(q, f, 0.0, 1.0));
    let centro = q.da_maschere(sull_ellisse(q, f, 0.0, 0.0));
    let (dx, dy) = (bordo.0 - centro.0, (bordo.1 - centro.1) / q.aspetto());
    let d = dx.hypot(dy).max(1e-6);
    let k = (d + 1.6 * presa) / d;
    (centro.0 + dx * k, centro.1 + dy * k * q.aspetto())
}

/// A shape's handles as shown, with what each does.
fn maniglie(q: &Inquadratura, f: &MaskShape, presa: f64) -> Vec<((f64, f64), Presa)> {
    use std::f64::consts::{FRAC_PI_2, PI};
    match f {
        MaskShape::Linear { start, end } => vec![
            (q.da_maschere(*start), Presa::Inizio),
            (q.da_maschere(*end), Presa::Fine),
            (q.da_maschere(mezzo(*start, *end)), Presa::Tutto(0.0, 0.0)),
        ],
        MaskShape::Radial { center, .. } => {
            let lato = |t| q.da_maschere(sull_ellisse(q, f, t, 1.0));
            vec![
                (lato(0.0), Presa::RaggioX),
                (lato(PI), Presa::RaggioX),
                (lato(FRAC_PI_2), Presa::RaggioY),
                (lato(-FRAC_PI_2), Presa::RaggioY),
                (giro(q, f, presa), Presa::Giro),
                (q.da_maschere(*center), Presa::Tutto(0.0, 0.0)),
            ]
        }
        _ => Vec::new(),
    }
}

/// What of the chosen shape is under the pointer.
fn sotto(q: &Inquadratura, f: &MaskShape, c: &Colpo) -> Option<Presa> {
    let lontano = |p: (f64, f64)| (p.0 - c.x).hypot((p.1 - c.y) / q.aspetto());
    let vicina = maniglie(q, f, c.presa)
        .into_iter()
        .map(|(p, presa)| (lontano(p), p, presa))
        .filter(|(d, ..)| *d < c.presa * 1.3)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, p, presa)) = vicina {
        return Some(match presa {
            Presa::Tutto(..) => Presa::Tutto(p.0 - c.x, p.1 - c.y),
            altra => altra,
        });
    }
    // Inside an ellipse it is held by any point.
    if let MaskShape::Radial {
        center,
        rx,
        ry,
        angle,
        ..
    } = f
    {
        let (a, b) = q.a_lunghi(q.a_maschere(c.x, c.y));
        let (cx, cy) = q.a_lunghi(*center);
        let (s, co) = angle.to_radians().sin_cos();
        let (dx, dy) = (a - cx, b - cy);
        let (u, v) = ((dx * co + dy * s) / rx, (dy * co - dx * s) / ry);
        if u.hypot(v) < 1.0 {
            let p = q.da_maschere(*center);
            return Some(Presa::Tutto(p.0 - c.x, p.1 - c.y));
        }
    }
    None
}

/// Where a mask is marked on the photo while none is chosen.
fn spillo(q: &Inquadratura, m: &Mask) -> Option<(f64, f64)> {
    m.components.iter().find_map(|c| {
        Some(q.da_maschere(match &c.shape {
            MaskShape::Brush { strokes } => {
                let v = &strokes.iter().find(|t| !t.erase)?.points;
                *v.get(v.len() / 2)?
            }
            MaskShape::Linear { start, end } => mezzo(*start, *end),
            MaskShape::Radial { center, .. } => *center,
            MaskShape::Object { hint, .. } => *hint.first()?,
            _ => return None,
        }))
    })
}

/// Which mark is under the pointer.
fn spillo_sotto(q: &Inquadratura, s: &DevelopSettings, c: &Colpo) -> Option<u32> {
    s.masks
        .iter()
        .filter_map(|m| {
            let (x, y) = spillo(q, m)?;
            let d = (x - c.x).hypot((y - c.y) / q.aspetto());
            (d < c.presa * 1.3).then_some((d, m.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// What a press does now, with nothing under it.
fn tipo_in_mano(s: &DevelopSettings, l: &Stato) -> Option<Tipo> {
    match l.attesa {
        Some((t, _)) => Some(t),
        None => Tipo::di(&forma_scelta(s, l)?),
    }
}

/// The pointer went down.
pub fn premi(app: &MainWindow, c: &Colpo) {
    let Some(q) = tela::inquadratura() else {
        return;
    };
    // An imported mask kept in an older way is put on the photo before it is moved.
    LAVORO.with_borrow(|l| {
        STATO.with_borrow_mut(|s| {
            if let Some(i) = indice(&s.impostazioni, l) {
                q.fissa(&mut s.impostazioni.masks[i]);
            }
        });
    });
    let nascosti = app.global::<crate::ui::Tela>().get_nascosti();
    let (tipo, attesa, forma, spillo) = LAVORO.with_borrow_mut(|l| {
        STATO.with_borrow(|s| {
            let s = &s.impostazioni;
            l.prima.clone_from(&s.masks);
            (
                tipo_in_mano(s, l),
                l.attesa.is_some(),
                forma_scelta(s, l),
                (l.scelta.is_none() && l.attesa.is_none() && !nascosti)
                    .then(|| spillo_sotto(&q, s, c))
                    .flatten(),
            )
        })
    });
    if let Some(id) = spillo {
        scegli(app, id);
        return;
    }
    let p = q.a_maschere(c.x, c.y);
    match tipo {
        Some(Tipo::Pennello) => {
            let t = LAVORO.with_borrow_mut(|l| {
                l.presa = Some(Presa::Dipinge);
                l.punta.tratto(p, (l.cancella || c.alt) && !attesa)
            });
            if attesa {
                metti(app, MaskShape::Brush { strokes: vec![t] });
            } else {
                alla_forma(app, |f| {
                    if let MaskShape::Brush { strokes } = f {
                        strokes.push(t);
                    }
                });
            }
        }
        Some(t @ (Tipo::Lineare | Tipo::Radiale)) if attesa => {
            LAVORO.with_borrow_mut(|l| l.presa = Some(Presa::Disegna(p)));
            metti(
                app,
                if t == Tipo::Lineare {
                    MaskShape::Linear { start: p, end: p }
                } else {
                    MaskShape::Radial {
                        center: p,
                        rx: 0.0,
                        ry: 0.0,
                        angle: 0.0,
                        feather: 50.0,
                        invert: false,
                    }
                },
            );
        }
        Some(Tipo::Lineare | Tipo::Radiale) => {
            if let Some(f) = forma.filter(|_| !nascosti) {
                LAVORO.with_borrow_mut(|l| l.presa = sotto(&q, &f, c));
            }
        }
        Some(t @ (Tipo::Colore | Tipo::Luminanza)) => campiona(app, t, c.x, c.y),
        Some(Tipo::Distanza) => {
            let qui = STATO.with_borrow(|s| match (&forma, &s.foto) {
                (Some(MaskShape::DepthRange { depth: Some(d), .. }), Some(f)) => {
                    kroma_motore::sfocatura::vicinanza_qui(&s.impostazioni, d, f, c.x, c.y)
                }
                _ => None,
            });
            if let Some(v) = qui {
                alla_forma(app, |f| {
                    if let MaskShape::DepthRange { depth, .. } = f {
                        *f = maschere::a_distanza(v, depth.take());
                    }
                });
            }
        }
        Some(Tipo::Oggetto) => {
            LAVORO.with_borrow_mut(|l| l.presa = Some(Presa::Contorna));
            LINEA.set((vec![p], Some(*c)));
        }
        Some(Tipo::Trovata(_)) | None => {}
    }
    crate::aptica::vibra(TipoAptico::Tocco);
}

/// A touch on an object: the first finds it, the next add to it or, with the eraser, take away
/// what they touch. A touch on an earlier one takes that back.
fn tocca(app: &MainWindow, q: &Inquadratura, c: &Colpo, tirata: bool) {
    let p = q.a_maschere(c.x, c.y);
    let vicino = |u: &Point| {
        let (x, y) = q.da_maschere(*u);
        (x - c.x).hypot((y - c.y) / q.aspetto()) < c.presa
    };
    let (era, togli) = LAVORO.with_borrow(|l| {
        let f = STATO.with_borrow(|s| forma_scelta(&s.impostazioni, l));
        (f, l.cancella || c.alt)
    });
    // With the pencil a line gone around something is a new object.
    let linea = LINEA
        .with_borrow(|l| intelligenti::contorno(&l.0))
        .filter(|_| tirata);
    let (mut si, mut no) = match &era {
        Some(MaskShape::Object { hint, exclude, .. }) => (hint.clone(), exclude.clone()),
        _ => (Vec::new(), Vec::new()),
    };
    let tocchi = si.len() - intelligenti::dividi(&si).1.len();
    if let Some(linea) = linea {
        si = linea;
        no.clear();
    } else if let Some(i) = no.iter().position(vicino) {
        no.remove(i);
    } else if let Some(i) = si.iter().skip(tocchi).position(vicino) {
        let i = i + tocchi;
        if si.len() == 1 {
            return;
        }
        si.remove(i);
    } else if togli && !si.is_empty() {
        no.push(p);
    } else {
        si.push(p);
    }
    PUNTI.set((si.clone(), no.clone()));
    cerca(
        app,
        5,
        move |f| f(Ricerca::Tocchi(si, no))?.forma(),
        move |app, f| {
            PUNTI.set((Vec::new(), Vec::new()));
            let Some(mut f) = f else {
                tela::ridisegna(app);
                return;
            };
            if let Some(MaskShape::Object { edge: era, .. }) = era {
                if let MaskShape::Object { edge, .. } = &mut f {
                    *edge = era;
                }
                alla_forma(app, |g| {
                    if matches!(g, MaskShape::Object { .. }) {
                        *g = f;
                    }
                });
            } else if LAVORO.with_borrow(|l| l.attesa.is_some_and(|(t, _)| t == Tipo::Oggetto)) {
                metti(app, f);
            }
        },
    );
    tela::ridisegna(app);
}

/// Reads the photo under the pointer for a range, off the UI thread.
fn campiona(app: &MainWindow, tipo: Tipo, x: f64, y: f64) {
    let Some((foto, s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let Some(c) = maschere::campiona(&foto, &s, x, y) else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |app| {
            let stesso = LAVORO
                .with_borrow(|l| STATO.with_borrow(|s| tipo_in_mano(&s.impostazioni, l)))
                == Some(tipo);
            if !stesso {
                return;
            }
            if LAVORO.with_borrow(|l| l.attesa.is_some()) {
                metti(
                    &app,
                    MaskShape::ColorRange {
                        samples: vec![c.colore],
                        refine: 50.0,
                    },
                );
            } else {
                alla_forma(&app, |f| match f {
                    MaskShape::ColorRange { samples, .. } => {
                        // The last place is taken again: a sixth sample replaces the fifth.
                        samples.truncate(maschere::CAMPIONI - 1);
                        samples.push(c.colore);
                    }
                    f => *f = maschere::attorno(c.luminanza),
                });
            }
            crate::aptica::vibra(TipoAptico::Scatto);
        });
    });
}

/// The pointer moved while down.
pub fn muovi(app: &MainWindow, c: &Colpo) {
    let (Some(q), Some(presa)) = (tela::inquadratura(), LAVORO.with_borrow(|l| l.presa)) else {
        return;
    };
    let p = q.a_maschere(c.x, c.y);
    if presa == Presa::Contorna {
        LINEA.with_borrow_mut(|l| {
            let u = l.0[l.0.len() - 1];
            if (p.x - u.x).hypot(p.y - u.y) > 0.002 {
                l.0.push(p);
            }
        });
        tela::ridisegna(app);
        return;
    }
    if presa == Presa::Dipinge {
        // Short moves add nothing: no new develop for them.
        let serve = LAVORO.with_borrow(|l| {
            STATO.with_borrow(|s| match forma_scelta(&s.impostazioni, l) {
                Some(MaskShape::Brush { strokes }) => strokes
                    .last()
                    .cloned()
                    .is_some_and(|mut t| maschere::continua(&mut t, p)),
                _ => false,
            })
        });
        if serve {
            alla_forma(app, |f| {
                if let MaskShape::Brush { strokes } = f
                    && let Some(t) = strokes.last_mut()
                {
                    maschere::continua(t, p);
                }
            });
        }
        return;
    }
    alla_forma(app, |f| sposta(&q, f, presa, p, c));
}

/// Moves the held part of a gradient to `p`.
fn sposta(q: &Inquadratura, f: &mut MaskShape, presa: Presa, p: Point, c: &Colpo) {
    let (x, y) = q.a_lunghi(p);
    match f {
        MaskShape::Linear { start, end } => match presa {
            Presa::Inizio => *start = p,
            Presa::Fine | Presa::Disegna(_) => *end = p,
            Presa::Tutto(dx, dy) => {
                let n = q.a_maschere(c.x + dx, c.y + dy);
                let m = mezzo(*start, *end);
                for k in [start, end] {
                    (k.x, k.y) = (k.x + n.x - m.x, k.y + n.y - m.y);
                }
            }
            _ => {}
        },
        MaskShape::Radial {
            center,
            rx,
            ry,
            angle,
            ..
        } => {
            let (cx, cy) = q.a_lunghi(*center);
            let (s, co) = angle.to_radians().sin_cos();
            let (dx, dy) = (x - cx, y - cy);
            let (u, v) = ((dx * co + dy * s).abs(), (dy * co - dx * s).abs());
            match presa {
                Presa::Disegna(_) => (*rx, *ry) = (u.max(0.005), v.max(0.005)),
                Presa::RaggioX => *rx = u.max(0.005),
                Presa::RaggioY => *ry = v.max(0.005),
                Presa::Giro => {
                    let g = dy.atan2(dx).to_degrees();
                    // Straight positions hold for a couple of degrees.
                    let dritto = (g / 90.0).round() * 90.0;
                    *angle = if (g - dritto).abs() < 2.0 { dritto } else { g };
                }
                Presa::Tutto(ex, ey) => *center = q.a_maschere(c.x + ex, c.y + ey),
                _ => {}
            }
        }
        _ => {}
    }
}

/// The pointer went up.
pub fn rilascia(app: &MainWindow) {
    let presa = LAVORO.with_borrow_mut(|l| l.presa.take());
    let Some(q) = tela::inquadratura() else {
        return;
    };
    if presa == Some(Presa::Contorna) {
        let (inizio, lontano) = LINEA.with_borrow(|l| {
            let lontano = l.0.iter().any(|p| {
                let (x, y) = q.da_maschere(*p);
                l.1.is_some_and(|c| (x - c.x).hypot((y - c.y) / q.aspetto()) > c.presa)
            });
            (l.1, lontano)
        });
        if let Some(c) = inizio {
            tocca(app, &q, &c, lontano);
        }
        LINEA.set((Vec::new(), None));
    }
    // A tap instead of a drag: a gradient of a useful size there.
    if let Some(Presa::Disegna(p)) = presa {
        alla_forma(app, |f| match f {
            MaskShape::Linear { start, end } => {
                let (a, b) = (q.a_lunghi(*start), q.a_lunghi(*end));
                if (a.0 - b.0).hypot(a.1 - b.1) < 0.01 {
                    let (x, y) = q.da_maschere(p);
                    *start = q.a_maschere(x, y - 0.15);
                    *end = q.a_maschere(x, y + 0.15);
                }
            }
            MaskShape::Radial { rx, ry, .. } if rx.max(*ry) < 0.012 => (*rx, *ry) = (0.2, 0.15),
            _ => {}
        });
    }
    if presa.is_some() {
        crate::aptica::vibra(TipoAptico::Scatto);
    }
    tela::ridisegna(app);
}

/// The gesture became something else (two fingers): the masks are as before it.
pub fn lascia(app: &MainWindow) {
    LINEA.set((Vec::new(), None));
    if LAVORO.with_borrow_mut(|l| l.presa.take()).is_some() {
        modifica(app, |s, l| s.masks = std::mem::take(&mut l.prima));
    }
}

/// Which pointer shows.
pub fn puntatore(c: &Colpo, nascosti: bool) -> Puntatore {
    let Some(q) = tela::inquadratura() else {
        return Puntatore::Niente;
    };
    LAVORO.with_borrow(|l| {
        STATO.with_borrow(|s| {
            let s = &s.impostazioni;
            match tipo_in_mano(s, l) {
                Some(Tipo::Pennello) => Puntatore::Punta,
                Some(Tipo::Lineare | Tipo::Radiale) if l.attesa.is_none() => {
                    match forma_scelta(s, l)
                        .filter(|_| !nascosti)
                        .and_then(|f| sotto(&q, &f, c))
                    {
                        None => Puntatore::Niente,
                        Some(Presa::RaggioX | Presa::RaggioY) => Puntatore::Misura,
                        Some(_) => Puntatore::Sposta,
                    }
                }
                Some(Tipo::Trovata(_)) => Puntatore::Niente,
                Some(_) => Puntatore::Mira,
                None if !nascosti && spillo_sotto(&q, s, c).is_some() => Puntatore::Sposta,
                None => Puntatore::Niente,
            }
        })
    })
}

/// The wheel or the bracket keys.
pub fn ingrandisci(app: &MainWindow, passi: f64) {
    LAVORO.with_borrow_mut(|l| {
        l.punta.misura = da_cursore(a_cursore(l.punta.misura) + 2.5 * passi);
    });
    aggiorna(app);
}

fn scegli(app: &MainWindow, id: u32) {
    smetti(app);
    LAVORO.with_borrow_mut(|l| {
        l.scelta = Some(id);
        l.parte = 0;
        l.attesa = None;
        l.cancella = false;
    });
    app.global::<Maschere>().set_scegliendo(-1);
    crate::aptica::vibra(TipoAptico::Tocco);
    aggiorna(app);
}

/// The chosen part goes away, or the whole mask when it is the only one.
pub fn elimina(app: &MainWindow) {
    if LAVORO.with_borrow(|l| l.scelta.is_none() || l.attesa.is_some()) {
        return;
    }
    modifica(app, |s, l| {
        let Some(i) = indice(s, l) else { return };
        if s.masks[i].components.len() > 1 {
            maschere::togli_parte(&mut s.masks[i], l.parte);
            l.parte = l.parte.saturating_sub(1);
        } else {
            s.masks.remove(i);
            l.scelta = None;
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// One step back: what was about to be drawn, then the chosen mask. False when at the list.
pub fn indietro(app: &MainWindow) -> bool {
    let g = app.global::<Maschere>();
    if g.get_scegliendo() >= 0 {
        g.set_scegliendo(-1);
        return true;
    }
    smetti(app);
    let c = LAVORO.with_borrow_mut(|l| l.attesa.take().is_some() || l.scelta.take().is_some());
    aggiorna(app);
    c
}

/// Connects the panel.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Maschere>();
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
    /// Changes the brush.
    fn punta(app: &MainWindow, f: impl FnOnce(&mut Stato)) {
        LAVORO.with_borrow_mut(f);
        aggiorna(app);
    }
    g.set_colori(ModelRc::new(VecModel::from(
        COLORI.map(|[r, g, b]| Color::from_rgb_u8(r, g, b)).to_vec(),
    )));
    collega!(on_nuova, |app, t| {
        crate::aptica::vibra(TipoAptico::Tocco);
        let dove = match app.global::<Maschere>().get_scegliendo() {
            0 => Dove::Parte(MaskOp::Add),
            1 => Dove::Parte(MaskOp::Subtract),
            2 => Dove::Parte(MaskOp::Intersect),
            _ => Dove::Nuova,
        };
        nuova(&app, da_numero(t), dove);
    });
    collega!(on_scegli, |app, i| {
        let id = STATO.with_borrow(|s| s.impostazioni.masks.get(i as usize).map(|m| m.id));
        if let Some(id) = id {
            scegli(&app, id);
        }
    });
    collega!(on_scegli_parte, |app, i| {
        LAVORO.with_borrow_mut(|l| {
            l.parte = i.max(0) as usize;
            l.attesa = None;
        });
        app.global::<Maschere>().set_scegliendo(-1);
        aggiorna(&app);
    });
    collega!(on_indietro, |app| indietro(&app));
    collega!(on_elimina, |app| elimina(&app));
    collega!(on_elimina_maschera, |app, i| {
        modifica(&app, |s, _| {
            if (i as usize) < s.masks.len() {
                s.masks.remove(i as usize);
            }
        });
        crate::aptica::vibra(TipoAptico::Conferma);
    });
    collega!(on_mostra_maschera, |app, i, v| modifica(&app, |s, _| {
        if let Some(m) = s.masks.get_mut(i as usize) {
            m.visible = v;
        }
    }));
    collega!(on_duplica, |app| {
        modifica(&app, |s, l| {
            if let Some(j) = indice(s, l).and_then(|i| maschere::duplica(s, i)) {
                l.scelta = Some(s.masks[j].id);
            }
        });
        crate::aptica::vibra(TipoAptico::Conferma);
    });
    collega!(on_inverti, |app| alla_scelta(&app, |m, _| m.invert =
        !m.invert));
    collega!(on_inverti_parte, |app| alla_scelta(&app, |m, l| {
        if let Some(c) = m.components.get_mut(l.parte) {
            c.invert = !c.invert;
        }
    }));
    collega!(on_cambia_misura, |app, v| punta(&app, |l| l.punta.misura =
        da_cursore(f64::from(v))));
    collega!(on_cambia_sfumatura, |app, v| punta(&app, |l| l
        .punta
        .sfumatura =
        f64::from(v)));
    collega!(on_cambia_flusso, |app, v| punta(&app, |l| l.punta.flusso =
        f64::from(v)));
    collega!(on_cambia_densita, |app, v| punta(&app, |l| l
        .punta
        .densita =
        f64::from(v)));
    collega!(on_cambia_automatica, |app, v| punta(&app, |l| l
        .punta
        .automatica =
        v));
    collega!(on_cambia_cancella, |app, v| punta(&app, |l| l.cancella = v));
    collega!(on_cambia_radiale, |app, v| alla_forma(&app, |f| {
        if let MaskShape::Radial { feather, .. } = f {
            *feather = f64::from(v);
        }
    }));
    collega!(on_cambia_bordo, |app, v| alla_forma(&app, |f| {
        if let MaskShape::Object { edge, .. } | MaskShape::Prompt { edge, .. } = f {
            *edge = f64::from(v);
        }
    }));
    collega!(on_cambia_affina, |app, v| alla_forma(&app, |f| {
        if let MaskShape::ColorRange { refine, .. } = f {
            *refine = f64::from(v);
        }
    }));
    collega!(on_togli_campione, |app, i| alla_forma(&app, |f| {
        // The last one stays: a range of no colour would take the whole mask away.
        if let MaskShape::ColorRange { samples, .. } = f
            && samples.len() > 1
            && (i as usize) < samples.len()
        {
            samples.remove(i as usize);
        }
    }));
    collega!(on_cambia_fascia, |app, a, b, c, d| alla_forma(&app, |f| {
        if let MaskShape::DepthRange {
            lo,
            hi,
            feather,
            hi_feather,
            ..
        } = f
        {
            let v = [a, b, c, d].map(f64::from);
            (*lo, *hi, *feather, *hi_feather) = (v[1], v[2], v[1] - v[0], v[3] - v[2]);
        } else if let MaskShape::LuminanceRange { .. } = f {
            // The four corners, left to right.
            let v = [a, b, c, d].map(f64::from);
            *f = MaskShape::LuminanceRange {
                lo: v[1],
                hi: v[2],
                lo_feather: v[1] - v[0],
                hi_feather: v[3] - v[2],
            };
        }
    }));
    collega!(on_cambia_velo, |app, v| punta(&app, |l| {
        l.velo = v;
        l.velo_da_solo = false;
    }));
    collega!(on_cambia_colore_velo, |app, i| punta(&app, |l| {
        l.colore = (i.max(0) as usize).min(COLORI.len() - 1);
        l.velo = true;
        l.velo_da_solo = false;
    }));
}

/// The chosen shape's lines and handles, or a mark for each mask.
pub fn disegna(d: &mut Disegno, q: &Inquadratura, vicino: f64) {
    LAVORO.with_borrow(|l| {
        STATO.with_borrow(|s| {
            let s = &s.impostazioni;
            if l.scelta.is_none() && l.attesa.is_none() {
                for m in &s.masks {
                    if let Some(p) = spillo(q, m) {
                        d.punto(p, false);
                    }
                }
                return;
            }
            let linea = LINEA.with_borrow(|l| l.0.clone());
            if linea.len() > 1 {
                d.linea(Tratto::Scelto, linea.iter().map(|p| q.da_maschere(*p)));
                return;
            }
            let segna = |d: &mut Disegno, si: &[Point], no: &[Point]| {
                let (linea, si) = intelligenti::dividi(si);
                if let Some(primo) = linea.first() {
                    let giro = linea.iter().chain([primo]);
                    d.linea(Tratto::Filo, giro.map(|p| q.da_maschere(*p)));
                }
                for p in si {
                    d.punto(q.da_maschere(*p), false);
                }
                for p in no {
                    d.punto(q.da_maschere(*p), true);
                }
            };
            let (si, no) = PUNTI.with_borrow(Clone::clone);
            if !si.is_empty() {
                segna(d, &si, &no);
                return;
            }
            let Some(f) = forma_scelta(s, l) else { return };
            if let MaskShape::Object { hint, exclude, .. } = &f {
                segna(d, hint, exclude);
                return;
            }
            match &f {
                MaskShape::Linear { start, end } => {
                    let (a, b) = (q.a_lunghi(*start), q.a_lunghi(*end));
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let n = dx.hypot(dy);
                    if n < 1e-4 {
                        return;
                    }
                    for (k, t) in [
                        (0.0, Tratto::Scelto),
                        (0.5, Tratto::Filo),
                        (1.0, Tratto::Scelto),
                    ] {
                        let (x, y) = (a.0 + dx * k, a.1 + dy * k);
                        // Far enough to cross the photo; in pieces, to bend with the lens.
                        d.linea(
                            t,
                            (-24..=24).map(|i| {
                                let u = f64::from(i) / 16.0;
                                q.da_maschere(q.da_lunghi(x - dy / n * u, y + dx / n * u))
                            }),
                        );
                    }
                }
                MaskShape::Radial {
                    feather, rx, ry, ..
                } if rx.max(*ry) > 0.004 => {
                    let mut giro = |t, k| {
                        d.linea(
                            t,
                            (0..=72).map(|i| {
                                let a = f64::from(i) * std::f64::consts::TAU / 72.0;
                                q.da_maschere(sull_ellisse(q, &f, a, k))
                            }),
                        );
                    };
                    giro(Tratto::Scelto, 1.0);
                    if *feather > 1.0 {
                        giro(Tratto::Filo, 1.0 - feather / 100.0);
                    }
                }
                _ => return,
            }
            for (p, presa) in maniglie(q, &f, vicino) {
                d.punto(
                    p,
                    l.presa.is_some_and(|k| {
                        std::mem::discriminant(&k) == std::mem::discriminant(&presa)
                    }),
                );
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kroma_motore::Foto;
    use std::sync::Arc;

    fn quadro() -> Inquadratura {
        let foto = Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: Arc::new(kroma_motore::Rgb32f {
                width: 300,
                height: 200,
                data: vec![[0.2; 3]; 300 * 200],
            }),
            info: Default::default(),
            meta: Default::default(),
            profilo: String::new(),
            pulita: None,
        };
        let mut s = DevelopSettings::default();
        s.crop.geometry.angle = 5.0;
        Inquadratura::nuova(&foto, &s)
    }

    fn colpo(x: f64, y: f64) -> Colpo {
        Colpo {
            x,
            y,
            presa: 0.02,
            alt: false,
        }
    }

    #[test]
    fn an_ellipse_follows_its_handles() {
        let q = quadro();
        let mut f = MaskShape::Radial {
            center: q.a_maschere(0.5, 0.5),
            rx: 0.2,
            ry: 0.1,
            angle: 30.0,
            feather: 50.0,
            invert: false,
        };
        for (p, presa) in maniglie(&q, &f, 0.02) {
            let trovata = sotto(&q, &f, &colpo(p.0, p.1)).expect("a handle");
            assert_eq!(
                std::mem::discriminant(&trovata),
                std::mem::discriminant(&presa)
            );
            // Held where it is, nothing changes.
            let prima = f.clone();
            sposta(
                &q,
                &mut f,
                trovata,
                q.a_maschere(p.0, p.1),
                &colpo(p.0, p.1),
            );
            if let (
                MaskShape::Radial { rx, ry, angle, .. },
                MaskShape::Radial {
                    rx: a,
                    ry: b,
                    angle: g,
                    ..
                },
            ) = (&f, &prima)
            {
                assert!((rx - a).abs() < 1e-6 && (ry - b).abs() < 1e-6);
                assert!((angle - g).abs() < 1.0, "{presa:?}: {angle} {g}");
            }
        }
        assert_eq!(sotto(&q, &f, &colpo(0.95, 0.05)), None);
    }

    #[test]
    fn moving_a_line_by_its_middle_keeps_its_direction() {
        let q = quadro();
        let mut f = MaskShape::Linear {
            start: q.a_maschere(0.3, 0.3),
            end: q.a_maschere(0.5, 0.5),
        };
        let c = colpo(0.41, 0.4);
        let presa = sotto(&q, &f, &c).expect("the middle");
        let c = colpo(0.61, 0.5);
        sposta(&q, &mut f, presa, q.a_maschere(c.x, c.y), &c);
        let MaskShape::Linear { start, end } = f else {
            unreachable!()
        };
        let (a, b) = (q.da_maschere(start), q.da_maschere(end));
        assert!((a.0 - 0.5).abs() < 1e-6 && (a.1 - 0.4).abs() < 1e-6);
        assert!((b.0 - 0.7).abs() < 1e-6 && (b.1 - 0.6).abs() < 1e-6);
    }
}
