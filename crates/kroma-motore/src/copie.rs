//! Virtual copies: the same photo edited in another way, without its pixels twice.
//!
//! A copy is a small file beside the photo, `IMG_1.CR2-2.kcopia`, whose name says which photo it
//! is; its edits are in its own `.kroma`, like any photo's. Everything that reads pixels goes
//! through [`byte`] or [`vero`], so a copy is developed, exported and shown like the others.

use crate::sidecar::{self, Sidecar};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// The ending of a copy's file.
pub const ESTENSIONE: &str = "kcopia";

/// The most copies a photo can have.
const TANTE: u32 = 99;

/// The photo's file name and the copy's number, when `p` is a copy.
fn parti(p: &Path) -> Option<(&str, u32)> {
    let nome = p.file_name()?.to_str()?;
    let (nome, est) = nome.rsplit_once('.')?;
    if est != ESTENSIONE {
        return None;
    }
    let (foto, n) = nome.rsplit_once('-')?;
    let n = n.parse().ok()?;
    (!foto.is_empty()).then_some((foto, n))
}

/// Whether `p` is a virtual copy.
#[must_use]
pub fn e_copia(p: &Path) -> bool {
    parti(p).is_some()
}

/// The file with the pixels of `p`: the photo itself, unless `p` is a copy of it.
#[must_use]
pub fn vero(p: &Path) -> Cow<'_, Path> {
    parti(p).map_or(Cow::Borrowed(p), |(foto, _)| {
        Cow::Owned(p.with_file_name(foto))
    })
}

type Fornitore = dyn Fn(&Path) -> std::io::Result<Vec<u8>> + Send + Sync;

/// Who fetches the photos that are not here yet.
static FORNITORE: std::sync::OnceLock<Box<Fornitore>> = std::sync::OnceLock::new();

/// From now on `f` gives the content of the photos whose file is empty: those of a folder on
/// another device, fetched the first time they are read. Only the first call counts.
pub fn fornitore(f: impl Fn(&Path) -> std::io::Result<Vec<u8>> + Send + Sync + 'static) {
    let _ = FORNITORE.set(Box::new(f));
}

/// Reads the pixels' file of `p`. Slow when it is on another device: on a worker.
pub fn byte(p: &Path) -> std::io::Result<Vec<u8>> {
    let p = vero(p);
    let b = std::fs::read(&p)?;
    match FORNITORE.get() {
        Some(f) if b.is_empty() => f(&p),
        _ => Ok(b),
    }
}

/// The name shown for `p`: a copy has its number after the photo's name.
#[must_use]
pub fn mostrato(p: &Path) -> String {
    match parti(p) {
        Some((foto, n)) => format!("{foto} · {n}"),
        None => p.file_name().map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
    }
}

/// The name of `p` without its ending, for a file made from it: `IMG_1`, and `IMG_1-2` for the
/// second copy.
#[must_use]
pub fn radice(p: &Path) -> String {
    let di = |p: &Path| {
        p.file_stem()
            .map_or_else(|| "foto".into(), |s| s.to_string_lossy().into_owned())
    };
    match parti(p) {
        Some((foto, n)) => format!("{}-{n}", di(Path::new(foto))),
        None => di(p),
    }
}

fn numero(foto: &Path, n: u32) -> PathBuf {
    let mut nome = foto.as_os_str().to_owned();
    nome.push(format!("-{n}.{ESTENSIONE}"));
    PathBuf::from(nome)
}

/// The copies `foto` has.
#[must_use]
pub fn di(foto: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(nome)) = (foto.parent(), foto.file_name().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    // Few photos have any: a look at the first numbers says so without listing the folder.
    if !(2..=6).any(|n| numero(foto, n).is_file()) {
        return Vec::new();
    }
    let Ok(d) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(u32, PathBuf)> = d
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let (di, n) = parti(&p)?;
            (di == nome).then_some((n, p.clone()))
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, p)| p).collect()
}

/// Makes a copy of `foto` (or of one of its copies) with the edits and marks `s`.
pub fn crea(foto: &Path, s: &Sidecar) -> std::io::Result<PathBuf> {
    let foto = vero(foto);
    for n in 2..=TANTE {
        let p = numero(&foto, n);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(_) => {
                let mut s = s.clone();
                s.xmp = None;
                if let Err(e) = sidecar::scrivi(&sidecar::percorso(&p), &s) {
                    let _ = std::fs::remove_file(&p);
                    return Err(std::io::Error::other(e.to_string()));
                }
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many copies"))
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::DevelopSettings;
    use crate::file::{self, Gruppo};

    fn cartella(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kroma-copie-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("folder");
        d
    }

    #[test]
    fn a_copy_reads_its_photo_and_has_its_own_edits() {
        let d = cartella("legge");
        let foto = d.join("IMG-1.CR2");
        std::fs::write(&foto, b"pixels").expect("photo");
        assert!(!e_copia(&foto) && di(&foto).is_empty());
        let mut s = Sidecar::nuovo(DevelopSettings::default());
        s.valutazione = 4;
        let a = crea(&foto, &s).expect("copy");
        // A copy of the copy is another copy of the photo
        let b = crea(&a, &s).expect("copy");
        assert_eq!(di(&foto), [a.clone(), b.clone()]);
        assert_eq!(byte(&b).expect("read"), b"pixels");
        assert_eq!(vero(&b), foto);
        assert_eq!(mostrato(&b), "IMG-1.CR2 · 3");
        assert_eq!(radice(&b), "IMG-1-3");
        assert_eq!(radice(&foto), "IMG-1");
        let letto = crate::segni::leggi(&a).expect("read").expect("edits");
        assert_eq!(letto.valutazione, 4);
        std::fs::remove_dir_all(&d).expect("clean");
    }

    #[test]
    fn copies_go_with_their_photo() {
        let d = cartella("segue");
        let foto = d.join("a.CR2");
        std::fs::write(&foto, b"pixels").expect("photo");
        let s = Sidecar::nuovo(DevelopSettings::default());
        crea(&foto, &s).expect("copy");
        let g = |foto: &Path| Gruppo {
            foto: foto.to_path_buf(),
            gemella: None,
        };
        file::rinomina(&g(&foto), "b").expect("rename");
        let nuova = d.join("b.CR2");
        assert_eq!(di(&nuova), [d.join("b.CR2-2.kcopia")]);
        let altra = d.join("altra");
        file::sposta(&g(&nuova), &altra).expect("move");
        let c = di(&altra.join("b.CR2"));
        assert_eq!(c.len(), 1);
        assert!(sidecar::percorso(&c[0]).is_file());
        assert_eq!(byte(&c[0]).expect("read"), b"pixels");
        // On its own it has nowhere to go
        assert!(file::sposta(&g(&c[0]), &d).is_err());
        assert!(file::rinomina(&g(&c[0]), "x").is_err());
        std::fs::remove_dir_all(&d).expect("clean");
    }
}
