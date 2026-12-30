//! The history as a list: each step told by what changed from the one before.

use crate::pannello::{SEZIONI, controllo, separatore};
use crate::sviluppo::STATO;
use crate::ui::{MainWindow, PassoDati, Storia};
use kroma_motore::sidecar::Versione;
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
    let weak = app.as_weak();
    g.on_salva_versione(move |nome| {
        if let Some(app) = weak.upgrade() {
            versioni(&app, |v, s| {
                // The same name again brings it up to date.
                let nome = nome.trim().to_owned();
                let nuova = Versione {
                    nome,
                    impostazioni: s.clone(),
                };
                match v.iter_mut().find(|x| x.nome == nuova.nome) {
                    Some(x) => *x = nuova,
                    None => v.push(nuova),
                }
            });
            crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
        }
    });
    let weak = app.as_weak();
    g.on_togli_versione(move |i| {
        if let Some(app) = weak.upgrade() {
            versioni(&app, |v, _| {
                let i = usize::try_from(i).unwrap_or(usize::MAX);
                if i < v.len() {
                    v.remove(i);
                }
            });
        }
    });
    let weak = app.as_weak();
    g.on_usa_versione(move |i| {
        if let (Some(app), Some(v)) = (weak.upgrade(), versione(i)) {
            crate::preset_sviluppo::metti(&app, &v.nome, v.impostazioni);
            mostra(&app);
        }
    });
    let weak = app.as_weak();
    g.on_prova_versione(move |i| {
        let Some(app) = weak.upgrade() else { return };
        let v = versione(i).map(|v| v.impostazioni);
        STATO.with_borrow_mut(|s| s.prova = v.filter(|v| *v != s.impostazioni));
        app.window().request_redraw();
    });
}

/// Changes the versions set aside, and saves them with the photo.
fn versioni(app: &MainWindow, f: impl FnOnce(&mut Vec<Versione>, &DevelopSettings)) {
    crate::modifiche::registra(app, true);
    let file = STATO.with_borrow_mut(|s| {
        let m = s.modifiche.as_mut()?;
        f(&mut m.file.versioni, &s.impostazioni);
        (!m.sola_lettura).then(|| (m.percorso.clone(), m.file.clone()))
    });
    if let Some((percorso, file)) = file {
        crate::modifiche::scrivi(app, percorso, file);
    }
    mostra(app);
}

/// The version `i` of the open photo.
fn versione(i: i32) -> Option<Versione> {
    let i = usize::try_from(i).ok()?;
    STATO.with_borrow(|s| s.modifiche.as_ref()?.file.versioni.get(i).cloned())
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
    let (nomi, qui) = STATO.with_borrow(|s| {
        let v = s.modifiche.as_ref().map_or(&[][..], |m| &m.file.versioni);
        let nomi: Vec<slint::SharedString> = v.iter().map(|v| v.nome.as_str().into()).collect();
        let qui = v.iter().position(|v| v.impostazioni == s.impostazioni);
        (nomi, qui)
    });
    g.set_versione(qui.map_or(-1, |i| i as i32));
    g.set_versioni(ModelRc::new(VecModel::from(nomi)));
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
            "puntuale" => a.point_colors != b.point_colors,
            "prospettiva" => a.geometry.upright != b.geometry.upright,
            "sfocatura" => a.lens_blur != b.lens_blur,
            // The sun moved, too.
            "atmosfera" => a.atmosphere != b.atmosphere,
            "cielo" => a.sky != b.sky,
            "livelli" => a.layers != b.layers,
            "dettaglio" => a.enhance.denoise_model != b.enhance.denoise_model,
            _ => false,
        } || opzioni
            .iter()
            .any(|id| kroma_motore::opzione(a, id) != kroma_motore::opzione(b, id));
        // A colour's hue, on its own, has no name of its own.
        let con_nome = |id: &str| {
            !id.starts_with("grading.")
                && !id.starts_with("harmony.")
                && !id.starts_with("calibration.")
        };
        match mossi[..] {
            [] if !intero => {}
            [id] if con_nome(id)
                && (matches!(*sezione, "bianco" | "sfocatura" | "atmosfera") || !intero) =>
            {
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
        ("cancella", a.erase != b.erase),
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
            profilo: String::new(),
            pulita: None,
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
