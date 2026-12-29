//! Piles, virtual copies and the capture time put right: what the grid does to photos besides
//! rating them. All of it is in the photos' `.kroma` files.

use crate::libreria;
use crate::ui::{FileFoto, MainWindow, Pile, TipoAptico};
use kroma_motore::sidecar::Sidecar;
use kroma_motore::{copie, orologio};
use slint::ComponentHandle;
use std::path::PathBuf;

/// Shots this many seconds apart are of one burst.
const RAFFICA: i64 = 2;

/// Connects the commands.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Pile>();
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $corpo:expr) => {{
            let weak = app.as_weak();
            g.$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    crate::aptica::vibra(TipoAptico::Scatto);
                    $corpo;
                }
            });
        }};
    }
    collega!(on_apri, |app, riga| libreria::apri_pila(&app, riga));
    collega!(on_raggruppa, |app| libreria::in_pila(&app, true));
    collega!(on_separa, |app| libreria::in_pila(&app, false));
    collega!(on_in_cima, |app| libreria::in_cima(&app));
    collega!(on_da_sole, |app| raffiche(&app));
    collega!(on_copia, |app| copia(&app));
    collega!(on_data_apri, |app| {
        let (ora, sposta) = data(&app);
        mostra_data(&app, ora, sposta);
        app.global::<Pile>().set_data_aperta(true);
    });
    let weak = app.as_weak();
    g.on_data_cambia(move |passo| {
        if let Some(app) = weak.upgrade() {
            let (ora, _) = data(&app);
            let g = app.global::<Pile>();
            let sposta = if passo == 0 {
                0
            } else {
                i64::from(g.get_sposta()) + i64::from(passo)
            };
            // Fifty years either way: a camera never set starts from its own birthday.
            let massimo = 50 * 366 * 86_400;
            mostra_data(&app, ora, sposta.clamp(-massimo, massimo));
        }
    });
    collega!(on_data_usa, |app| {
        let sposta = i64::from(app.global::<Pile>().get_sposta());
        app.global::<Pile>().set_data_aperta(false);
        let scelte = libreria::scelte();
        libreria::cambia_file(
            &app,
            scelte
                .into_iter()
                .map(|p| (p, move |f: &mut Sidecar| f.sposta_data = sposta)),
        );
        crate::archivio::date_spostate(&app, &libreria::scelte(), sposta);
        libreria::mostra_valutazione(&app);
    });
}

/// What the active photo's camera wrote, and how much it is moved by.
fn data(_app: &MainWindow) -> (Option<i64>, i64) {
    libreria::attiva()
        .and_then(|p| crate::archivio::scheda(&p))
        .map_or((None, 0), |s| (s.secondi, s.spostata))
}

/// Shows the shift being made.
fn mostra_data(app: &MainWindow, ora: Option<i64>, sposta: i64) {
    let g = app.global::<Pile>();
    g.set_sposta(sposta as i32);
    g.set_data_prima(orologio::scritta(ora).into());
    g.set_data_dopo(orologio::scritta(ora.map(|t| t + sposta)).into());
    let t = sposta.unsigned_abs();
    g.set_sposta_segno(sposta.signum() as i32);
    g.set_sposta_giorni((t / 86_400) as i32);
    g.set_sposta_ore((t / 3600 % 24) as i32);
    g.set_sposta_minuti((t / 60 % 60) as i32);
}

/// The bursts in `foto` (name, seconds), as lists of places: shots a moment apart, in order.
fn in_raffica(foto: &[(usize, i64)]) -> Vec<Vec<usize>> {
    let mut v: Vec<(usize, i64)> = foto.to_vec();
    v.sort_by_key(|&(i, t)| (t, i));
    let mut fuori: Vec<Vec<usize>> = Vec::new();
    let mut ultima = i64::MIN;
    for (i, t) in v {
        match fuori.last_mut() {
            Some(g) if t.saturating_sub(ultima) <= RAFFICA => g.push(i),
            _ => fuori.push(vec![i]),
        }
        ultima = t;
    }
    fuori.retain(|g| g.len() > 1);
    fuori
}

/// Puts every burst of the folder in a pile of its own; the piles there are stay.
fn raffiche(app: &MainWindow) {
    let sciolte = libreria::fuori_dalle_pile();
    let foto: Vec<(usize, i64)> = sciolte
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, crate::archivio::scheda(p)?.secondi?)))
        .collect();
    let mut cambi = Vec::new();
    let gruppi = in_raffica(&foto);
    for g in &gruppi {
        let cima = libreria::nome_file(&sciolte[g[0]]);
        for &i in g {
            let cima = cima.clone();
            cambi.push((sciolte[i].clone(), move |f: &mut Sidecar| {
                f.pila.clone_from(&cima);
            }));
        }
    }
    libreria::cambia_file(app, cambi);
    libreria::filtra(app, |_| ());
    let n = i32::try_from(gruppi.len()).unwrap_or(i32::MAX);
    avvisa(app, 8, n);
}

/// Says what was done in the line at the bottom.
fn avvisa(app: &MainWindow, fatto: i32, quante: i32) {
    let g = app.global::<FileFoto>();
    g.set_fallite(0);
    g.set_annullabile(false);
    g.set_quante(quante);
    g.set_fatto(fatto);
}

/// Makes a virtual copy of each photo selected.
fn copia(app: &MainWindow) {
    crate::modifiche::registra(app, true);
    let foto = libreria::da_trattare(app);
    if foto.is_empty() {
        return;
    }
    let mut fatte: Vec<PathBuf> = Vec::new();
    for g in &foto {
        let mut s = libreria::file_di(&g.foto)
            .unwrap_or_else(|| Sidecar::nuovo(kroma_motore::DevelopSettings::default()));
        s.pila.clear();
        match copie::crea(&g.foto, &s) {
            Ok(p) => fatte.push(p),
            Err(e) => {
                avviso!("cannot make a copy of {}: {e}", g.foto.display());
                let f = app.global::<FileFoto>();
                f.set_dettaglio(e.to_string().into());
                f.set_quante(0);
                f.set_fallite(1);
                f.set_annullabile(false);
                f.set_fatto(9);
                return;
            }
        }
    }
    let n = i32::try_from(fatte.len()).unwrap_or(i32::MAX);
    libreria::entrano(app, &fatte);
    crate::archivio::aggiorna(app);
    avvisa(app, 9, n);
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn bursts_are_shots_a_moment_apart() {
        let foto = [(0, 100), (1, 101), (2, 103), (3, 110), (4, 200), (5, 200)];
        assert_eq!(in_raffica(&foto), [vec![0, 1, 2], vec![4, 5]]);
        assert!(in_raffica(&[(0, 5)]).is_empty());
        assert!(in_raffica(&[]).is_empty());
    }
}
