//! The photos' files, from the library or the develop view: to the trash, moved or copied to
//! another folder, and back. The work is on a worker; what happened is told in a line at the
//! bottom, with the way back.

use crate::libreria;
use crate::ui::{FileFoto, MainWindow, TipoAptico};
use kroma_motore::copie;
use kroma_motore::file::{self, Gruppo, Mossa};
use kroma_motore::impila::Pila;
use kroma_motore::unioni::{self, Unione};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// What to do with the photos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Azione {
    Cestino,
    Sposta(PathBuf),
    Copia(PathBuf),
    /// A new name for each, made from this.
    Rinomina(String),
    /// One photo made of them all.
    Unisci(Unione),
}

impl Azione {
    /// The number the interface knows it by.
    fn numero(&self) -> i32 {
        match self {
            Self::Cestino => 1,
            Self::Sposta(_) => 2,
            Self::Copia(_) => 3,
            Self::Unisci(_) => 5,
            Self::Rinomina(_) => 7,
        }
    }
}

thread_local! {
    /// What the last one did, to take it back.
    static ULTIMA: RefCell<Option<(Azione, Vec<Mossa>)>> = const { RefCell::new(None) };
}

/// Connects the commands.
pub fn avvia(app: &MainWindow) {
    let g = app.global::<FileFoto>();
    let weak = app.as_weak();
    g.on_cestina(move || {
        if let Some(app) = weak.upgrade() {
            fai(&app, Azione::Cestino);
        }
    });
    let weak = app.as_weak();
    g.on_verso(move |sposta, titolo| {
        if let Some(app) = weak.upgrade() {
            scegli_dove(&app, sposta, &titolo);
        }
    });
    let weak = app.as_weak();
    g.on_mostra(move || {
        if let Some(app) = weak.upgrade()
            && let Some(g) = libreria::da_trattare(&app).first()
        {
            mostra(&g.foto);
        }
    });
    let weak = app.as_weak();
    g.on_annulla(move || {
        if let Some(app) = weak.upgrade() {
            annulla(&app);
        }
    });
    let weak = app.as_weak();
    g.on_esempio_chiesto(move || {
        if let Some(app) = weak.upgrade() {
            let g = app.global::<FileFoto>();
            let nome = libreria::da_trattare(&app).first().map(|x| {
                let est = x.foto.extension().unwrap_or_default().to_string_lossy();
                format!("{}.{est}", nuovo_nome(&g.get_modello(), x, 1))
            });
            g.set_esempio(nome.unwrap_or_default().into());
        }
    });
    let weak = app.as_weak();
    g.on_rinomina(move || {
        if let Some(app) = weak.upgrade() {
            let modello = app.global::<FileFoto>().get_modello();
            fai(&app, Azione::Rinomina(modello.into()));
        }
    });
    let weak = app.as_weak();
    g.on_unisci(move |come| {
        if let Some(app) = weak.upgrade() {
            let tipo = match come {
                5 => Unione::Hdr,
                6 => Unione::Panorama,
                7 => Unione::Pila(Pila::Fuoco),
                8 => Unione::Pila(Pila::Media),
                9 => Unione::Pila(Pila::Fermo),
                10 => Unione::Pila(Pila::Scie),
                _ => return,
            };
            unisci(&app, tipo, come);
        }
    });
    g.on_ferma(|| FERMA.store(true, Ordering::Relaxed));
}

/// The merge under way is asked to stop.
static FERMA: AtomicBool = AtomicBool::new(false);

/// The name `modello` gives to a photo, the `n`-th of those renamed.
fn nuovo_nome(modello: &str, g: &Gruppo, n: usize) -> String {
    let meta = kroma_motore::esporta::meta_di(&g.foto);
    kroma_motore::esporta::nome_da(modello, &g.foto, &meta, n)
}

/// Makes one photo of those selected, on a worker. The photos stay as they are.
fn unisci(app: &MainWindow, tipo: Unione, come: i32) {
    let g = app.global::<FileFoto>();
    let foto: Vec<PathBuf> = libreria::da_trattare(app)
        .into_iter()
        .map(|g| g.foto)
        .collect();
    if foto.len() < 2 || g.get_in_corso() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    FERMA.store(false, Ordering::Relaxed);
    g.set_lavoro(come);
    g.set_quota(0.0);
    g.set_in_corso(true);
    g.set_fatto(0);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let vista = Arc::new(AtomicI32::new(0));
        let va = |quota: f32| {
            // The line moves by hundredths: more often nobody would see.
            let cento = (quota * 100.0) as i32;
            if vista.swap(cento, Ordering::Relaxed) != cento {
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.global::<FileFoto>().set_quota(quota);
                });
            }
            !FERMA.load(Ordering::Relaxed)
        };
        let esito = crate::lontano::unisci(&foto, tipo, &va)
            .unwrap_or_else(|| unioni::unisci(&foto, tipo, va));
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.global::<FileFoto>().set_lavoro(0);
            if esito.is_err() && FERMA.load(Ordering::Relaxed) {
                app.global::<FileFoto>().set_in_corso(false);
                return;
            }
            let azione = Azione::Unisci(tipo);
            match esito {
                Ok(p) => {
                    let mosse = [p.clone(), kroma_motore::sidecar::percorso(&p)]
                        .into_iter()
                        .filter(|p| p.is_file())
                        .map(|a| Mossa {
                            da: foto[0].clone(),
                            a,
                        })
                        .collect();
                    finito(&app, azione, &[p], mosse, &[]);
                }
                Err(e) => {
                    avviso!("cannot merge: {e}");
                    finito(&app, azione, &[], Vec::new(), &[e]);
                }
            }
        });
    });
}

/// Shows `foto` in the system's file manager.
fn mostra(foto: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{}", foto.display()))
        .spawn();
    #[cfg(target_os = "linux")]
    if let Some(c) = foto.parent() {
        let _ = std::process::Command::new("xdg-open").arg(c).spawn();
    }
    let _ = foto;
}

/// Asks for the folder, then moves or copies there.
fn scegli_dove(app: &MainWindow, sposta: bool, titolo: &str) {
    if libreria::da_trattare(app).is_empty() {
        return;
    }
    if crate::window::sceglitore_interno() {
        crate::scelta_cartella::apri_per(
            app,
            if sposta {
                crate::scelta_cartella::Scopo::Sposta
            } else {
                crate::scelta_cartella::Scopo::Copia
            },
        );
        return;
    }
    #[cfg(not(target_os = "android"))]
    {
        let weak = app.as_weak();
        crate::window::scegli_cartella_sistema(titolo, move |p| {
            if let Some(app) = weak.upgrade() {
                verso(&app, sposta, p);
            }
        });
    }
    #[cfg(target_os = "android")]
    let _ = titolo;
}

/// Moves or copies the photos chosen to `cartella`.
pub fn verso(app: &MainWindow, sposta: bool, cartella: PathBuf) {
    fai(
        app,
        if sposta {
            Azione::Sposta(cartella)
        } else {
            Azione::Copia(cartella)
        },
    );
}

/// Does `azione` to the photos chosen (the open one in the develop view).
fn fai(app: &MainWindow, azione: Azione) {
    let g = app.global::<FileFoto>();
    let mut gruppi = libreria::da_trattare(app);
    // Copies go with their photo when that goes too.
    let foto: std::collections::HashSet<PathBuf> = gruppi.iter().map(|g| g.foto.clone()).collect();
    gruppi.retain(|g| !copie::e_copia(&g.foto) || !foto.contains(&*copie::vero(&g.foto)));
    if gruppi.is_empty() || g.get_in_corso() {
        return;
    }
    crate::aptica::vibra(TipoAptico::Scatto);
    // What was changed last is in the file before the file goes.
    crate::modifiche::registra(app, true);
    if !matches!(azione, Azione::Copia(_)) {
        libreria::lascia(app, &gruppi);
    }
    g.set_in_corso(true);
    g.set_fatto(0);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        crate::modifiche::attendi();
        let mut mosse = Vec::new();
        let mut andate = Vec::new();
        let mut errori = Vec::new();
        for (n, r) in gruppi.into_iter().enumerate() {
            let con_lei = copie::di(&r.foto);
            match esegui(&azione, &r, n + 1) {
                Ok(m) => {
                    if !m.is_empty() {
                        andate.extend(con_lei);
                        andate.push(r.foto);
                    }
                    mosse.extend(m);
                }
                Err(e) => {
                    avviso!("{}: {e}", r.foto.display());
                    errori.push(e);
                }
            }
        }
        let _ =
            weak.upgrade_in_event_loop(move |app| finito(&app, azione, &andate, mosse, &errori));
    });
}

fn esegui(azione: &Azione, r: &Gruppo, n: usize) -> Result<Vec<Mossa>, String> {
    match azione {
        Azione::Cestino => file::cestina(r),
        Azione::Sposta(c) => file::sposta(r, c).map_err(|e| e.to_string()),
        Azione::Copia(c) => file::copia(r, c).map_err(|e| e.to_string()),
        Azione::Rinomina(modello) => {
            file::rinomina(r, &nuovo_nome(modello, r, n)).map_err(|e| e.to_string())
        }
        Azione::Unisci(_) => Ok(Vec::new()),
    }
}

fn finito(
    app: &MainWindow,
    azione: Azione,
    andate: &[PathBuf],
    mosse: Vec<Mossa>,
    errori: &[String],
) {
    let g = app.global::<FileFoto>();
    g.set_in_corso(false);
    let conta = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    g.set_quante(conta(andate.len()));
    g.set_fallite(conta(errori.len()));
    g.set_dettaglio(
        errori
            .first()
            .map(String::as_str)
            .unwrap_or_default()
            .into(),
    );
    g.set_dove(match &azione {
        Azione::Sposta(c) | Azione::Copia(c) => nome(c).into(),
        Azione::Unisci(_) => andate.first().map(|p| nome(p)).unwrap_or_default().into(),
        Azione::Cestino | Azione::Rinomina(_) => slint::SharedString::new(),
    });
    crate::aptica::vibra(if errori.is_empty() {
        TipoAptico::Conferma
    } else {
        TipoAptico::Scatto
    });
    if matches!(azione, Azione::Sposta(_) | Azione::Rinomina(_)) {
        crate::raccolte::mosse(app, &mosse);
    }
    match &azione {
        // The new names, or the new photo, among the others: it is the one shown.
        Azione::Rinomina(_) | Azione::Unisci(_) => {
            libreria::rileggi(app, mosse.first().map(|m| m.a.clone()));
        }
        Azione::Copia(_) => libreria::arrivate(app, &mosse),
        _ => {
            libreria::togli(app, andate);
            libreria::arrivate(app, &mosse);
        }
    }
    g.set_lontane(azione == Azione::Cestino && andate.iter().any(|p| crate::lontano::collegata(p)));
    g.set_annullabile(!mosse.is_empty());
    g.set_fatto(azione.numero());
    ULTIMA.set((!mosse.is_empty()).then_some((azione, mosse)));
}

fn nome(c: &std::path::Path) -> String {
    c.file_name()
        .map_or_else(|| c.display().to_string(), |n| n.to_string_lossy().into())
}

/// Takes the last one back.
fn annulla(app: &MainWindow) {
    let Some((azione, mosse)) = ULTIMA.take() else {
        return;
    };
    let g = app.global::<FileFoto>();
    g.set_fatto(0);
    g.set_in_corso(true);
    let prima = mosse.first().map(|m| m.da.clone());
    let ritorno: Vec<Mossa> = matches!(azione, Azione::Sposta(_) | Azione::Rinomina(_))
        .then(|| {
            mosse
                .iter()
                .map(|m| Mossa {
                    da: m.a.clone(),
                    a: m.da.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let esito = match azione {
            Azione::Cestino => file::dal_cestino(&mosse),
            Azione::Sposta(_) | Azione::Rinomina(_) => {
                file::rimetti(&mosse).map_err(|e| e.to_string())
            }
            // The copies go to the trash: someone may have changed them already.
            Azione::Copia(_) | Azione::Unisci(_) => mosse
                .iter()
                .filter(|m| m.a.is_file())
                .try_for_each(|m| file::cestina_file(&m.a)),
        };
        let _ = weak.upgrade_in_event_loop(move |app| {
            let g = app.global::<FileFoto>();
            g.set_in_corso(false);
            if esito.is_ok() {
                crate::raccolte::mosse(&app, &ritorno);
            }
            if let Err(e) = esito {
                avviso!("cannot take it back: {e}");
                g.set_dettaglio(e.into());
                g.set_annullabile(false);
                g.set_fatto(4);
            }
            crate::aptica::vibra(TipoAptico::Conferma);
            libreria::rileggi(&app, prima);
        });
    });
}
