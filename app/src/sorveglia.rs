//! The folder shown is watched: photos that arrive in it (from a camera, another program, a
//! synced folder) come into the grid by themselves, and those that go leave it.
//!
//! Every few seconds a thread asks when the folders last changed, which costs one question to the
//! disk for each; only when one did are its photos listed again. A photo still being copied waits
//! until its size stands still.

use crate::libreria;
use crate::ui::MainWindow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Between a look and the next.
const PAUSA: Duration = Duration::from_secs(3);
/// Some drives do not say when a folder changed: every so many looks its photos are listed anyway.
const OGNI: u32 = 40;

/// The folder shown, whether with those inside it, and its photos.
#[derive(Clone, Default)]
struct Vista {
    cartella: Option<PathBuf>,
    sotto: bool,
    foto: Vec<PathBuf>,
}

static VISTA: Mutex<Option<Vista>> = Mutex::new(None);
/// Look again now, whatever the folders' dates say.
static SUBITO: AtomicBool = AtomicBool::new(false);

/// Something changed in `cartella`: it is looked at now, not at the next round.
pub fn guarda_ora(cartella: &Path) {
    let mia = VISTA
        .lock()
        .is_ok_and(|v| v.as_ref().and_then(|v| v.cartella.as_deref()) == Some(cartella));
    if mia {
        SUBITO.store(true, Ordering::SeqCst);
    }
}

/// The grid now shows `foto`, the photos of `cartella`; `None` when they are of no folder.
pub fn guarda(cartella: Option<PathBuf>, sotto: bool, foto: Vec<PathBuf>) {
    if let Ok(mut v) = VISTA.lock() {
        *v = cartella.map(|c| Vista {
            cartella: Some(c),
            sotto,
            foto,
        });
    }
}

/// When each folder at and inside `cartella` last changed.
fn date(cartella: &Path, sotto: bool) -> HashMap<PathBuf, Option<SystemTime>> {
    let quando = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut m = HashMap::from([(cartella.to_path_buf(), quando(cartella))]);
    if sotto {
        let mut da_vedere = vec![(cartella.to_path_buf(), 0)];
        while let Some((c, livello)) = da_vedere.pop() {
            let Ok(d) = std::fs::read_dir(&c) else {
                continue;
            };
            for e in d.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir())
                    && livello < 16
                    && !e.file_name().to_string_lossy().starts_with('.')
                {
                    let p = e.path();
                    m.insert(p.clone(), quando(&p));
                    da_vedere.push((p, livello + 1));
                }
            }
        }
    }
    m
}

/// Splits the photos not seen before in those ready and those still growing: `attese` has the
/// sizes seen the last time.
fn arrivate(
    nuove: Vec<PathBuf>,
    attese: &mut HashMap<PathBuf, u64>,
    lunga: impl Fn(&Path) -> u64,
) -> Vec<PathBuf> {
    let ora: HashMap<PathBuf, u64> = nuove
        .into_iter()
        .map(|p| {
            let n = lunga(&p);
            (p, n)
        })
        .collect();
    let (pronte, restano) = ora
        .into_iter()
        .partition(|(p, n)| *n > 0 && attese.get(p) == Some(n));
    *attese = restano;
    let mut v: Vec<PathBuf> = HashMap::into_keys(pronte).collect();
    v.sort();
    v
}

/// Starts watching.
pub fn avvia(app: &MainWindow) {
    use slint::ComponentHandle;
    let weak = app.as_weak();
    let _ = std::thread::Builder::new()
        .name("kroma-cartella".into())
        .spawn(move || {
            let mut prima = HashMap::new();
            let mut attese = HashMap::new();
            let mut quale: Option<(PathBuf, bool)> = None;
            let mut giri = 0u32;
            loop {
                let da = Instant::now();
                while da.elapsed() < PAUSA && !SUBITO.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let subito = SUBITO.swap(false, Ordering::SeqCst);
                let Some(v) = VISTA.lock().ok().and_then(|v| v.clone()) else {
                    quale = None;
                    continue;
                };
                let Some(cartella) = v.cartella.clone() else {
                    continue;
                };
                let questa = Some((cartella.clone(), v.sotto));
                giri = giri.wrapping_add(1);
                let ora = date(&cartella, v.sotto);
                let ferma = quale == questa && ora == prima && attese.is_empty();
                if quale != questa {
                    attese.clear();
                }
                quale = questa;
                prima = ora;
                if ferma && !subito && !giri.is_multiple_of(OGNI) {
                    continue;
                }
                let trovate = libreria::elenca(&cartella, v.sotto);
                let note: std::collections::HashSet<&PathBuf> = v.foto.iter().collect();
                let nuove: Vec<PathBuf> = trovate
                    .iter()
                    .filter(|p| !note.contains(p))
                    .cloned()
                    .collect();
                // The photos of another device are whole as soon as they have their name: they are
                // written aside, or stay empty until they are opened.
                let pronte = if crate::lontano::collegata(&cartella) {
                    nuove
                } else {
                    arrivate(nuove, &mut attese, |p| {
                        std::fs::metadata(kroma_motore::copie::vero(p)).map_or(0, |m| m.len())
                    })
                };
                // A folder that cannot be read (a card pulled out) empties nothing.
                let via = !trovate.is_empty() || cartella.is_dir();
                let foto: Vec<PathBuf> = v
                    .foto
                    .iter()
                    .filter(|p| !via || trovate.binary_search(p).is_ok())
                    .cloned()
                    .chain(pronte)
                    .collect();
                if foto.len() == v.foto.len() && foto.iter().all(|p| note.contains(p)) {
                    continue;
                }
                // The grid may be busy opening and not take them: they are offered again.
                prima.clear();
                if weak
                    .upgrade_in_event_loop(move |app| libreria::aggiorna(&app, &cartella, foto))
                    .is_err()
                {
                    return;
                }
            }
        });
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn a_photo_waits_until_it_is_whole() {
        let p = PathBuf::from("a.CR2");
        let mut attese = HashMap::new();
        assert!(arrivate(vec![p.clone()], &mut attese, |_| 0).is_empty());
        assert!(arrivate(vec![p.clone()], &mut attese, |_| 0).is_empty());
        assert!(arrivate(vec![p.clone()], &mut attese, |_| 10).is_empty());
        assert!(arrivate(vec![p.clone()], &mut attese, |_| 20).is_empty());
        assert_eq!(arrivate(vec![p.clone()], &mut attese, |_| 20), [p]);
        assert!(attese.is_empty());
    }

    #[test]
    fn a_folder_inside_counts_only_when_asked() {
        let d = std::env::temp_dir().join(format!("kroma-sorveglia-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("dentro/ancora")).expect("folders");
        assert_eq!(date(&d, false).len(), 1);
        assert_eq!(date(&d, true).len(), 3);
        std::fs::remove_dir_all(&d).expect("clean");
    }
}
