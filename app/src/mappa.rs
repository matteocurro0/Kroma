//! The map: the photos of the grid where they were taken, on a world kept inside Kroma. Photos
//! without a place get one by a touch, or from a GPS track.

use crate::libreria;
use crate::ui::{FotoDelMucchio, MainWindow, Mappa, MucchioFoto, NomeLuogo, Tema, TipoAptico};
use kroma_motore::mappa::{self, Mucchio, Passo, Vista};
use kroma_motore::sidecar::Sidecar;
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Photos nearer than this are one pile, in points.
const PASSO: f64 = 64.0;
/// Pictures shown of a pile.
const STRISCIA: usize = 40;
/// How much more than the map is drawn on each side, so that moving finds it ready.
const BORDO: f64 = 0.25;

/// What was drawn: a view and its size in points.
#[derive(Clone, Copy, PartialEq)]
struct Disegnata {
    vista: Vista,
    w: f64,
    h: f64,
}

struct Stato {
    vista: Option<Vista>,
    w: f64,
    h: f64,
    /// The photos with a place, and where, in fractions of the world.
    foto: Vec<(PathBuf, (f64, f64))>,
    mucchi: Vec<Mucchio>,
    /// The zoom the piles were made at.
    lato: f64,
    /// The photos of the pile touched.
    scelte: Vec<PathBuf>,
    miniature: HashMap<PathBuf, slint::Image>,
    chieste: HashSet<PathBuf>,
    disegnata: Option<Disegnata>,
    /// A drawing is under way.
    disegna: bool,
    tema: bool,
    /// The user moved it: new photos do not move it again.
    mossa: bool,
    /// Where the last drag was, and when.
    dito: Option<(f64, f64, Instant)>,
    velocita: (f64, f64),
    /// A gentle zoom under way: how much is left (natural log), around which point.
    zoom: (f64, f64, f64),
    pizzico: f64,
    ultimo: Instant,
    orologio: Rc<Timer>,
    piccole: Rc<VecModel<MucchioFoto>>,
    nomi: Rc<VecModel<NomeLuogo>>,
    striscia: Rc<VecModel<FotoDelMucchio>>,
    traccia: Vec<Passo>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
    static APP: RefCell<slint::Weak<MainWindow>> = RefCell::new(slint::Weak::default());
}

fn con<R>(f: impl FnOnce(&mut Stato) -> R) -> Option<R> {
    STATO.with_borrow_mut(|s| s.as_mut().map(f))
}

pub fn avvia(app: &MainWindow) {
    APP.set(app.as_weak());
    let g = app.global::<Mappa>();
    let (piccole, nomi, striscia) = (
        Rc::new(VecModel::default()),
        Rc::new(VecModel::default()),
        Rc::new(VecModel::default()),
    );
    g.set_mucchi(ModelRc::from(piccole.clone()));
    g.set_luoghi(ModelRc::from(nomi.clone()));
    g.set_foto(ModelRc::from(striscia.clone()));
    STATO.set(Some(Stato {
        vista: None,
        w: 0.0,
        h: 0.0,
        foto: Vec::new(),
        mucchi: Vec::new(),
        lato: 0.0,
        scelte: Vec::new(),
        miniature: HashMap::new(),
        chieste: HashSet::new(),
        disegnata: None,
        disegna: false,
        tema: false,
        mossa: false,
        dito: None,
        velocita: (0.0, 0.0),
        zoom: (0.0, 0.0, 0.0),
        pizzico: 1.0,
        ultimo: Instant::now(),
        orologio: Rc::new(Timer::default()),
        piccole,
        nomi,
        striscia,
        traccia: Vec::new(),
    }));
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
    collega!(on_misura, |app, w, h| misura(
        &app,
        f64::from(w),
        f64::from(h)
    ));
    collega!(on_prendi, |_app| {
        con(|s| {
            s.velocita = (0.0, 0.0);
            s.zoom.0 = 0.0;
            s.dito = None;
        });
    });
    collega!(on_trascina, |app, x, y| trascina(
        &app,
        f64::from(x),
        f64::from(y)
    ));
    collega!(on_rilascia, |app| rilascia(&app));
    collega!(on_tocca, |app, x, y| tocca(
        &app,
        f64::from(x),
        f64::from(y)
    ));
    collega!(on_tutte, |app| {
        con(|s| s.mossa = false);
        inquadra(&app);
    });
    collega!(on_zoom, |app, k, x, y, piano| {
        let (k, x, y) = (f64::from(k), f64::from(x), f64::from(y));
        if piano {
            con(|s| s.zoom = (s.zoom.0 + k.ln(), x, y));
            muovi(&app);
        } else {
            zoom(&app, k, x, y);
        }
    });
    collega!(on_pizzico_inizio, |_app| {
        con(|s| {
            s.pizzico = 1.0;
            s.velocita = (0.0, 0.0);
            s.zoom.0 = 0.0;
            s.dito = None;
        });
    });
    collega!(on_pizzico, |app, scala, x, y| {
        let scala = f64::from(scala).max(0.01);
        let k = con(|s| scala / std::mem::replace(&mut s.pizzico, scala)).unwrap_or(1.0);
        // The two fingers also carry the map along.
        trascina(&app, f64::from(x), f64::from(y));
        zoom(&app, k, f64::from(x), f64::from(y));
    });
    collega!(on_tema_cambiato, |app| {
        con(|s| s.disegnata = None);
        disegna(&app);
    });
    collega!(on_apri, |app, i| apri(&app, i));
    collega!(on_in_griglia, |app| {
        let foto = con(|s| s.scelte.clone()).unwrap_or_default();
        app.global::<Mappa>().set_aperta(false);
        lascia(&app);
        libreria::mostra_trovate(&app, foto);
    });
    collega!(on_scegli, |app| {
        crate::aptica::vibra(TipoAptico::Scatto);
        libreria::scegli_queste(&app, &con(|s| s.scelte.clone()).unwrap_or_default());
    });
    collega!(on_togli_posto, |app| {
        let foto = con(|s| s.scelte.clone()).unwrap_or_default();
        libreria::cambia_file(
            &app,
            foto.into_iter()
                .map(|p| (p, |f: &mut Sidecar| f.luogo = None)),
        );
        lascia(&app);
        crate::archivio::aggiorna(&app);
    });
    collega!(on_lascia, |app| lascia(&app));
    collega!(on_scegli_traccia, |app, titolo| scegli_traccia(
        &app, &titolo
    ));
    collega!(on_cambia_fuso, |app, m| {
        crate::aptica::vibra(TipoAptico::Scatto);
        app.global::<Mappa>().set_fuso(m.clamp(-720, 840));
        conta(&app);
    });
    collega!(on_usa_traccia, |app| usa_traccia(&app));
}

/// The photos of the grid, or what is known of them, changed: read again once all is done.
pub fn cambiata() {
    let weak = APP.with_borrow(Clone::clone);
    Timer::single_shot(Duration::ZERO, move || {
        if let Some(app) = weak.upgrade().filter(|a| a.global::<Mappa>().get_aperta()) {
            rileggi(&app);
        }
    });
}

fn misura(app: &MainWindow, w: f64, h: f64) {
    if w < 1.0 || h < 1.0 {
        return;
    }
    let prima = con(|s| {
        let prima = s.vista.is_none();
        (s.w, s.h) = (w, h);
        s.vista = s.vista.map(|v| v.dentro(w, h));
        prima
    });
    if prima == Some(true) {
        rileggi(app);
    } else {
        mostra(app);
    }
}

/// The photos of the grid and their places.
fn rileggi(app: &MainWindow) {
    let griglia = libreria::in_griglia();
    let foto: Vec<(PathBuf, (f64, f64))> = griglia
        .iter()
        .filter_map(|p| {
            let [la, lo] = crate::archivio::scheda(p)?.luogo?;
            Some((p.clone(), mappa::a_mondo(la, lo)))
        })
        .collect();
    let g = app.global::<Mappa>();
    g.set_con(foto.len() as i32);
    g.set_senza((griglia.len() - foto.len()) as i32);
    let uguali = con(|s| {
        let uguali = s.foto == foto && s.vista.is_some();
        s.foto = foto;
        s.lato = 0.0;
        uguali
    });
    if con(|s| s.scelte.iter().any(|p| !griglia.contains(p))) == Some(true) {
        lascia(app);
    }
    if uguali == Some(true) || con(|s| s.mossa) == Some(true) {
        mostra(app);
    } else {
        inquadra(app);
    }
}

/// All the photos in sight.
fn inquadra(app: &MainWindow) {
    con(|s| {
        if s.w > 0.0 {
            let punti: Vec<_> = s.foto.iter().map(|f| f.1).collect();
            s.vista = Some(Vista::di_tutti(&punti, s.w, s.h));
            s.velocita = (0.0, 0.0);
            s.zoom.0 = 0.0;
        }
    });
    mostra(app);
}

fn sposta(s: &mut Stato, dx: f64, dy: f64) {
    if let Some(v) = &mut s.vista {
        v.x -= dx / v.lato;
        v.y -= dy / v.lato;
        *v = v.dentro(s.w, s.h);
        s.mossa = true;
    }
}

/// The finger is at (`x`, `y`): the map follows it.
fn trascina(app: &MainWindow, x: f64, y: f64) {
    con(|s| {
        let ora = Instant::now();
        if let Some((px, py, quando)) = s.dito {
            let (dx, dy) = (x - px, y - py);
            sposta(s, dx, dy);
            let t = (ora - quando).as_secs_f64().max(0.004);
            // The latest movements count most.
            let k = (t / 0.04).min(1.0);
            s.velocita.0 += (dx / t - s.velocita.0) * k;
            s.velocita.1 += (dy / t - s.velocita.1) * k;
        }
        s.dito = Some((x, y, ora));
    });
    mostra(app);
}

/// Let go: it glides to a stop.
fn rilascia(app: &MainWindow) {
    let va = con(|s| {
        let fermo = s
            .dito
            .take()
            .is_none_or(|(_, _, t)| t.elapsed() > Duration::from_millis(80));
        if fermo || s.velocita.0.hypot(s.velocita.1) < 60.0 {
            s.velocita = (0.0, 0.0);
        }
        s.velocita != (0.0, 0.0)
    });
    if va == Some(true) {
        muovi(app);
    }
}

fn zoom(app: &MainWindow, k: f64, x: f64, y: f64) {
    con(|s| {
        s.vista = s.vista.map(|v| v.verso(k, x, y, s.w, s.h));
        s.mossa = true;
    });
    mostra(app);
}

/// Carries on what is moving by itself, a frame at a time.
fn muovi(app: &MainWindow) {
    let Some(t) = con(|s| {
        s.ultimo = Instant::now();
        s.orologio.clone()
    }) else {
        return;
    };
    if t.running() {
        return;
    }
    let weak = app.as_weak();
    t.start(TimerMode::Repeated, Duration::from_millis(8), move || {
        let Some(app) = weak.upgrade() else { return };
        con(|s| {
            let dt = s.ultimo.elapsed().as_secs_f64().min(0.05);
            s.ultimo = Instant::now();
            let (vx, vy) = s.velocita;
            if vx != 0.0 || vy != 0.0 {
                sposta(s, vx * dt, vy * dt);
                let k = (-dt * 4.5).exp();
                s.velocita = (vx * k, vy * k);
                if s.velocita.0.hypot(s.velocita.1) < 12.0 {
                    s.velocita = (0.0, 0.0);
                }
            }
            let (resta, x, y) = s.zoom;
            if resta != 0.0 {
                let fa = if resta.abs() < 0.004 {
                    resta
                } else {
                    resta * (1.0 - (-dt * 14.0).exp())
                };
                s.zoom.0 -= fa;
                s.vista = s.vista.map(|v| v.verso(fa.exp(), x, y, s.w, s.h));
                s.mossa = true;
            }
            if s.velocita == (0.0, 0.0) && s.zoom.0 == 0.0 {
                s.orologio.stop();
            }
        });
        mostra(&app);
    });
}

/// Puts everything where it is now.
fn mostra(app: &MainWindow) {
    let g = app.global::<Mappa>();
    let mancano = con(|s| {
        let Some(v) = s.vista else {
            return Vec::new();
        };
        if let Some(d) = s.disegnata {
            let angolo = d.vista.sotto(0.0, 0.0, d.w, d.h);
            let (x, y) = v.posto(angolo, s.w, s.h);
            let k = v.lato / d.vista.lato;
            g.set_ix(x as f32);
            g.set_iy(y as f32);
            g.set_iw((d.w * k) as f32);
            g.set_ih((d.h * k) as f32);
        }
        if s.lato != v.lato {
            let punti: Vec<_> = s.foto.iter().map(|f| f.1).collect();
            s.mucchi = mappa::mucchi(&punti, v.lato, PASSO);
            s.lato = v.lato;
        }
        let vede =
            |x: f64, y: f64| (-40.0..s.w + 40.0).contains(&x) && (-40.0..s.h + 40.0).contains(&y);
        let mut mancano = Vec::new();
        let scelte: HashSet<&PathBuf> = s.scelte.iter().collect();
        let righe: Vec<MucchioFoto> = s
            .mucchi
            .iter()
            .filter_map(|m| {
                let (x, y) = v.posto(m.dove, s.w, s.h);
                if !vede(x, y) {
                    return None;
                }
                let prima = &s.foto[m.foto[0]].0;
                let immagine = s.miniature.get(prima).cloned();
                if immagine.is_none() {
                    mancano.push(prima.clone());
                }
                Some(MucchioFoto {
                    x: x as f32,
                    y: y as f32,
                    quante: m.foto.len() as i32,
                    pronta: immagine.is_some(),
                    immagine: immagine.unwrap_or_default(),
                    scelto: !scelte.is_empty()
                        && m.foto.iter().any(|&i| scelte.contains(&s.foto[i].0)),
                })
            })
            .collect();
        aggiorna(&s.piccole, righe);
        let codice = crate::i18n::codice();
        let nomi = mappa::luoghi(&v, s.w, s.h, codice, |n| n.chars().count() as f64 * 7.0)
            .into_iter()
            .map(|(l, x, y)| NomeLuogo {
                nome: l.nome_in(codice).into(),
                x: x as f32,
                y: y as f32,
                grande: l.abitanti > 1_000_000,
            })
            .collect();
        aggiorna(&s.nomi, nomi);
        mancano
    });
    chiedi(app, mancano.unwrap_or_default());
    disegna(app);
}

/// The rows that changed, and only those: the others' elements stay as they are.
fn aggiorna<T: Clone + PartialEq + 'static>(m: &VecModel<T>, righe: Vec<T>) {
    use slint::Model;
    if m.row_count() != righe.len() {
        m.set_vec(righe);
        return;
    }
    for (i, r) in righe.into_iter().enumerate() {
        if m.row_data(i).as_ref() != Some(&r) {
            m.set_row_data(i, r);
        }
    }
}

/// Draws the map again when what is drawn is not enough, one drawing at a time.
fn disegna(app: &MainWindow) {
    let chiaro = app.global::<Tema>().get_chiaro();
    let densita = f64::from(app.window().scale_factor());
    let Some(Some(d)) = con(|s| {
        let v = s.vista?;
        let basta = s.disegnata.is_some_and(|d| {
            let k = v.lato / d.vista.lato;
            let (x, y) = v.posto(d.vista.sotto(0.0, 0.0, d.w, d.h), s.w, s.h);
            // Beyond the world's edge there is nothing to draw.
            let (wx, wy) = v.posto((0.0, 0.0), s.w, s.h);
            let (fx, fy) = v.posto((1.0, 1.0), s.w, s.h);
            (0.999..1.001).contains(&k)
                && x <= wx.max(0.0) + 0.5
                && y <= wy.max(0.0) + 0.5
                && x + d.w * k >= fx.min(s.w) - 0.5
                && y + d.h * k >= fy.min(s.h) - 0.5
        });
        if s.disegna || (basta && s.tema == chiaro) || s.w < 1.0 {
            return None;
        }
        s.disegna = true;
        s.tema = chiaro;
        Some(Disegnata {
            vista: v,
            w: (s.w * (1.0 + 2.0 * BORDO)).round(),
            h: (s.h * (1.0 + 2.0 * BORDO)).round(),
        })
    }) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let v = Vista {
            lato: d.vista.lato * densita,
            ..d.vista
        };
        let (w, h) = (
            (d.w * densita).round() as usize,
            (d.h * densita).round() as usize,
        );
        let img = mappa::disegna(&v, w, h, densita, chiaro);
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            img.data.as_flattened(),
            w as u32,
            h as u32,
        );
        let _ = weak.upgrade_in_event_loop(move |app| {
            con(|s| {
                s.disegna = false;
                s.disegnata = Some(d);
            });
            app.global::<Mappa>()
                .set_immagine(slint::Image::from_rgba8(buf));
            mostra(&app);
        });
    });
}

/// Makes the pictures of `foto` that are not there yet.
fn chiedi(app: &MainWindow, foto: Vec<PathBuf>) {
    let nuove: Vec<PathBuf> = con(|s| {
        foto.into_iter()
            .filter(|p| !s.miniature.contains_key(p) && s.chieste.insert(p.clone()))
            .collect()
    })
    .unwrap_or_default();
    if nuove.is_empty() {
        return;
    }
    let cache = libreria::config().map(|c| c.join("miniature"));
    let weak = app.as_weak();
    std::thread::spawn(move || {
        for p in nuove {
            let Some(img) = libreria::piccola(&p, cache.as_deref()) else {
                continue;
            };
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                img.data.as_flattened(),
                img.width as u32,
                img.height as u32,
            );
            let _ = weak.upgrade_in_event_loop(move |app| {
                con(|s| s.miniature.insert(p, slint::Image::from_rgba8(buf)));
                mostra_scelte(&app);
                mostra(&app);
            });
        }
    });
}

/// A touch: a pile is chosen, or the photos selected are put there.
fn tocca(app: &MainWindow, x: f64, y: f64) {
    let g = app.global::<Mappa>();
    if g.get_mettendo() {
        g.set_mettendo(false);
        let Some(Some(p)) = con(|s| s.vista.map(|v| v.sotto(x, y, s.w, s.h))) else {
            return;
        };
        let (la, lo) = mappa::da_mondo(p.0, p.1);
        let foto = libreria::scelte();
        metti(app, foto.into_iter().map(|f| (f, [la, lo])).collect());
        crate::aptica::vibra(TipoAptico::Conferma);
        return;
    }
    let preso = con(|s| {
        let v = s.vista?;
        s.mucchi
            .iter()
            .map(|m| {
                let (px, py) = v.posto(m.dove, s.w, s.h);
                // Its picture stands above the place.
                ((px - x).hypot(py - 30.0 - y), m)
            })
            .filter(|(d, _)| *d < 36.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m)| {
                m.foto
                    .iter()
                    .map(|&i| s.foto[i].0.clone())
                    .collect::<Vec<_>>()
            })
    })
    .flatten();
    match preso {
        Some(f) => {
            crate::aptica::vibra(TipoAptico::Tocco);
            con(|s| s.scelte = f);
            mostra_scelte(app);
            mostra(app);
        }
        None => lascia(app),
    }
}

/// No pile is chosen any more.
fn lascia(app: &MainWindow) {
    con(|s| s.scelte.clear());
    mostra_scelte(app);
    mostra(app);
}

/// The card of the pile touched.
fn mostra_scelte(app: &MainWindow) {
    let g = app.global::<Mappa>();
    let foto = con(|s| {
        let righe = s
            .scelte
            .iter()
            .take(STRISCIA)
            .map(|p| {
                let i = s.miniature.get(p).cloned();
                FotoDelMucchio {
                    pronta: i.is_some(),
                    immagine: i.unwrap_or_default(),
                }
            })
            .collect();
        aggiorna(&s.striscia, righe);
        s.scelte.clone()
    })
    .unwrap_or_default();
    g.set_quante(foto.len() as i32);
    if foto.is_empty() {
        return;
    }
    let schede: Vec<_> = foto
        .iter()
        .filter_map(|p| crate::archivio::scheda(p))
        .collect();
    g.set_date(schede.iter().any(|s| s.luogo_dato));
    let posto = schede.iter().find_map(|s| s.luogo);
    g.set_dove(posto.map(nome).unwrap_or_default().into());
    chiedi(app, foto.into_iter().take(STRISCIA).collect());
}

/// The town of a place, its region and country, in the user's language; far from any, where it is.
pub fn nome([la, lo]: [f64; 2]) -> String {
    let codice = crate::i18n::codice();
    mappa::vicino(la, lo).map_or_else(
        || format!("{la:.3}, {lo:.3}"),
        |l| {
            let (n, stato) = (l.nome_in(codice), l.stato_in(codice));
            if l.regione.is_empty() || l.regione == n || l.regione == l.nome {
                format!("{n}, {stato}")
            } else {
                format!("{n}, {}, {stato}", l.regione)
            }
        },
    )
}

/// Opens photo `i` of the pile touched.
fn apri(app: &MainWindow, i: i32) {
    let foto = usize::try_from(i)
        .ok()
        .and_then(|i| con(|s| s.scelte.get(i).cloned()).flatten());
    if let Some(r) = foto.and_then(|f| libreria::in_griglia().iter().position(|p| *p == f)) {
        libreria::apri(app, r);
    }
}

/// Writes where photos were taken, and shows them there.
fn metti(app: &MainWindow, posti: Vec<(PathBuf, [f64; 2])>) {
    crate::archivio::messe(&posti);
    libreria::cambia_file(
        app,
        posti
            .into_iter()
            .map(|(p, q)| (p, move |f: &mut Sidecar| f.luogo = Some(q))),
    );
    libreria::mostra_valutazione(app);
    rileggi(app);
}

// ---- The GPS track ----------------------------------------------------------------------------

fn e_gpx(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gpx"))
}

/// Which track: chosen on a computer; on a phone, all those in the photos' folders.
fn scegli_traccia(app: &MainWindow, titolo: &str) {
    let weak = app.as_weak();
    let titolo = titolo.to_owned();
    let (cartelle, _) = libreria::cartelle();
    std::thread::spawn(move || {
        #[cfg(not(target_os = "android"))]
        let file = if std::env::var("KROMA_SCELTA").is_ok_and(|v| v == "2") {
            None
        } else {
            let Some(f) = rfd::FileDialog::new()
                .set_title(&titolo)
                .add_filter("GPX", &["gpx", "GPX"])
                .pick_files()
            else {
                return;
            };
            Some(f)
        };
        #[cfg(target_os = "android")]
        let file: Option<Vec<PathBuf>> = {
            let _ = titolo;
            None
        };
        let file = file.unwrap_or_else(|| {
            cartelle
                .iter()
                .flat_map(|c| kroma_motore::archivio::trova(c, &e_gpx))
                .collect()
        });
        let mut t: Vec<Passo> = file
            .iter()
            .filter_map(|f| std::fs::read(f).ok())
            .flat_map(|b| mappa::gpx(&String::from_utf8_lossy(&b)))
            .collect();
        t.sort_by_key(|p| p.0);
        let nome = file
            .iter()
            .filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned()))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Mappa>();
            g.set_traccia(nome.into());
            g.set_traccia_vuota(t.is_empty());
            let quando: Vec<i64> = senza_posto().into_iter().map(|(_, t)| t).collect();
            // What the cameras wrote, else what fits.
            let scritto = libreria::in_griglia()
                .iter()
                .find_map(|p| crate::archivio::scheda(p)?.fuso);
            let fuso = scritto.unwrap_or_else(|| mappa::fuso(&t, &quando));
            g.set_fuso(fuso);
            g.set_fuso_base(fuso);
            con(|s| s.traccia = t);
            conta(&app);
            g.set_traccia_aperta(true);
        });
    });
}

/// The photos to be put on the track, and when they were taken: those selected, else all those
/// of the grid the camera gave no place.
fn senza_posto() -> Vec<(PathBuf, i64)> {
    let scelte = libreria::scelte();
    let tutte = scelte.len() < 2;
    if tutte {
        libreria::in_griglia()
    } else {
        scelte
    }
    .into_iter()
    .filter_map(|p| {
        let s = crate::archivio::scheda(&p)?;
        let t = s.secondi? + s.spostata;
        (s.luogo.is_none() || s.luogo_dato || !tutte).then_some((p, t))
    })
    .collect()
}

fn sulla_traccia(app: &MainWindow) -> (Vec<(PathBuf, [f64; 2])>, usize) {
    let fuso = i64::from(app.global::<Mappa>().get_fuso()) * 60;
    let foto = senza_posto();
    let n = foto.len();
    let posti = con(|s| {
        foto.into_iter()
            .filter_map(|(p, t)| {
                let (la, lo) = mappa::sulla_traccia(&s.traccia, t - fuso)?;
                Some((p, [la, lo]))
            })
            .collect()
    });
    (posti.unwrap_or_default(), n)
}

fn conta(app: &MainWindow) {
    let (posti, n) = sulla_traccia(app);
    let g = app.global::<Mappa>();
    g.set_trovate(posti.len() as i32);
    g.set_tutte_loro(n as i32);
}

fn usa_traccia(app: &MainWindow) {
    let (posti, _) = sulla_traccia(app);
    app.global::<Mappa>().set_traccia_aperta(false);
    con(|s| s.mossa = false);
    crate::aptica::vibra(TipoAptico::Conferma);
    metti(app, posti);
}
