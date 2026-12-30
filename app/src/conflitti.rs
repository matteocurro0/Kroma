//! Two devices changed the same thing of a photo while apart: the photo with one's edit or the
//! other's, shown as it would be, and the user chooses. Nothing is lost until then.

use crate::dispositivi;
use crate::ui::{CampoDati, Conflitti, MainWindow, TipoAptico};
use kroma_motore::sidecar::{self, Sidecar};
use kroma_motore::unione;
use kroma_motore::{Foto, StageCache, copie, segni};
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The picture's long edge.
const LATO: u32 = if cfg!(target_os = "android") {
    1400
} else {
    2200
};

struct Stato {
    foto: PathBuf,
    file: Sidecar,
    /// Read once: each choice only develops it.
    letta: Option<Arc<Foto>>,
    cache: Arc<StageCache>,
    righe: Rc<VecModel<CampoDati>>,
}

thread_local! {
    static STATO: RefCell<Option<Stato>> = const { RefCell::new(None) };
    static GIRO: Cell<u64> = const { Cell::new(0) };
}

/// The last picture asked for: the ones before it are not made.
static ULTIMO: AtomicU64 = AtomicU64::new(0);

/// Connects the page.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<Conflitti>();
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
    collega!(on_apri, |app, i| {
        let p = dispositivi::leggi(|m| m.conflitti.get(i.max(0) as usize).cloned());
        if let Some(p) = p {
            apri(&app, p);
        }
    });
    collega!(on_apri_riga, |app, i| {
        if let Some(p) = crate::libreria::in_griglia().get(i.max(0) as usize) {
            apri(&app, p.clone());
        }
    });
    collega!(on_apri_aperta, |app| {
        crate::modifiche::registra(&app, true);
        let p = crate::sviluppo::STATO.with_borrow(|s| s.foto.as_ref().map(|f| f.percorso.clone()));
        if let Some(p) = p {
            apri(&app, p);
        }
    });
    collega!(on_scegli, |app, i, altro| {
        STATO.with_borrow(|s| {
            let Some(s) = s else { return };
            let i = i.max(0) as usize;
            if let Some(mut r) = s.righe.row_data(i) {
                r.altro_scelto = altro;
                s.righe.set_row_data(i, r);
            }
        });
        scelte_cambiate(&app);
    });
    collega!(on_tutti, |app, altro| {
        STATO.with_borrow(|s| {
            let Some(s) = s else { return };
            for i in 0..s.righe.row_count() {
                if let Some(mut r) = s.righe.row_data(i) {
                    r.altro_scelto = altro;
                    s.righe.set_row_data(i, r);
                }
            }
        });
        scelte_cambiate(&app);
    });
    collega!(on_tieni, |app| tieni(&app, false));
    collega!(on_tieni_entrambe, |app| tieni(&app, true));
    collega!(on_chiudi, |app| chiudi(&app));
    // Those settled on the other device meanwhile are no more.
    std::thread::spawn(|| {
        let v = dispositivi::leggi(|m| m.conflitti.clone());
        for p in v {
            let c_e = segni::leggi(&p)
                .ok()
                .flatten()
                .is_some_and(|s| s.conflitto.is_some());
            nota(&p, c_e);
        }
    });
}

/// `foto` waits for the user, or no longer.
pub fn nota(foto: &Path, si: bool) {
    let gia = dispositivi::leggi(|m| m.conflitti.iter().any(|p| p == foto));
    if gia == si {
        return;
    }
    dispositivi::cambia(|m| {
        if si {
            m.conflitti.push(foto.to_path_buf());
        } else {
            m.conflitti.retain(|p| p != foto);
        }
    });
    dispositivi::cambiato();
    if !si {
        // Settled on the other device: there is nothing left to choose here.
        let foto = foto.to_path_buf();
        dispositivi::sulla_finestra(move |app| {
            if STATO.with_borrow(|s| s.as_ref().is_some_and(|s| s.foto == foto)) {
                chiudi(&app);
            }
        });
    }
}

/// Shows whether the open photo waits for the user.
pub fn aperta(app: &MainWindow) {
    let si = crate::sviluppo::STATO.with_borrow(|s| {
        s.modifiche
            .as_ref()
            .is_some_and(|m| m.file.conflitto.is_some())
    });
    app.global::<Conflitti>().set_in_sviluppo(si);
}

fn apri(app: &MainWindow, foto: PathBuf) {
    let file = crate::libreria::file_di(&foto).or_else(|| segni::leggi(&foto).ok().flatten());
    let Some(file) = file.filter(|f| f.conflitto.is_some()) else {
        nota(&foto, false);
        dispositivi::mostra(app);
        return;
    };
    let Some(c) = file.conflitto.clone() else {
        return;
    };
    crate::aptica::vibra(TipoAptico::Scatto);
    let g = app.global::<Conflitti>();
    g.set_nome(copie::mostrato(&foto).into());
    g.set_qui(c.qui.as_str().into());
    g.set_altro(if c.altro == c.qui {
        slint::format!("{} · 2", c.altro)
    } else {
        c.altro.as_str().into()
    });
    let righe = Rc::new(VecModel::from(campi(app, None, &file)));
    g.set_campi(ModelRc::from(righe.clone()));
    g.set_pronta(false);
    // Meanwhile the thumbnail.
    if let Some(m) = crate::libreria::miniatura_di(&foto) {
        g.set_foto(m);
        g.set_pronta(true);
    }
    g.set_aperta(true);
    STATO.set(Some(Stato {
        foto: foto.clone(),
        file: file.clone(),
        letta: None,
        cache: Arc::new(StageCache::default()),
        righe,
    }));
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let r = kroma_motore::carica_per(&foto, LATO as usize, &file.impostazioni);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let f = match r {
                Ok(f) => Arc::new(f),
                Err(e) => {
                    avviso!("cannot open {}: {e}", foto.display());
                    return;
                }
            };
            let ancora = STATO.with_borrow_mut(|s| {
                let s = s.as_mut().filter(|s| s.foto == foto)?;
                s.letta = Some(f.clone());
                Some((s.file.clone(), s.righe.clone()))
            });
            let Some((file, righe)) = ancora else { return };
            // Now the values are told as the controls tell them.
            let scelti: Vec<bool> = righe.iter().map(|r| r.altro_scelto).collect();
            let mut v = campi(&app, Some(&f), &file);
            for (r, a) in v.iter_mut().zip(scelti) {
                r.altro_scelto = a;
            }
            righe.set_vec(v);
            scelte_cambiate(&app);
        });
    });
    contatori(app);
}

/// The control of the panel that sets the value at `posto`: `/impostazioni/light/exposure` is
/// `light.exposure`.
fn controllo_di(posto: &str) -> Option<String> {
    let mut p = posto.strip_prefix("/impostazioni/")?.split('/');
    let (gruppo, nome) = (p.next()?, p.next()?);
    if p.next().is_some() {
        return None;
    }
    let cammello = |t: &str| {
        let mut o = String::new();
        let mut alta = false;
        for c in t.chars() {
            if c == '_' {
                alta = true;
            } else if std::mem::take(&mut alta) {
                o.extend(c.to_uppercase());
            } else {
                o.push(c);
            }
        }
        o
    };
    let gruppo = match gruppo {
        "bw_mix" => "bw".into(),
        g => cammello(g),
    };
    Some(format!("{gruppo}.{}", cammello(nome)))
}

/// What a place in the photo's file is: its name for the interface.
fn cosa_e(posto: &str) -> &str {
    let p = posto.strip_prefix("/impostazioni/").unwrap_or(posto);
    let p = p.trim_start_matches('/');
    match p.split('/').next().unwrap_or(p) {
        "light" => "luce",
        "wb" => "bianco",
        "curve" => "curva",
        "color" | "effects" => "presenza",
        "mixer" | "bw_mix" => "hsl",
        "point_colors" | "pointColors" => "puntuale",
        "grading" => "viraggio",
        "vignette" | "grain" => "effetti",
        "detail" | "enhance" | "refine" => "dettaglio",
        "optics" => "ottica",
        "geometry" => "prospettiva",
        "lens_blur" | "lensBlur" => "sfocatura",
        "calibration" => "calibra",
        "profile" | "treatment" | "negative" => "profilo",
        "sky" => "cielo",
        "harmony" => "armonia",
        "zones" => "zone",
        "atmosphere" => "atmosfera",
        "layers" => "livelli",
        "hdr" => "sdr",
        "masks" => "maschere",
        "spots" | "erase" => "macchie",
        "crop" | "orientation" => "ritaglio",
        "red_eye" | "redEye" => "occhi",
        "valutazione" => "stelle",
        "bandiera" => "bandiera",
        "etichetta" => "etichetta",
        "titolo" => "titolo",
        "didascalia" => "didascalia",
        "sposta_data" => "ora",
        "luogo" => "luogo",
        "pila" => "pila",
        "versioni" => "versioni",
        "persone" => "persone",
        _ => "altro",
    }
}

/// A value told without a control: text, a number, or nothing when it says too much.
fn detto(posto: &str, v: Option<&Value>) -> String {
    match v {
        Some(Value::Number(n)) if posto == "/valutazione" => {
            "★".repeat(n.as_u64().unwrap_or(0).min(5) as usize)
        }
        Some(Value::Number(n)) => n
            .as_f64()
            .map(|n| {
                format!("{:.2}", n)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            })
            .unwrap_or_default(),
        Some(Value::String(t)) if matches!(posto, "/titolo" | "/didascalia") => t.clone(),
        _ => String::new(),
    }
}

/// The rows: what each device says of each thing both changed.
fn campi(app: &MainWindow, foto: Option<&Foto>, file: &Sidecar) -> Vec<CampoDati> {
    let Some(c) = &file.conflitto else {
        return Vec::new();
    };
    let sep = crate::pannello::separatore(app);
    let v = serde_json::to_value(file).unwrap_or_default();
    (0..c.campi.len())
        .map(|i| {
            let campo = &c.campi[i];
            let mut solo = vec![false; c.campi.len()];
            solo[i] = true;
            let id = controllo_di(&campo.posto);
            let valori = foto.zip(id.as_deref()).and_then(|(f, id)| {
                let suo = unione::con_gli_altri(file, &solo);
                Some((
                    crate::pannello::controllo(f, &file.impostazioni, id, &sep)?.testo,
                    crate::pannello::controllo(f, &suo, id, &sep)?.testo,
                ))
            });
            let noto = valori.is_some();
            let (qui, altro) = valori.unwrap_or_else(|| {
                (
                    detto(&campo.posto, v.pointer(&campo.posto)).into(),
                    detto(&campo.posto, campo.altro.as_ref()).into(),
                )
            });
            CampoDati {
                controllo: if noto {
                    id.unwrap_or_default().into()
                } else {
                    SharedString::new()
                },
                cosa: cosa_e(&campo.posto).into(),
                qui,
                altro,
                altro_scelto: false,
            }
        })
        .collect()
}

fn scelti() -> Vec<bool> {
    STATO.with_borrow(|s| {
        s.as_ref()
            .map(|s| s.righe.iter().map(|r| r.altro_scelto).collect())
            .unwrap_or_default()
    })
}

/// How many rows take the other device's value.
fn contatori(app: &MainWindow) {
    let v = scelti();
    let g = app.global::<Conflitti>();
    g.set_tutte_qui(!v.contains(&true));
    g.set_tutte_altro(!v.contains(&false));
}

/// The picture follows the choice.
fn scelte_cambiate(app: &MainWindow) {
    contatori(app);
    let giro = GIRO.get() + 1;
    GIRO.set(giro);
    ULTIMO.store(giro, Ordering::SeqCst);
    let v = scelti();
    let Some((foto, file, cache)) = STATO.with_borrow(|s| {
        let s = s.as_ref()?;
        Some((s.letta.clone()?, s.file.clone(), s.cache.clone()))
    }) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        if ULTIMO.load(Ordering::SeqCst) != giro {
            return;
        }
        let s = unione::con_gli_altri(&file, &v);
        let (mut img, _) = kroma_motore::sviluppa_in_memoria(
            &foto,
            &s,
            (LATO, LATO),
            None,
            Default::default(),
            false,
            &cache,
        );
        kroma_motore::schermo::adatta(&mut img);
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            img.data.as_flattened(),
            img.width as u32,
            img.height as u32,
        );
        let _ = weak.upgrade_in_event_loop(move |app| {
            if GIRO.get() == giro && STATO.with_borrow(Option::is_some) {
                let g = app.global::<Conflitti>();
                g.set_foto(slint::Image::from_rgba8(buf));
                g.set_pronta(true);
                app.window().request_redraw();
            }
        });
    });
}

/// Ends the conflict with the choice made; `entrambe`: what was not chosen stays in a virtual
/// copy.
fn tieni(app: &MainWindow, entrambe: bool) {
    let v = scelti();
    let Some((foto, vecchio)) =
        STATO.with_borrow(|s| s.as_ref().map(|s| (s.foto.clone(), s.file.clone())))
    else {
        return;
    };
    // The photo as it is now: it may have been edited since the page opened.
    let mut file = crate::libreria::file_di(&foto)
        .or_else(|| segni::leggi(&foto).ok().flatten())
        .unwrap_or_else(|| vecchio.clone());
    if file.conflitto != vecchio.conflitto {
        chiudi(app);
        return;
    }
    if entrambe {
        let mut altra = file.clone();
        let opposti: Vec<bool> = v.iter().map(|a| !a).collect();
        unione::risolvi(&mut altra, &opposti);
        match copie::crea(&foto, &altra) {
            Ok(p) => {
                crate::lontano::cambiata(&sidecar::percorso(&p));
                crate::libreria::entrano(app, &[p]);
            }
            Err(e) => {
                avviso!("cannot make the copy: {e}");
                return;
            }
        }
    }
    unione::risolvi(&mut file, &v);
    crate::libreria::cambiate(app, vec![(foto.clone(), file.clone())]);
    crate::modifiche::scrivi(app, sidecar::percorso(&foto), file);
    crate::aptica::vibra(TipoAptico::Conferma);
    nota(&foto, false);
    aperta(app);
    crate::libreria::mostra_valutazione(app);
    chiudi(app);
    dispositivi::mostra(app);
}

fn chiudi(app: &MainWindow) {
    GIRO.set(GIRO.get() + 1);
    STATO.set(None);
    let g = app.global::<Conflitti>();
    g.set_aperta(false);
    g.set_foto(slint::Image::default());
    g.set_pronta(false);
    app.window().request_redraw();
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn places_in_the_file_are_told_as_controls() {
        assert_eq!(
            controllo_di("/impostazioni/light/exposure").as_deref(),
            Some("light.exposure")
        );
        assert_eq!(
            controllo_di("/impostazioni/detail/sharpen_amount").as_deref(),
            Some("detail.sharpenAmount")
        );
        assert_eq!(controllo_di("/impostazioni/masks/0/name"), None);
        assert_eq!(controllo_di("/valutazione"), None);
        assert_eq!(cosa_e("/impostazioni/masks/0/adjust"), "maschere");
        assert_eq!(cosa_e("/valutazione"), "stelle");
        assert_eq!(detto("/valutazione", Some(&3.into())), "★★★");
    }
}
