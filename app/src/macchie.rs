//! The retouching tool: a tap heals or clones a spot from the best place nearby, a drag paints
//! a longer one; spots and their sources are moved on the photo. Sensor dust is found by itself,
//! looked for in a high-contrast view, and healed on other photos at the same place.

use crate::sviluppo::STATO;
use crate::tela::{self, Colpo, Disegno};
use crate::ui::{Macchie, MainWindow, TipoAptico};
use crate::{cancella, occhi};
use kroma_motore::inquadratura::Inquadratura;
use kroma_motore::macchie::{self, MISURA, Punta, Spot, SpotMode, Verso};
use kroma_motore::{DevelopSettings, Foto};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::Arc;

/// What the pointer holds.
#[derive(Clone, Debug)]
enum Presa {
    /// A new spot being tapped or painted: its points, on the photo.
    Nuova(Vec<(f64, f64)>),
    /// A spot, taken this far from its first point.
    Macchia(f64, f64),
    /// Its source, taken this far from the source's first point.
    Sorgente(f64, f64),
    /// Its edge: the radius changes.
    Bordo,
}

struct Stato {
    punta: Punta,
    scelta: Option<usize>,
    presa: Option<Presa>,
    /// Copied spots, and how their photo stood.
    appunti: Option<(Vec<Spot>, Verso)>,
}

thread_local! {
    static LAVORO: RefCell<Stato> = const { RefCell::new(Stato {
        punta: Punta { misura: 0.012, sfumatura: 50.0, opacita: 100.0, clona: false },
        scelta: None,
        presa: None,
        appunti: None,
    }) };
}

/// The size slider, 0…100, is logarithmic: small spots need the finer steps.
fn a_cursore(misura: f64) -> f64 {
    100.0 * (misura / MISURA.0).ln() / (MISURA.1 / MISURA.0).ln()
}

fn da_cursore(v: f64) -> f64 {
    MISURA.0 * (MISURA.1 / MISURA.0).powf(v.clamp(0.0, 100.0) / 100.0)
}

/// Applies `f` to the open photo's settings; true when they changed.
fn modifica(app: &MainWindow, f: impl FnOnce(&mut DevelopSettings, &Foto)) -> bool {
    let cambiato = STATO.with_borrow_mut(|s| {
        let Some(foto) = s.foto.clone() else {
            return false;
        };
        let prima = s.impostazioni.spots.clone();
        f(&mut s.impostazioni, &foto);
        s.impostazioni.spots != prima
    });
    if cambiato {
        crate::modifiche::segna();
        crate::modifiche::aggiorna_pulsanti(app);
    }
    aggiorna(app);
    app.window().request_redraw();
    cambiato
}

/// The tool opened, or the photo changed under it.
pub fn inizia(app: &MainWindow) {
    LAVORO.with_borrow_mut(|l| {
        l.scelta = None;
        l.presa = None;
    });
    occhi::inizia();
    cancella::inizia();
    aggiorna(app);
}

/// The brush's ring at the size the photo is now shown.
pub fn ripunta(app: &MainWindow) {
    let p = LAVORO.with_borrow(|l| l.punta);
    tela::punta(app, p.misura, p.sfumatura);
}

/// Shows the brush, the chosen spot's values and what can be done.
pub fn aggiorna(app: &MainWindow) {
    let g = app.global::<Macchie>();
    let quante = STATO.with_borrow(|s| s.impostazioni.spots.len());
    let (punta, scelta, appunti) = LAVORO.with_borrow_mut(|l| {
        if l.scelta.is_some_and(|i| i >= quante) {
            l.scelta = None;
        }
        (l.punta, l.scelta, l.appunti.is_some())
    });
    g.set_quante(quante as i32);
    g.set_scelta(scelta.map_or(-1, |i| i as i32));
    g.set_misura(a_cursore(punta.misura) as f32);
    g.set_sfumatura(punta.sfumatura as f32);
    g.set_opacita(punta.opacita as f32);
    g.set_clona(punta.clona);
    g.set_puo_incollare(appunti);
    tela::punta(app, punta.misura, punta.sfumatura);
    cancella::aggiorna(app);
    // It draws the outlines too.
    occhi::aggiorna(app);
}

/// Chooses spot `i`: the brush takes its values.
fn scegli(l: &mut Stato, spots: &[Spot], i: Option<usize>) {
    l.scelta = i;
    if let Some(t) = i.and_then(|i| spots.get(i)) {
        l.punta = Punta {
            misura: t.size,
            sfumatura: t.feather,
            opacita: t.opacity,
            clona: t.mode == SpotMode::Clone,
        };
    }
}

fn distanza(punti: impl Iterator<Item = (f64, f64)>, x: f64, y: f64, aspetto: f64) -> f64 {
    punti
        .map(|(a, b)| (a - x).hypot((b - y) / aspetto))
        .fold(f64::INFINITY, f64::min)
}

/// What is under (`x`, `y`), a point of the whole picture; `presa` is how near counts, as a
/// fraction of its width.
fn sotto(
    spots: &[Spot],
    scelta: Option<usize>,
    q: &Inquadratura,
    (x, y): (f64, f64),
    presa: f64,
) -> Option<(usize, Presa)> {
    let a = q.aspetto();
    let forma = |t: &Spot, o: (f64, f64)| -> Vec<(f64, f64)> {
        t.points
            .iter()
            .map(|p| {
                let mut p = *p;
                (p.x, p.y) = (p.x + o.0, p.y + o.1);
                q.da_macchie(p)
            })
            .collect()
    };
    if let Some((i, t)) = scelta.and_then(|i| Some((i, spots.get(i)?))) {
        let r = q.larghezza(t.size);
        if t.points.len() == 1 && r > 1.6 * presa {
            let d = distanza(forma(t, (0.0, 0.0)).into_iter(), x, y, a);
            if (d - r).abs() < 0.45 * presa {
                return Some((i, Presa::Bordo));
            }
        }
        if let Some(o) = t.source_offset {
            let v = forma(t, (o.x, o.y));
            if distanza(v.iter().copied(), x, y, a) < r.max(presa) {
                return Some((i, Presa::Sorgente(v[0].0 - x, v[0].1 - y)));
            }
        }
    }
    spots.iter().enumerate().rev().find_map(|(i, t)| {
        let v = forma(t, (0.0, 0.0));
        (distanza(v.iter().copied(), x, y, a) < q.larghezza(t.size).max(presa))
            .then(|| (i, Presa::Macchia(v[0].0 - x, v[0].1 - y)))
    })
}

/// The pointer went down.
pub fn premi(app: &MainWindow, c: &Colpo) {
    if cancella::attiva(app) {
        let r = LAVORO.with_borrow(|l| l.punta.misura);
        return cancella::premi(app, c, r);
    }
    if occhi::attivi(app) {
        let r = LAVORO.with_borrow(|l| l.punta.misura);
        return occhi::premi(app, c, r);
    }
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let nascosti = app.global::<crate::ui::Tela>().get_nascosti();
    LAVORO.with_borrow_mut(|l| {
        STATO.with_borrow(|s| {
            let spots = &s.impostazioni.spots;
            let trovata = if nascosti {
                None
            } else {
                sotto(spots, l.scelta, &q, (c.x, c.y), c.presa)
            };
            if let Some((i, presa)) = trovata {
                scegli(l, spots, Some(i));
                l.presa = Some(presa);
            } else {
                l.scelta = None;
                l.presa = Some(Presa::Nuova(vec![(c.x, c.y)]));
            }
        });
    });
    crate::aptica::vibra(TipoAptico::Tocco);
    // A spot that came from another photo finds its source here now that it is looked at.
    if let Some(i) = LAVORO.with_borrow(|l| l.scelta)
        && STATO.with_borrow(|s| {
            s.impostazioni
                .spots
                .get(i)
                .is_some_and(|t| t.source_offset.is_none())
        })
    {
        modifica(app, |s, f| {
            s.spots[i].source_offset = macchie::sorgente(s, f, &s.spots[i], None);
        });
    }
    aggiorna(app);
}

/// The pointer moved while down.
pub fn muovi(app: &MainWindow, c: &Colpo) {
    if cancella::attiva(app) {
        return cancella::muovi(app, c);
    }
    if occhi::attivi(app) {
        return occhi::muovi(app, c);
    }
    let Some(q) = tela::inquadratura() else {
        return;
    };
    let Some((presa, scelta)) = LAVORO.with_borrow_mut(|l| {
        if let Some(Presa::Nuova(v)) = &mut l.presa {
            let u = v[v.len() - 1];
            // A finger that trembles is still a tap.
            let soglia = if v.len() == 1 { c.presa * 0.5 } else { 0.0 };
            if (u.0 - c.x).hypot((u.1 - c.y) / q.aspetto()) > soglia {
                v.push((c.x, c.y));
            }
            return None;
        }
        l.presa.clone().zip(l.scelta)
    }) else {
        tela::ridisegna(app);
        return;
    };
    let mut raggio = None;
    modifica(app, |s, _| {
        let Some(t) = s.spots.get_mut(scelta) else {
            return;
        };
        let primo = t.points[0];
        match presa {
            Presa::Macchia(dx, dy) => {
                let p = q.a_macchie((c.x + dx).clamp(0.0, 1.0), (c.y + dy).clamp(0.0, 1.0));
                for k in &mut t.points {
                    (k.x, k.y) = (k.x + p.x - primo.x, k.y + p.y - primo.y);
                }
            }
            Presa::Sorgente(dx, dy) => {
                let mut p = q.a_macchie((c.x + dx).clamp(0.0, 1.0), (c.y + dy).clamp(0.0, 1.0));
                (p.x, p.y) = (p.x - primo.x, p.y - primo.y);
                t.source_offset = Some(p);
            }
            Presa::Bordo => {
                let (a, b) = q.da_macchie(primo);
                let r = q.in_lunghi((a - c.x).hypot((b - c.y) / q.aspetto()));
                t.size = r.clamp(MISURA.0, MISURA.1);
                raggio = Some(t.size);
            }
            Presa::Nuova(_) => {}
        }
    });
    if let Some(r) = raggio {
        LAVORO.with_borrow_mut(|l| l.punta.misura = r);
        aggiorna(app);
    }
}

/// The pointer went up: a new spot takes its place.
pub fn rilascia(app: &MainWindow) {
    if cancella::attiva(app) {
        return cancella::rilascia(app);
    }
    if occhi::attivi(app) {
        return occhi::rilascia(app);
    }
    let (presa, punta) = LAVORO.with_borrow_mut(|l| (l.presa.take(), l.punta));
    if let Some(Presa::Nuova(v)) = presa
        && let Some(q) = tela::inquadratura()
    {
        let punti: Vec<_> = v.iter().map(|&(x, y)| q.a_macchie(x, y)).collect();
        let mut nuova = None;
        modifica(app, |s, f| nuova = macchie::aggiungi(s, f, &punti, punta));
        LAVORO.with_borrow_mut(|l| l.scelta = nuova);
        crate::aptica::vibra(TipoAptico::Scatto);
        aggiorna(app);
    }
    tela::ridisegna(app);
}

/// The gesture became something else (two fingers): nothing is added.
pub fn lascia(app: &MainWindow) {
    if cancella::attiva(app) {
        return cancella::lascia(app);
    }
    if occhi::attivi(app) {
        return occhi::rilascia(app);
    }
    LAVORO.with_borrow_mut(|l| l.presa = None);
    tela::ridisegna(app);
}

/// Which pointer shows over (`x`, `y`).
pub fn puntatore(c: &Colpo) -> tela::Puntatore {
    let Some(q) = tela::inquadratura() else {
        return tela::Puntatore::Punta;
    };
    let scelta = LAVORO.with_borrow(|l| l.scelta);
    let sotto =
        STATO.with_borrow(|s| sotto(&s.impostazioni.spots, scelta, &q, (c.x, c.y), c.presa));
    match sotto {
        None => tela::Puntatore::Punta,
        Some((_, Presa::Bordo)) => tela::Puntatore::Misura,
        Some(_) => tela::Puntatore::Sposta,
    }
}

/// Changes the brush, and the chosen spot with it.
fn cambia_punta(app: &MainWindow, f: impl Fn(&mut Punta)) {
    let (p, scelta) = LAVORO.with_borrow_mut(|l| {
        f(&mut l.punta);
        (l.punta, l.scelta)
    });
    modifica(app, |s, _| {
        if let Some(t) = scelta.and_then(|i| s.spots.get_mut(i)) {
            t.size = p.misura;
            t.feather = p.sfumatura;
            t.opacity = p.opacita;
            t.mode = macchie::modo(p.clona);
        }
    });
}

/// The wheel or the bracket keys: `passi` up is bigger.
pub fn ingrandisci(app: &MainWindow, passi: f64) {
    cambia_punta(app, |p| {
        p.misura = da_cursore(a_cursore(p.misura) + 2.5 * passi);
    });
}

/// The chosen spot goes away.
pub fn elimina(app: &MainWindow) {
    if cancella::attiva(app) {
        return cancella::elimina(app, false);
    }
    if occhi::attivi(app) {
        return occhi::elimina(app, false);
    }
    let Some(i) = LAVORO.with_borrow_mut(|l| l.scelta.take()) else {
        return;
    };
    modifica(app, |s, _| {
        if i < s.spots.len() {
            s.spots.remove(i);
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// Nothing chosen any more; false when nothing was.
pub fn deseleziona(app: &MainWindow) -> bool {
    if cancella::attiva(app) {
        return cancella::deseleziona(app);
    }
    if occhi::attivi(app) {
        return occhi::deseleziona(app);
    }
    let c = LAVORO.with_borrow_mut(|l| l.scelta.take()).is_some();
    aggiorna(app);
    c
}

/// Another source for the chosen spot.
fn altra_sorgente(app: &MainWindow) {
    let Some(i) = LAVORO.with_borrow(|l| l.scelta) else {
        return;
    };
    modifica(app, |s, f| {
        let Some(t) = s.spots.get(i).cloned() else {
            return;
        };
        if let Some(o) = macchie::sorgente(s, f, &t, t.source_offset) {
            s.spots[i].source_offset = Some(o);
        }
    });
}

/// Looks for dust on a thread of its own, and heals what it finds.
fn cerca_polvere(app: &MainWindow) {
    let g = app.global::<Macchie>();
    if g.get_cercando() {
        return;
    }
    let Some((foto, mut s)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    g.set_cercando(true);
    g.set_trovate(-1);
    let sensibilita = f64::from(g.get_soglia());
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let prima = s.spots.len();
        let n = macchie::trova_polvere(&mut s, &foto, sensibilita);
        let nuove = s.spots.split_off(prima);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Macchie>();
            g.set_cercando(false);
            let ancora =
                STATO.with_borrow(|st| st.foto.as_ref().is_some_and(|f| Arc::ptr_eq(f, &foto)));
            if ancora {
                g.set_trovate(n as i32);
                modifica(&app, |s, _| s.spots.extend(nuove));
                crate::aptica::vibra(TipoAptico::Conferma);
            }
        });
    });
}

/// Heals the open photo's spots on every picked photo of the folder too, at the same place on
/// the sensor.
fn sulle_scelte(app: &MainWindow) {
    let g = app.global::<Macchie>();
    let dati = STATO.with_borrow(|s| {
        s.foto.as_ref().map(|f| {
            (
                f.percorso.clone(),
                s.impostazioni.spots.clone(),
                Verso::di(f, &s.impostazioni),
            )
        })
    });
    let Some((aperta, spots, da)) = dati else {
        return;
    };
    let foto: Vec<_> = crate::libreria::percorsi(true)
        .into_iter()
        .filter(|p| *p != aperta)
        .collect();
    if foto.is_empty() || g.get_copiando() {
        g.set_copiate(0);
        return;
    }
    g.set_copiando(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut fatte = Vec::new();
        for p in foto {
            let esito = crate::modifiche::modifica_file(&p, "@macchie", |s| {
                let a = Verso::di_file(&p, s).map_err(|e| e.to_string())?;
                macchie::unisci(&mut s.spots, macchie::per_altra(&spots, da, a));
                Ok(())
            });
            match esito {
                Ok(f) => fatte.push((p, f)),
                Err(e) => avviso!("cannot copy the spots to {}: {e}", p.display()),
            }
        }
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<Macchie>();
            g.set_copiando(false);
            g.set_copiate(fatte.len() as i32);
            crate::libreria::cambiate(&app, fatte);
            crate::aptica::vibra(TipoAptico::Conferma);
        });
    });
}

/// Connects the panel.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Macchie>();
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
    collega!(on_cambia_misura, |app, v| cambia_punta(&app, |p| p
        .misura =
        da_cursore(f64::from(v))));
    collega!(on_cambia_sfumatura, |app, v| cambia_punta(&app, |p| p
        .sfumatura =
        f64::from(v)));
    collega!(on_cambia_opacita, |app, v| cambia_punta(&app, |p| p
        .opacita =
        f64::from(v)));
    collega!(on_cambia_modo, |app, c| cambia_punta(&app, |p| p.clona = c));
    collega!(on_altra_sorgente, |app| altra_sorgente(&app));
    collega!(on_elimina, |app| elimina(&app));
    collega!(on_elimina_tutte, |app| {
        LAVORO.with_borrow_mut(|l| l.scelta = None);
        if modifica(&app, |s, _| s.spots.clear()) {
            crate::aptica::vibra(TipoAptico::Conferma);
        }
    });
    collega!(on_occhi_cambiati, |app| {
        LAVORO.with_borrow_mut(|l| l.scelta = None);
        occhi::inizia();
        cancella::inizia();
        aggiorna(&app);
    });
    collega!(on_cambia_occhio, |app, che, v| occhi::cambia(
        &app,
        che,
        f64::from(v)
    ));
    collega!(on_elimina_occhi, |app| occhi::elimina(&app, true));
    collega!(on_cerca_polvere, |app| cerca_polvere(&app));
    collega!(on_vista_cambiata, |app| crate::sviluppo::polvere_cambiata(
        &app
    ));
    collega!(on_copia, |app| {
        let v = STATO.with_borrow(|s| {
            let f = s.foto.as_ref()?;
            Some((s.impostazioni.spots.clone(), Verso::di(f, &s.impostazioni)))
        });
        LAVORO.with_borrow_mut(|l| l.appunti = v);
        crate::aptica::vibra(TipoAptico::Scatto);
        aggiorna(&app);
    });
    collega!(on_incolla, |app| {
        if let Some((spots, da)) = LAVORO.with_borrow(|l| l.appunti.clone()) {
            modifica(&app, |s, f| {
                let nuove = macchie::per_altra(&spots, da, Verso::di(f, s));
                let prima = s.spots.len();
                macchie::unisci(&mut s.spots, nuove);
                for i in prima..s.spots.len() {
                    if s.spots[i].source_offset.is_none() {
                        s.spots[i].source_offset = macchie::sorgente(s, f, &s.spots[i], None);
                    }
                }
            });
            crate::aptica::vibra(TipoAptico::Conferma);
        }
    });
    collega!(on_sulle_scelte, |app| sulle_scelte(&app));
}

/// The outlines over the photo.
pub fn disegna(d: &mut Disegno, q: &Inquadratura) {
    LAVORO.with_borrow(|l| {
        STATO.with_borrow(|s| {
            let spots = &s.impostazioni.spots;
            for (i, t) in spots.iter().enumerate() {
                if l.scelta == Some(i) {
                    continue;
                }
                let v: Vec<_> = t.points.iter().map(|p| q.da_macchie(*p)).collect();
                d.contorno(tela::Tratto::Altro, &v, q.larghezza(t.size));
            }
            if let Some(t) = l.scelta.and_then(|i| spots.get(i)) {
                let r = q.larghezza(t.size);
                let v: Vec<_> = t.points.iter().map(|p| q.da_macchie(*p)).collect();
                if let Some(o) = t.source_offset {
                    let da: Vec<_> = t
                        .points
                        .iter()
                        .map(|p| {
                            let mut p = *p;
                            (p.x, p.y) = (p.x + o.x, p.y + o.y);
                            q.da_macchie(p)
                        })
                        .collect();
                    d.freccia(da[0], v[0], r);
                    d.contorno(tela::Tratto::Sorgente, &da, r);
                }
                d.contorno(tela::Tratto::Scelto, &v, r);
            }
            if let Some(Presa::Nuova(v)) = &l.presa {
                d.contorno(tela::Tratto::Scelto, v, q.larghezza(l.punta.misura));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_slider_covers_every_size() {
        assert!((da_cursore(0.0) - MISURA.0).abs() < 1e-12);
        assert!((da_cursore(100.0) - MISURA.1).abs() < 1e-12);
        for v in [3.0, 47.0, 88.0] {
            assert!((a_cursore(da_cursore(v)) - v).abs() < 1e-9);
        }
    }
}
