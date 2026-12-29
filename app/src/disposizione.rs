//! The develop panel as the user wants it: which groups it shows, and in which order.

use crate::pannello::SEZIONI;
use crate::ui::{GruppoDati, MainWindow, Pannello};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;

thread_local! {
    /// Every group, by its place in [`SEZIONI`], in the user's order, and whether it is shown.
    static ORDINE: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
}

/// The saved order, with the groups that did not exist yet put back after the one they follow.
fn ricostruita(ordine: &[String], nascosti: &[String]) -> Vec<(usize, bool)> {
    let mut v: Vec<usize> = Vec::new();
    for n in ordine {
        if let Some(i) = SEZIONI.iter().position(|s| s.0 == n)
            && !v.contains(&i)
        {
            v.push(i);
        }
    }
    for i in 0..SEZIONI.len() {
        if !v.contains(&i) {
            let dopo = i
                .checked_sub(1)
                .and_then(|p| v.iter().position(|x| *x == p))
                .map_or(0, |p| p + 1);
            v.insert(dopo, i);
        }
    }
    v.into_iter()
        .map(|i| (i, !nascosti.iter().any(|n| n == SEZIONI[i].0)))
        .collect()
}

/// What to save: the order (empty when it is Kroma's own) and the hidden ones.
pub fn da_salvare() -> (Vec<String>, Vec<String>) {
    ORDINE.with_borrow(|v| {
        let sua = v.iter().map(|x| x.0).eq(0..v.len());
        let nome = |i: usize| SEZIONI[i].0.to_string();
        (
            if sua {
                Vec::new()
            } else {
                v.iter().map(|x| nome(x.0)).collect()
            },
            v.iter().filter(|x| !x.1).map(|x| nome(x.0)).collect(),
        )
    })
}

pub fn avvia(app: &MainWindow, ordine: &[String], nascosti: &[String]) {
    ORDINE.set(ricostruita(ordine, nascosti));
    let g = app.global::<Pannello>();
    let weak = app.as_weak();
    g.on_sposta_gruppo(move |da, a| {
        cambia(&weak, |v| {
            let (Ok(da), Ok(a)) = (usize::try_from(da), usize::try_from(a)) else {
                return;
            };
            if da < v.len() && a < v.len() && da != a {
                let x = v.remove(da);
                v.insert(a, x);
            }
        });
    });
    let weak = app.as_weak();
    g.on_mostra_gruppo(move |i, si| {
        cambia(&weak, |v| {
            // One at least stays: an empty panel would look broken.
            if (si || v.iter().filter(|x| x.1).count() > 1)
                && let Some(x) = usize::try_from(i).ok().and_then(|i| v.get_mut(i))
            {
                x.1 = si;
            }
        });
    });
    g.on_posizione(|i, v| v.iter().position(|x| x == i).map_or(-1, |p| p as i32));
    let weak = app.as_weak();
    g.on_riporta_gruppi(move || cambia(&weak, |v| *v = ricostruita(&[], &[])));
    mostra(app);
}

fn cambia(weak: &slint::Weak<MainWindow>, f: impl FnOnce(&mut Vec<(usize, bool)>)) {
    let Some(app) = weak.upgrade() else { return };
    ORDINE.with_borrow_mut(f);
    mostra(&app);
    app.invoke_impostazioni_cambiate();
}

/// Shows the panel's groups in the user's order: the ones that are there for this photo.
pub fn mostra(app: &MainWindow) {
    let ci_sono = app.get_sezioni().row_count();
    let g = app.global::<Pannello>();
    ORDINE.with_borrow(|v| {
        let tutti: Vec<GruppoDati> = v
            .iter()
            .map(|(i, si)| GruppoDati {
                id: SEZIONI[*i].0.into(),
                mostrato: *si,
            })
            .collect();
        // In place, so a row being dragged stays in hand.
        let m = g.get_gruppi();
        if m.row_count() == tutti.len() {
            for (i, x) in tutti.into_iter().enumerate() {
                if m.row_data(i).as_ref() != Some(&x) {
                    m.set_row_data(i, x);
                }
            }
        } else {
            g.set_gruppi(ModelRc::new(VecModel::from(tutti)));
        }
        let vista: Vec<i32> = v
            .iter()
            .filter(|x| x.1 && x.0 < ci_sono)
            .map(|x| x.0 as i32)
            .collect();
        g.set_ordine(ModelRc::new(VecModel::from(vista)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_new_groups_find_their_place() {
        let v = ricostruita(
            &["curva".into(), "inventato".into(), "luce".into()],
            &["cielo".into()],
        );
        assert_eq!(v.len(), SEZIONI.len());
        let nomi: Vec<&str> = v.iter().map(|x| SEZIONI[x.0].0).collect();
        let dove = |n: &str| nomi.iter().position(|x| *x == n).unwrap();
        assert!(dove("curva") < dove("luce"));
        assert_eq!(dove("bianco"), dove("luce") + 1);
        assert_eq!(v.iter().filter(|x| !x.1).count(), 1);
        assert!(!v[dove("cielo")].1);
        let sua = ricostruita(&[], &[]);
        assert!(sua.iter().enumerate().all(|(i, x)| *x == (i, true)));
    }
}
