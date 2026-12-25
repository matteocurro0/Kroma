//! Collections: photos of any folder gathered under a name. The files stay where they are.

use crate::libreria;
use crate::ui::{MainWindow, RaccoltaDati, Raccolte, TipoAptico};
use kroma_motore::file::Mossa;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Raccolta {
    nome: String,
    foto: Vec<PathBuf>,
}

#[derive(Default)]
struct Stato {
    file: Option<PathBuf>,
    tutte: Vec<Raccolta>,
}

thread_local! {
    static STATO: RefCell<Stato> = RefCell::default();
}

pub fn avvia(app: &MainWindow, config: Option<&Path>) {
    STATO.with_borrow_mut(|s| {
        s.file = config.map(|c| c.join("raccolte.json"));
        if let Some(t) = s
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
        {
            match serde_json::from_str(&t) {
                Ok(v) => s.tutte = v,
                Err(e) => {
                    // Never written over: the user's collections may still be in it.
                    avviso!("cannot read the collections: {e}");
                    if let Some(f) = &s.file {
                        let _ = std::fs::rename(f, f.with_extension("json.rotto"));
                    }
                }
            }
        }
    });
    mostra(app);
    macro_rules! collega {
        ($on:ident, |$app:ident $(, $a:ident)*| $body:expr) => {{
            let weak = app.as_weak();
            app.global::<Raccolte>().$on(move |$($a),*| {
                if let Some($app) = weak.upgrade() {
                    $body;
                }
            });
        }};
    }
    collega!(on_apri, |app, i| apri(&app, i));
    collega!(on_nuova, |app, nome| nuova(&app, nome.trim()));
    collega!(on_aggiungi, |app, i| aggiungi(&app, i));
    collega!(on_togli_foto, |app| togli_foto(&app));
    collega!(on_elimina, |app, i| {
        cambia(&app, |t| {
            if let Some(i) = usize::try_from(i).ok().filter(|i| *i < t.len()) {
                t.remove(i);
            }
        });
        let g = app.global::<Raccolte>();
        let aperta = g.get_aperta();
        if aperta == i {
            g.set_aperta(-1);
            libreria::rileggi(&app, None);
        } else if aperta > i {
            g.set_aperta(aperta - 1);
        }
    });
}

fn mostra(app: &MainWindow) {
    let voci: Vec<RaccoltaDati> = STATO.with_borrow(|s| {
        s.tutte
            .iter()
            .map(|r| RaccoltaDati {
                nome: r.nome.as_str().into(),
                quante: r.foto.len() as i32,
            })
            .collect()
    });
    app.global::<Raccolte>()
        .set_voci(ModelRc::new(VecModel::from(voci)));
}

fn cambia(app: &MainWindow, f: impl FnOnce(&mut Vec<Raccolta>)) {
    STATO.with_borrow_mut(|s| {
        let prima = s.tutte.clone();
        f(&mut s.tutte);
        if s.tutte == prima {
            return;
        }
        let Some(file) = &s.file else { return };
        // Written aside, then put in place: a crash halfway loses nothing.
        let lato = file.with_extension("json.nuovo");
        let esito = serde_json::to_string_pretty(&s.tutte)
            .map_err(std::io::Error::other)
            .and_then(|t| std::fs::write(&lato, t))
            .and_then(|()| std::fs::rename(&lato, file));
        if let Err(e) = esito {
            avviso!("cannot save the collections: {e}");
        }
    });
    mostra(app);
}

fn apri(app: &MainWindow, i: i32) {
    let Some(foto) = usize::try_from(i)
        .ok()
        .and_then(|i| STATO.with_borrow(|s| s.tutte.get(i).map(|r| r.foto.clone())))
    else {
        return;
    };
    crate::aptica::vibra(TipoAptico::Tocco);
    app.global::<crate::ui::Archivio>()
        .set_ricerca(Default::default());
    app.global::<Raccolte>().set_aperta(i);
    libreria::mostra_trovate(app, foto);
}

fn scelte(app: &MainWindow) -> Vec<PathBuf> {
    libreria::da_trattare(app)
        .into_iter()
        .map(|g| g.foto)
        .collect()
}

fn unisci(r: &mut Raccolta, foto: Vec<PathBuf>) {
    for p in foto {
        if !r.foto.contains(&p) {
            r.foto.push(p);
        }
    }
}

/// A new collection of the photos selected, or the one that has that name already.
fn nuova(app: &MainWindow, nome: &str) {
    if nome.is_empty() {
        return;
    }
    let foto = scelte(app);
    cambia(app, |t| {
        if let Some(r) = t.iter_mut().find(|r| r.nome == nome) {
            unisci(r, foto);
        } else {
            t.push(Raccolta {
                nome: nome.to_owned(),
                foto,
            });
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

fn aggiungi(app: &MainWindow, i: i32) {
    let foto = scelte(app);
    cambia(app, |t| {
        if let Some(r) = usize::try_from(i).ok().and_then(|i| t.get_mut(i)) {
            unisci(r, foto);
        }
    });
    crate::aptica::vibra(TipoAptico::Conferma);
}

/// Takes the photos selected out of the collection shown: the files stay.
fn togli_foto(app: &MainWindow) {
    let aperta = app.global::<Raccolte>().get_aperta();
    let foto = scelte(app);
    cambia(app, |t| {
        if let Some(r) = usize::try_from(aperta).ok().and_then(|i| t.get_mut(i)) {
            r.foto.retain(|p| !foto.contains(p));
        }
    });
    libreria::togli(app, &foto);
}

/// Files moved or renamed: the collections follow them.
pub fn mosse(app: &MainWindow, mosse: &[Mossa]) {
    cambia(app, |t| segui(t, mosse));
}

fn segui(t: &mut [Raccolta], mosse: &[Mossa]) {
    for p in t.iter_mut().flat_map(|r| &mut r.foto) {
        if let Some(m) = mosse.iter().find(|m| m.da == *p) {
            p.clone_from(&m.a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_hold_a_photo_once_and_follow_it() {
        let mut r = Raccolta::default();
        unisci(&mut r, vec!["/a/1.jpg".into(), "/a/2.jpg".into()]);
        unisci(&mut r, vec!["/a/2.jpg".into(), "/b/3.jpg".into()]);
        assert_eq!(r.foto.len(), 3);
        let mut t = vec![r];
        segui(
            &mut t,
            &[Mossa {
                da: "/a/2.jpg".into(),
                a: "/c/mare.jpg".into(),
            }],
        );
        assert_eq!(t[0].foto[1], PathBuf::from("/c/mare.jpg"));
        let testo = serde_json::to_string(&t).expect("writes");
        assert_eq!(
            serde_json::from_str::<Vec<Raccolta>>(&testo).expect("reads"),
            t
        );
    }
}
