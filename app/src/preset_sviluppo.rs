//! Develop presets in the app (LightCraft's built-in looks and the user's own, saved in the
//! config folder as `preset.json`), copy/paste of settings, and before/after.

use crate::sviluppo::STATO;
use crate::ui::{Importa, MainWindow, Mancante, PresetVoce};
use kroma_motore::preset::{self, Preset};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static CONFIG: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static MIEI: RefCell<Vec<Preset>> = const { RefCell::new(Vec::new()) };
    /// What Copy took.
    static APPUNTI: RefCell<Option<Preset>> = const { RefCell::new(None) };
}

fn tutti() -> Vec<Preset> {
    let mut v = preset::predefiniti();
    MIEI.with_borrow(|m| v.extend(m.iter().cloned()));
    v
}

/// Reads the user's presets and shows every preset's name.
pub fn avvia(app: &MainWindow, config: Option<PathBuf>) {
    let miei: Vec<Preset> = config
        .as_ref()
        .and_then(|d| std::fs::read_to_string(d.join("preset.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    MIEI.with_borrow_mut(|m| *m = miei);
    CONFIG.with_borrow_mut(|c| *c = config);
    mostra(app);
    let g = app.global::<Importa>();
    let weak = app.as_weak();
    g.on_elimina_gruppo(move |n| {
        if let Some(app) = weak.upgrade() {
            elimina_gruppo(&app, &n);
        }
    });
    let weak = app.as_weak();
    #[cfg(target_os = "android")]
    g.on_scegli(move |_, _| {
        if let Some(app) = weak.upgrade() {
            crate::scelta_cartella::apri_per(&app, crate::scelta_cartella::Scopo::Preset);
        }
    });
    #[cfg(not(target_os = "android"))]
    g.on_scegli(move |cartella, titolo| {
        if std::env::var("KROMA_SCELTA").is_ok_and(|v| v == "2") {
            if let Some(app) = weak.upgrade() {
                crate::scelta_cartella::apri_per(&app, crate::scelta_cartella::Scopo::Preset);
            }
            return;
        }
        let (weak, titolo) = (weak.clone(), titolo.to_string());
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new().set_title(&titolo);
            let scelti = if cartella {
                d.pick_folder().map(|c| vec![c])
            } else {
                d.add_filter(titolo, kroma_motore::importa::ESTENSIONI)
                    .pick_files()
            };
            if let Some(p) = scelti {
                let _ = weak.upgrade_in_event_loop(move |app| importa(&app, p));
            }
        });
    });
}

fn mostra(app: &MainWindow) {
    let predefiniti = preset::predefiniti().len();
    let tutti = tutti();
    // The user's own first, then the built-in groups in their first appearance's order.
    let mut gruppi: Vec<&str> = Vec::new();
    for p in tutti[predefiniti..].iter().chain(&tutti[..predefiniti]) {
        if !gruppi.contains(&p.group.as_str()) {
            gruppi.push(&p.group);
        }
    }
    let mut voci = Vec::with_capacity(tutti.len());
    for g in gruppi {
        let del_gruppo: Vec<_> = tutti
            .iter()
            .enumerate()
            .filter(|(_, p)| p.group == g)
            .collect();
        for (k, (i, p)) in del_gruppo.iter().enumerate() {
            voci.push(PresetVoce {
                nome: p.name.as_str().into(),
                gruppo: g.into(),
                primo: k == 0,
                quanti: i32::try_from(del_gruppo.len()).unwrap_or(i32::MAX),
                indice: i32::try_from(*i).unwrap_or(-1),
                mio: *i >= predefiniti,
            });
        }
    }
    app.set_preset_sviluppo(ModelRc::new(VecModel::from(voci)));
}

/// Shows preset `i` on the open photo without applying it; -1 goes back to the photo's edits.
pub fn prova(app: &MainWindow, i: i32) {
    let p = usize::try_from(i)
        .ok()
        .and_then(|i| tutti().get(i).cloned());
    STATO.with_borrow_mut(|s| {
        s.prova = match (p, s.foto.as_ref()) {
            (Some(p), Some(foto)) => Some(preset::subito(
                &preset::applica(&p, &s.impostazioni, foto),
                &s.impostazioni,
            )),
            _ => None,
        };
    });
    app.window().request_redraw();
}

/// Deletes one of the user's presets.
pub fn elimina(app: &MainWindow, i: i32) {
    let Some(k) = usize::try_from(i)
        .ok()
        .and_then(|i| i.checked_sub(preset::predefiniti().len()))
    else {
        return;
    };
    MIEI.with_borrow_mut(|m| {
        if k < m.len() {
            m.remove(k);
        }
    });
    scrivi();
    STATO.with_borrow_mut(|s| s.prova = None);
    mostra(app);
    app.window().request_redraw();
}

/// Deletes all the user's presets of a group.
pub fn elimina_gruppo(app: &MainWindow, gruppo: &str) {
    MIEI.with_borrow_mut(|m| m.retain(|p| p.group != gruppo));
    scrivi();
    STATO.with_borrow_mut(|s| s.prova = None);
    mostra(app);
    app.window().request_redraw();
}

/// Reads the presets of `percorsi` on a worker, adds them to the user's and tells how it went.
pub fn importa(app: &MainWindow, percorsi: Vec<PathBuf>) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = kroma_motore::importa::leggi(&percorsi);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let letti = esito.preset.len();
            if letti > 0 {
                MIEI.with_borrow_mut(|m| {
                    // Imported again, a preset takes its old place's stead.
                    m.retain(|x| esito.preset.iter().all(|p| p.id != x.id));
                    m.extend(esito.preset);
                });
                scrivi();
                mostra(&app);
            }
            let mancanti: Vec<Mancante> = esito
                .mancanti
                .into_iter()
                .map(|(nome, preset)| Mancante {
                    nome: nome.into(),
                    quanti: i32::try_from(preset.len()).unwrap_or(i32::MAX),
                    preset: preset.join(", ").into(),
                })
                .collect();
            let falliti: Vec<Mancante> = esito
                .falliti
                .into_iter()
                .map(|(nome, perche)| Mancante {
                    nome: nome.into(),
                    quanti: 0,
                    preset: perche.into(),
                })
                .collect();
            let g = app.global::<Importa>();
            g.set_profili(false);
            g.set_letti(i32::try_from(letti).unwrap_or(i32::MAX));
            g.set_mancanti(ModelRc::new(VecModel::from(mancanti)));
            g.set_falliti(ModelRc::new(VecModel::from(falliti)));
            g.set_rapporto(true);
        });
    });
}

/// Gives the open photo the settings `nuove`, as one undo step called `nota`.
pub fn metti(app: &MainWindow, nota: &str, nuove: kroma_motore::DevelopSettings) {
    usa(app, nota, |_, _| nuove);
}

/// Applies `nuove` settings to the open photo as one undo step, and shows them.
pub fn usa(
    app: &MainWindow,
    nota: &str,
    f: impl FnOnce(&kroma_motore::DevelopSettings, &kroma_motore::Foto) -> kroma_motore::DevelopSettings,
) {
    // A change still waiting is a step of its own.
    crate::modifiche::registra(app, true);
    let cambiato = STATO.with_borrow_mut(|s| {
        let Some(foto) = s.foto.clone() else {
            return false;
        };
        s.prova = None;
        let nuove = f(&s.impostazioni, &foto);
        let cambiato = nuove != s.impostazioni;
        s.impostazioni = nuove;
        cambiato
    });
    if !cambiato {
        return;
    }
    crate::modifiche::segna_con(nota);
    crate::modifiche::registra(app, true);
    crate::pannello::aggiorna(app);
    crate::curva::disegna(app);
    crate::ritaglio::aggiorna(app);
    crate::tela::aggiorna(app);
    crate::aptica::vibra(crate::ui::TipoAptico::Conferma);
    app.window().request_redraw();
}

/// Puts `p` on the open photo. When its masks have to look at the photo, the rest is shown at
/// once and all of it is one step when they are done.
fn metti_preset(app: &MainWindow, nota: &str, p: Preset) {
    let Some((foto, prima)) =
        STATO.with_borrow(|s| s.foto.clone().map(|f| (f, s.impostazioni.clone())))
    else {
        return;
    };
    let nuove = preset::applica(&p, &prima, &foto);
    if !preset::da_completare(&nuove, &prima) {
        usa(app, nota, |s, f| preset::applica(&p, s, f));
        return;
    }
    STATO.with_borrow_mut(|s| s.prova = Some(preset::subito(&nuove, &prima)));
    app.window().request_redraw();
    app.global::<crate::ui::Stile>().set_cerca(true);
    let (weak, nota) = (app.as_weak(), nota.to_owned());
    std::thread::spawn(move || {
        let trovate = crate::ricerca::completa(&foto, nuove.clone(), &prima).unwrap_or_else(|e| {
            avviso!("the search failed: {e}");
            nuove
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.global::<crate::ui::Stile>().set_cerca(false);
            let ancora = STATO.with_borrow(|s| {
                s.foto.as_ref().is_some_and(|f| f.percorso == foto.percorso)
                    && s.impostazioni.orientation == prima.orientation
            });
            if ancora {
                usa(&app, &nota, |s, f| {
                    // What was changed meanwhile stays.
                    let mut n = preset::applica(&p, s, f);
                    if *s == prima {
                        n.masks = trovate.masks;
                        n.lens_blur = trovate.lens_blur;
                    } else {
                        preset::riporta(&mut n, &trovate);
                    }
                    n
                });
            }
        });
    });
}

/// Applies preset `i` (built-ins first, then the user's).
pub fn applica(app: &MainWindow, i: i32) {
    let Some(p) = tutti()
        .get(usize::try_from(i).unwrap_or(usize::MAX))
        .cloned()
    else {
        return;
    };
    metti_preset(app, &p.name, p.clone());
}

/// Saves the open photo's look as a preset called `nome`.
pub fn salva(app: &MainWindow, nome: &str) {
    let nome = nome.trim();
    if nome.is_empty() {
        return;
    }
    let Some(p) =
        STATO.with_borrow(|s| s.foto.as_ref().map(|_| preset::crea(nome, &s.impostazioni)))
    else {
        return;
    };
    MIEI.with_borrow_mut(|m| {
        m.retain(|x| x.name != nome || x.group != p.group);
        m.push(p);
    });
    scrivi();
    mostra(app);
}

/// Writes the user's presets.
fn scrivi() {
    CONFIG.with_borrow(|c| {
        if let Some(d) = c {
            let _ = std::fs::create_dir_all(d);
            if let Ok(t) = MIEI.with_borrow(serde_json::to_string_pretty)
                && let Err(e) = std::fs::write(d.join("preset.json"), t)
            {
                avviso!("cannot save the presets: {e}");
            }
        }
    });
}

/// The preset shown as number `i`.
pub fn numero(i: i32) -> Option<Preset> {
    tutti().get(usize::try_from(i).ok()?).cloned()
}

/// What Copy took.
pub fn appunti() -> Option<Preset> {
    APPUNTI.with_borrow(Clone::clone)
}

/// Copies the settings of the photo open, or of the one shown in the grid (all but its crop,
/// turns and retouching).
pub fn copia(app: &MainWindow) {
    let p = if app.get_in_libreria() {
        crate::libreria::attiva().map(|f| {
            let s = kroma_motore::sidecar::leggi(&kroma_motore::sidecar::percorso(&f))
                .ok()
                .flatten()
                .map(|f| f.impostazioni)
                .unwrap_or_default();
            preset::copia(&s)
        })
    } else {
        STATO.with_borrow(|s| s.foto.as_ref().map(|_| preset::copia(&s.impostazioni)))
    };
    if p.is_some() {
        crate::aptica::vibra(crate::ui::TipoAptico::Scatto);
    }
    APPUNTI.with_borrow_mut(|a| *a = p.or_else(|| a.take()));
    crate::selezione::mostra(app);
}

/// Pastes the copied settings onto the open photo.
pub fn incolla(app: &MainWindow) {
    if app.get_in_libreria() {
        crate::selezione::incolla();
        return;
    }
    let Some(p) = appunti() else {
        return;
    };
    metti_preset(app, "@incolla", p);
}
