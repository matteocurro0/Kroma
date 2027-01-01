//! Photos read before they are asked for: those next to the one open, and the last ones seen.
//! A RAW takes a second or more to decode; one that is here opens at once.

use kroma_motore::{DevelopSettings, Foto, copie, pulito};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// Room for the photos kept, in bytes: about four on a computer, two on a phone.
const SPAZIO: usize = if cfg!(target_os = "android") {
    110 << 20
} else {
    450 << 20
};
/// The photo just opened is developed first.
const ATTESA: Duration = Duration::from_millis(350);

/// What a photo was read from: the file as it was, and the camera profile.
#[derive(Clone, PartialEq)]
struct Chiave {
    percorso: PathBuf,
    file: (u64, Option<SystemTime>),
    profilo: String,
}

fn chiave(p: &Path, s: &DevelopSettings) -> Option<Chiave> {
    // Its RAW without noise comes and goes: that one is always read.
    if pulito::quanto(s) > 0.0 {
        return None;
    }
    let m = std::fs::metadata(copie::vero(p)).ok()?;
    Some(Chiave {
        percorso: p.to_path_buf(),
        file: (m.len(), m.modified().ok()),
        profilo: kroma_motore::profilo_di(s).to_owned(),
    })
}

/// The photos kept, the last used at the end.
static TENUTE: Mutex<Vec<(Chiave, Foto)>> = Mutex::new(Vec::new());
/// Held while a photo is read ahead: one at a time.
static LAVORO: Mutex<()> = Mutex::new(());
/// The photo being read ahead.
static IN_CORSO: Mutex<Option<PathBuf>> = Mutex::new(None);
static GIRO: AtomicU64 = AtomicU64::new(0);

fn blocca<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn trova(k: &Chiave) -> Option<Foto> {
    let mut t = blocca(&TENUTE);
    let i = t.iter().position(|x| x.0 == *k)?;
    let x = t.remove(i);
    let f = x.1.clone();
    t.push(x);
    Some(f)
}

/// `p`, if it was read already for settings like `s`. Waits for it when it is being read.
pub fn prendi(p: &Path, s: &DevelopSettings) -> Option<Foto> {
    let k = chiave(p, s)?;
    if let Some(f) = trova(&k) {
        return Some(f);
    }
    if blocca(&IN_CORSO).as_deref() != Some(p) {
        return None;
    }
    drop(blocca(&LAVORO));
    trova(&k)
}

/// Keeps `foto`, read for `s`; the ones not used for longest go when there is no room.
pub fn tieni(foto: &Foto, s: &DevelopSettings) {
    let Some(k) = chiave(&foto.percorso, s) else {
        return;
    };
    let peso = |f: &Foto| std::mem::size_of_val(f.sorgente.data.as_slice());
    let mut t = blocca(&TENUTE);
    t.retain(|x| x.0.percorso != k.percorso);
    t.push((k, foto.clone()));
    let mut tutto: usize = t.iter().map(|x| peso(&x.1)).sum();
    while tutto > SPAZIO && t.len() > 1 {
        tutto -= peso(&t.remove(0).1);
    }
}

/// Reads `vicine` on the side, in order, unless another photo is opened in the meantime.
pub fn prepara(vicine: Vec<PathBuf>) {
    let giro = GIRO.fetch_add(1, Ordering::Relaxed) + 1;
    if vicine.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(ATTESA);
        let _uno = blocca(&LAVORO);
        for p in vicine {
            if GIRO.load(Ordering::Relaxed) != giro {
                return;
            }
            let s = kroma_motore::segni::leggi(&p)
                .ok()
                .flatten()
                .map(|f| f.impostazioni)
                .unwrap_or_default();
            if chiave(&p, &s).is_none_or(|k| trova(&k).is_some()) {
                continue;
            }
            *blocca(&IN_CORSO) = Some(p.clone());
            let lato = crate::window::lato_sorgente();
            if let Ok(f) =
                kroma_motore::con_meta_processore(|| kroma_motore::carica_per(&p, lato, &s))
            {
                tieni(&f, &s);
            }
            *blocca(&IN_CORSO) = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_read_ahead_is_found_until_its_file_changes() {
        let dir = std::env::temp_dir().join(format!("kroma-anticipo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let p = dir.join("a.png");
        let scrivi = |lato: u32| {
            let mut e = png::Encoder::new(std::fs::File::create(&p).expect("file"), lato, lato);
            e.set_color(png::ColorType::Rgb);
            e.write_header()
                .expect("header")
                .write_image_data(&vec![90; (lato * lato * 3) as usize])
                .expect("data");
        };
        scrivi(40);
        let s = DevelopSettings::default();
        assert!(prendi(&p, &s).is_none());
        let f = kroma_motore::carica_per(&p, 100, &s).expect("opens");
        tieni(&f, &s);
        assert_eq!(prendi(&p, &s).expect("kept").sorgente.width, 40);
        scrivi(50);
        assert!(prendi(&p, &s).is_none(), "the file is another one now");
        let _ = std::fs::remove_dir_all(dir);
    }
}
