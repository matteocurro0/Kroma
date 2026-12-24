//! The history as a list: each step told by what changed from the one before.

use crate::pannello::{SEZIONI, controllo, separatore};
use crate::sviluppo::STATO;
use crate::ui::{MainWindow, PassoDati, Storia};
use kroma_motore::{DevelopSettings, Foto};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The steps listed, at most: the older ones are still reached by undoing.
const MASSIMO: usize = 200;

/// Connects the list.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Storia>();
    let weak = app.as_weak();
    g.on_vai(move |i| {
        if let (Some(app), Ok(i)) = (weak.upgrade(), usize::try_from(i)) {
            crate::modifiche::vai(&app, i);
        }
    });
    let weak = app.as_weak();
    g.on_prova(move |i| {
        let Some(app) = weak.upgrade() else { return };
        STATO.with_borrow_mut(|s| {
            s.prova = usize::try_from(i).ok().and_then(|i| {
                let c = &s.modifiche.as_ref()?.cronologia;
                (i != c.indice()).then(|| c.passi().nth(i).map(|(p, _)| p.clone()))?
            });
        });
        app.window().request_redraw();
    });
}

/// Lists the open photo's steps, newest first.
pub fn mostra(app: &MainWindow) {
    let sep = separatore(app);
    let (righe, attuale) = STATO.with_borrow(|s| {
        let (Some(m), Some(foto)) = (s.modifiche.as_ref(), s.foto.as_ref()) else {
            return (Vec::new(), 0);
        };
        let passi: Vec<_> = m.cronologia.passi().collect();
        let mut righe: Vec<PassoDati> = (0..passi.len())
            .rev()
            .take(MASSIMO)
            .map(|i| {
                let mut p = match i.checked_sub(1) {
                    None => passo("inizio", "storia"),
                    Some(k) => descrivi(foto, passi[k].0, passi[i].0, passi[i].1, &sep),
                };
                p.indice = i32::try_from(i).unwrap_or(i32::MAX);
                p
            })
            .collect();
        righe.shrink_to_fit();
        (righe, m.cronologia.indice())
    });
    let g = app.global::<Storia>();
    g.set_passi(ModelRc::new(VecModel::from(righe)));
    g.set_attuale(i32::try_from(attuale).unwrap_or(0));
}

fn passo(tipo: &str, gruppo: &str) -> PassoDati {
    PassoDati {
        tipo: tipo.into(),
        gruppo: gruppo.into(),
        ..Default::default()
    }
}

/// What changed from `a` to `b`: the one control, or the one group, or "vari".
fn descrivi(
    foto: &Foto,
    a: &DevelopSettings,
    b: &DevelopSettings,
    nota: &str,
    sep: &str,
) -> PassoDati {
    if nota.starts_with('@') {
        return passo(nota, "storia");
    }
    if !nota.is_empty() {
        return PassoDati {
            nota: nota.into(),
            ..passo("preset", "")
        };
    }
    let mut gruppi: Vec<PassoDati> = Vec::new();
    for (sezione, controlli, opzioni) in SEZIONI {
        let mossi: Vec<&str> = controlli
            .iter()
            .copied()
            .filter(|id| kroma_motore::valore(a, foto, id) != kroma_motore::valore(b, foto, id))
            .collect();
        let intero = match *sezione {
            "bianco" => a.wb != b.wb,
            "profilo" => a.profile.id != b.profile.id,
            "curva" => a.curve != b.curve,
            _ => false,
        } || opzioni
            .iter()
            .any(|id| kroma_motore::opzione(a, id) != kroma_motore::opzione(b, id));
        // A colour's hue, on its own, has no name of its own.
        let con_nome = |id: &str| !id.starts_with("grading.") && !id.starts_with("calibration.");
        match mossi[..] {
            [] if !intero => {}
            [id] if con_nome(id) && (*sezione == "bianco" || !intero) => {
                gruppi.push(PassoDati {
                    valore: controllo(foto, b, id, sep).map_or_else(Default::default, |c| c.testo),
                    ..passo(id, sezione)
                });
            }
            _ => gruppi.push(passo(sezione, sezione)),
        }
    }
    for (nome, cambiato) in [
        ("ritaglio", a.crop != b.crop),
        ("macchie", a.spots != b.spots),
        ("maschere", a.masks != b.masks),
    ] {
        if cambiato {
            gruppi.push(passo(nome, nome));
        }
    }
    match gruppi.len() {
        1 => gruppi.remove(0),
        _ => passo("vari", "vari"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_told_by_what_changed() {
        let foto = Foto {
            percorso: "x.jpg".into(),
            nome: "x.jpg".into(),
            sorgente: std::sync::Arc::new(kroma_motore::Rgb32f::filled(4, 4, [0.2; 3])),
            info: Default::default(),
            meta: Default::default(),
        };
        let a = DevelopSettings::default();
        let mut b = a.clone();
        b.light.exposure = 0.5;
        let p = descrivi(&foto, &a, &b, "", ",");
        assert_eq!(
            (p.tipo.as_str(), p.gruppo.as_str()),
            ("light.exposure", "luce")
        );
        assert_eq!(p.valore, "+0,50");
        let mut c = b.clone();
        c.color.vibrance = 10.0;
        assert_eq!(descrivi(&foto, &a, &c, "", ",").tipo, "vari");
        assert_eq!(descrivi(&foto, &a, &c, "Mare", ",").nota, "Mare");
        let mut d = c.clone();
        d.grading.shadows.hue = 200.0;
        d.grading.shadows.sat = 20.0;
        assert_eq!(descrivi(&foto, &c, &d, "", ",").tipo, "viraggio");
        let mut e = d.clone();
        e.crop.geometry.angle = 2.0;
        assert_eq!(descrivi(&foto, &d, &e, "", ",").tipo, "ritaglio");
    }
}
