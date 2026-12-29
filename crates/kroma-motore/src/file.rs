//! What is done to the photos' files: to the trash, to another folder, copied. A photo goes with
//! what belongs to it: its `.kroma`, its `.xmp`, and the camera's JPEG when the two are shown as
//! one. Nothing is ever overwritten: a name already taken gets a number.

use crate::{copie, segni, sidecar};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A photo as the library shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gruppo {
    /// The photo itself.
    pub foto: PathBuf,
    /// The camera's JPEG (or HEIF) of the same shot, shown with it.
    pub gemella: Option<PathBuf>,
}

impl Gruppo {
    /// Every file of it that exists: the photo first.
    #[must_use]
    pub fn file(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        for f in std::iter::once(&self.foto).chain(&self.gemella) {
            v.push(f.clone());
            v.extend(Some(sidecar::percorso(f)).filter(|p| p.is_file()));
            v.extend(segni::xmp_di(f));
        }
        // Its virtual copies are nothing without it.
        for c in copie::di(&self.foto) {
            v.push(c.clone());
            v.extend(Some(sidecar::percorso(&c)).filter(|p| p.is_file()));
        }
        let mut viste = Vec::new();
        v.retain(|p| {
            let nuova = !viste.contains(p);
            viste.push(p.clone());
            nuova
        });
        v
    }
}

/// A file that went from one place to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mossa {
    /// Where it was.
    pub da: PathBuf,
    /// Where it is now.
    pub a: PathBuf,
}

/// Groups each RAW with the camera's JPEG of the same name: the photos left, with their pair.
/// Only a JPEG or a HEIF can be a pair.
#[must_use]
pub fn accoppia(foto: Vec<PathBuf>) -> Vec<Gruppo> {
    use std::collections::HashMap;
    let chiave = |p: &Path| {
        Some((
            p.parent()?.to_path_buf(),
            p.file_stem()?.to_string_lossy().to_lowercase(),
        ))
    };
    let mut raw = HashMap::new();
    for (i, p) in foto.iter().enumerate() {
        if !segni::e_sviluppata(p)
            && let Some(k) = chiave(p)
        {
            raw.entry(k).or_insert(i);
        }
    }
    let mut gemelle: HashMap<usize, usize> = HashMap::new();
    let mut presa = vec![false; foto.len()];
    for (i, p) in foto.iter().enumerate() {
        if e_gemella(p)
            && let Some(&r) = chiave(p).and_then(|k| raw.get(&k))
            && let std::collections::hash_map::Entry::Vacant(v) = gemelle.entry(r)
        {
            v.insert(i);
            presa[i] = true;
        }
    }
    foto.iter()
        .enumerate()
        .filter(|(i, _)| !presa[*i])
        .map(|(i, p)| Gruppo {
            foto: p.clone(),
            gemella: gemelle.get(&i).map(|&g| foto[g].clone()),
        })
        .collect()
}

fn e_gemella(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["jpg", "jpeg", "heic", "heif", "hif"]
            .iter()
            .any(|x| x.eq_ignore_ascii_case(e))
    })
}

/// The part of a file's name shared by all of a photo: `IMG_1` of `IMG_1.CR2.kroma`.
fn radice(foto: &Path) -> OsString {
    foto.file_stem().unwrap_or_default().to_owned()
}

/// Where the files of `g` go in `cartella`: their names, with the same number after the common
/// part when one of them is taken.
fn destinazioni(g: &Gruppo, cartella: &Path) -> Vec<Mossa> {
    let base = radice(&g.foto).to_string_lossy().into_owned();
    let file = g.file();
    let con = |n: u32| -> Vec<Mossa> {
        file.iter()
            .map(|f| {
                let nome = f.file_name().unwrap_or_default().to_string_lossy();
                // The pair's name can differ in case: the common part is as long all the same.
                let coda = nome.get(base.len()..).unwrap_or_default();
                let testa = nome.get(..base.len()).unwrap_or(&nome);
                let a = if n < 2 {
                    cartella.join(&*nome)
                } else {
                    cartella.join(format!("{testa}-{n}{coda}"))
                };
                Mossa { da: f.clone(), a }
            })
            .collect()
    };
    let mut n = 1;
    loop {
        let m = con(n);
        if m.iter().all(|m| !occupato(&m.a)) {
            return m;
        }
        n += 1;
    }
}

/// A virtual copy stays beside its photo, under the name that says which one it is.
fn non_copia(g: &Gruppo) -> std::io::Result<()> {
    if copie::e_copia(&g.foto) {
        return Err(std::io::Error::other("a virtual copy stays with its photo"));
    }
    Ok(())
}

fn occupato(p: &Path) -> bool {
    // A photo of another format with the same name would share its `.xmp`: only the exact file
    // counts, the `.xmp` being one of those checked.
    p.symlink_metadata().is_ok()
}

/// Copies one file without ever writing over another, and checks that it is all there.
fn copia_file(da: &Path, a: &Path) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    let mut letto = std::fs::File::open(da)?;
    let mut scritto = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(a)?;
    let esito = std::io::copy(&mut letto, &mut scritto).and_then(|n| {
        scritto.sync_all()?;
        let info = letto.metadata()?;
        if n != info.len() {
            return Err(Error::new(ErrorKind::UnexpectedEof, "incomplete copy"));
        }
        // The date is the photo's, not the copy's; some drives cannot keep it.
        if let Ok(t) = info.modified() {
            let _ = scritto.set_modified(t);
        }
        Ok(())
    });
    if esito.is_err() {
        drop(scritto);
        let _ = std::fs::remove_file(a);
    }
    esito
}

/// Copies the files of `g` into `cartella`. All of them or none.
pub fn copia(g: &Gruppo, cartella: &Path) -> std::io::Result<Vec<Mossa>> {
    non_copia(g)?;
    std::fs::create_dir_all(cartella)?;
    let mosse = destinazioni(g, cartella);
    for (i, m) in mosse.iter().enumerate() {
        if let Err(e) = copia_file(&m.da, &m.a) {
            for f in &mosse[..i] {
                let _ = std::fs::remove_file(&f.a);
            }
            return Err(e);
        }
    }
    Ok(mosse)
}

/// Moves the files of `g` into `cartella`, on another drive too. All of them or none.
pub fn sposta(g: &Gruppo, cartella: &Path) -> std::io::Result<Vec<Mossa>> {
    non_copia(g)?;
    let stessa = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    std::fs::create_dir_all(cartella)?;
    if g.foto.parent().is_some_and(|p| stessa(p, cartella)) {
        return Ok(Vec::new());
    }
    let mosse = destinazioni(g, cartella);
    muovi(&mosse)?;
    Ok(mosse)
}

/// Gives the files of `g` the name `nome`, each with its own ending; a name already taken gets a
/// number. All of them or none.
pub fn rinomina(g: &Gruppo, nome: &str) -> std::io::Result<Vec<Mossa>> {
    non_copia(g)?;
    let base = radice(&g.foto).to_string_lossy().into_owned();
    if nome.is_empty() || nome == base {
        return Ok(Vec::new());
    }
    let file = g.file();
    let con = |n: u32| -> Vec<Mossa> {
        let nuovo = if n < 2 {
            nome.to_owned()
        } else {
            format!("{nome}-{n}")
        };
        file.iter()
            .map(|f| {
                let vecchio = f.file_name().unwrap_or_default().to_string_lossy();
                let coda = vecchio.get(base.len()..).unwrap_or_default();
                Mossa {
                    da: f.clone(),
                    a: f.with_file_name(format!("{nuovo}{coda}")),
                }
            })
            .collect()
    };
    // Only the letters' case differs: on some drives the new name is the old file.
    let stesso = nome.to_lowercase() == base.to_lowercase();
    let mut n = 1;
    let mosse = loop {
        let m = con(n);
        if stesso || m.iter().all(|m| !occupato(&m.a)) {
            break m;
        }
        n += 1;
    };
    if stesso {
        // Through a name of passage, which works on every drive.
        let via: Vec<Mossa> = mosse
            .iter()
            .map(|m| {
                let nome = m.a.file_name().unwrap_or_default().to_string_lossy();
                Mossa {
                    da: m.da.clone(),
                    a: m.a.with_file_name(format!("{nome}.kroma-tmp")),
                }
            })
            .collect();
        muovi(&via)?;
        let arrivo: Vec<Mossa> = via
            .iter()
            .zip(&mosse)
            .map(|(v, m)| Mossa {
                da: v.a.clone(),
                a: m.a.clone(),
            })
            .collect();
        if let Err(e) = muovi(&arrivo) {
            let _ = rimetti(&via);
            return Err(e);
        }
    } else {
        muovi(&mosse)?;
    }
    Ok(mosse)
}

/// Makes `mosse`, and takes them back if one fails.
fn muovi(mosse: &[Mossa]) -> std::io::Result<()> {
    for (i, m) in mosse.iter().enumerate() {
        if let Err(e) = muovi_file(&m.da, &m.a) {
            for f in mosse[..i].iter().rev() {
                let _ = muovi_file(&f.a, &f.da);
            }
            return Err(e);
        }
    }
    Ok(())
}

fn muovi_file(da: &Path, a: &Path) -> std::io::Result<()> {
    if occupato(a) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    if std::fs::rename(da, a).is_ok() {
        return Ok(());
    }
    // Another drive: a whole copy, then the original goes.
    copia_file(da, a)?;
    std::fs::remove_file(da).inspect_err(|_| {
        let _ = std::fs::remove_file(a);
    })
}

/// Takes `mosse` back: every file where it was, unless something is there now.
pub fn rimetti(mosse: &[Mossa]) -> std::io::Result<()> {
    let indietro: Vec<Mossa> = mosse
        .iter()
        .rev()
        .map(|m| Mossa {
            da: m.a.clone(),
            a: m.da.clone(),
        })
        .collect();
    muovi(&indietro)
}

/// Days a photo stays in Android's trash.
#[cfg(any(target_os = "android", test))]
const GIORNI: u64 = 30;

/// Android's own trash: the file stays where it is under a name the system knows
/// (`.trashed-<when it goes>-<name>`), and shows in the trash of its file manager and gallery.
#[cfg(any(target_os = "android", test))]
fn nel_cestino_android(file: Vec<PathBuf>, adesso: u64) -> std::io::Result<Vec<Mossa>> {
    let scade = adesso + GIORNI * 24 * 3600;
    let mosse: Vec<Mossa> = file
        .into_iter()
        .map(|da| {
            let nome = da.file_name().unwrap_or_default().to_string_lossy();
            let a = da.with_file_name(format!(".trashed-{scade}-{nome}"));
            Mossa { da, a }
        })
        .collect();
    muovi(&mosse)?;
    Ok(mosse)
}

/// Puts the files of `g` in the system's trash. What [`dal_cestino`] needs to take them back.
#[cfg(target_os = "android")]
pub fn cestina(g: &Gruppo) -> Result<Vec<Mossa>, String> {
    cestina_tutti(g.file())
}

#[cfg(target_os = "android")]
fn cestina_tutti(file: Vec<PathBuf>) -> Result<Vec<Mossa>, String> {
    let adesso = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    nel_cestino_android(file, adesso).map_err(|e| e.to_string())
}

/// Puts the files of `g` in the system's trash. What [`dal_cestino`] needs to take them back.
#[cfg(not(target_os = "android"))]
pub fn cestina(g: &Gruppo) -> Result<Vec<Mossa>, String> {
    cestina_tutti(g.file())
}

#[cfg(not(target_os = "android"))]
fn cestina_tutti(file: Vec<PathBuf>) -> Result<Vec<Mossa>, String> {
    trash::delete_all(&file).map_err(|e| e.to_string())?;
    Ok(file
        .into_iter()
        .map(|f| Mossa {
            da: f,
            a: PathBuf::new(),
        })
        .collect())
}

/// Puts one file in the system's trash.
pub fn cestina_file(p: &Path) -> Result<(), String> {
    cestina_tutti(vec![p.to_path_buf()]).map(drop)
}

/// Takes back from the trash what [`cestina`] put there.
#[cfg(target_os = "android")]
pub fn dal_cestino(mosse: &[Mossa]) -> Result<(), String> {
    rimetti(mosse).map_err(|e| e.to_string())
}

/// Takes back from the trash what [`cestina`] put there.
#[cfg(all(
    not(target_os = "android"),
    any(windows, all(unix, not(target_os = "macos"), not(target_os = "ios")))
))]
pub fn dal_cestino(mosse: &[Mossa]) -> Result<(), String> {
    let mut nel_cestino = trash::os_limited::list().map_err(|e| e.to_string())?;
    // The same name may have been thrown away before: the last one is this.
    nel_cestino.sort_by_key(|i| std::cmp::Reverse(i.time_deleted));
    let mut da_rimettere = Vec::new();
    for m in mosse {
        let i = nel_cestino
            .iter()
            .position(|i| i.original_path() == m.da)
            .ok_or_else(|| format!("{}: no longer in the trash", m.da.display()))?;
        da_rimettere.push(nel_cestino.remove(i));
    }
    trash::os_limited::restore_all(da_rimettere).map_err(|e| e.to_string())
}

/// Takes back from the trash what [`cestina`] put there: not possible on this system.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn dal_cestino(_: &[Mossa]) -> Result<(), String> {
    Err("take it back from the system's trash".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Posto(PathBuf);

    impl Posto {
        fn nuovo(nome: &str) -> Self {
            let d = std::env::temp_dir().join(format!("kroma-file-{nome}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("a")).expect("dir");
            std::fs::create_dir_all(d.join("b")).expect("dir");
            Self(d)
        }

        fn scrivi(&self, nome: &str, testo: &str) -> PathBuf {
            let p = self.0.join(nome);
            std::fs::write(&p, testo).expect("write");
            p
        }

        fn nomi(&self, c: &str) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.0.join(c))
                .expect("dir")
                .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
    }

    impl Drop for Posto {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_raw_and_its_jpeg_are_one_photo() {
        let p = |n: &str| PathBuf::from(n);
        let g = accoppia(vec![
            p("a/IMG_1.CR2"),
            p("a/IMG_1.jpg"),
            p("a/img_2.JPG"),
            p("a/IMG_2.CR2"),
            p("a/IMG_3.JPG"),
            p("b/IMG_1.JPG"),
            p("a/IMG_1.png"),
        ]);
        let v: Vec<(PathBuf, Option<PathBuf>)> =
            g.into_iter().map(|g| (g.foto, g.gemella)).collect();
        assert_eq!(
            v,
            [
                (p("a/IMG_1.CR2"), Some(p("a/IMG_1.jpg"))),
                (p("a/IMG_2.CR2"), Some(p("a/img_2.JPG"))),
                (p("a/IMG_3.JPG"), None),
                (p("b/IMG_1.JPG"), None),
                (p("a/IMG_1.png"), None),
            ]
        );
    }

    #[test]
    fn a_photo_moves_with_all_that_is_its_own_and_comes_back() {
        let d = Posto::nuovo("sposta");
        let foto = d.scrivi("a/IMG_1.CR2", "raw");
        let gemella = Some(d.scrivi("a/IMG_1.JPG", "jpeg"));
        d.scrivi("a/IMG_1.CR2.kroma", "kroma");
        d.scrivi("a/IMG_1.xmp", "xmp");
        d.scrivi("a/IMG_10.CR2", "other");
        // The name is taken over there, by one of them only.
        d.scrivi("b/IMG_1.JPG", "not to be lost");
        let g = Gruppo { foto, gemella };
        let mosse = sposta(&g, &d.0.join("b")).expect("move");
        assert_eq!(d.nomi("a"), ["IMG_10.CR2"]);
        assert_eq!(
            d.nomi("b"),
            [
                "IMG_1-2.CR2",
                "IMG_1-2.CR2.kroma",
                "IMG_1-2.JPG",
                "IMG_1-2.xmp",
                "IMG_1.JPG"
            ]
        );
        let li = std::fs::read_to_string(d.0.join("b/IMG_1.JPG")).expect("read");
        assert_eq!(li, "not to be lost");
        rimetti(&mosse).expect("back");
        assert_eq!(d.nomi("a").len(), 5);
        assert_eq!(d.nomi("b"), ["IMG_1.JPG"]);
        // Where it is already: nothing to do.
        assert_eq!(sposta(&g, &d.0.join("a")).expect("same"), []);
        copia(&g, &d.0.join("a")).expect("copy");
        assert_eq!(d.nomi("a").len(), 9);
    }

    #[test]
    fn a_photo_is_renamed_with_all_that_is_its_own() {
        let d = Posto::nuovo("rinomina");
        let foto = d.scrivi("a/IMG_1.CR2", "raw");
        let gemella = Some(d.scrivi("a/img_1.JPG", "jpeg"));
        d.scrivi("a/IMG_1.CR2.kroma", "kroma");
        d.scrivi("a/mare.jpg", "another");
        let g = Gruppo { foto, gemella };
        assert_eq!(rinomina(&g, "IMG_1").expect("same"), []);
        let mosse = rinomina(&g, "mare").expect("renamed");
        assert_eq!(
            d.nomi("a"),
            ["mare.CR2", "mare.CR2.kroma", "mare.JPG", "mare.jpg"]
        );
        rimetti(&mosse).expect("back");
        // The very name of a file that is there: a number, for all of them.
        d.scrivi("a/mare.CR2", "a third");
        rinomina(&g, "mare").expect("renamed");
        assert!(d.nomi("a").contains(&"mare-2.CR2.kroma".to_owned()));
        assert!(d.nomi("a").contains(&"mare-2.JPG".to_owned()));
    }

    #[test]
    fn a_move_that_fails_leaves_everything_as_it_was() {
        let d = Posto::nuovo("fallita");
        let foto = d.scrivi("a/IMG_1.CR2", "raw");
        let kroma = d.scrivi("a/IMG_1.CR2.kroma", "kroma");
        let (x, y) = (d.0.join("b/x"), d.0.join("b/y"));
        let mosse = [
            Mossa { da: foto, a: x },
            Mossa {
                da: kroma,
                a: y.clone(),
            },
        ];
        d.scrivi("b/y", "taken");
        assert!(muovi(&mosse).is_err());
        assert_eq!(d.nomi("a"), ["IMG_1.CR2", "IMG_1.CR2.kroma"]);
        assert_eq!(d.nomi("b"), ["y"]);
    }

    #[test]
    fn the_android_trash_keeps_the_name_the_system_looks_for() {
        let d = Posto::nuovo("cestino");
        let g = Gruppo {
            foto: d.scrivi("a/IMG_1.CR2", "raw"),
            gemella: None,
        };
        d.scrivi("a/IMG_1.CR2.kroma", "kroma");
        let m = nel_cestino_android(g.file(), 1000).expect("trash");
        assert_eq!(
            d.nomi("a"),
            [
                ".trashed-2593000-IMG_1.CR2",
                ".trashed-2593000-IMG_1.CR2.kroma"
            ]
        );
        rimetti(&m).expect("back");
        assert_eq!(d.nomi("a"), ["IMG_1.CR2", "IMG_1.CR2.kroma"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_desktop_trash_gives_back_what_it_took() {
        let casa = std::env::var_os("HOME").map(PathBuf::from).expect("home");
        let d = Posto(casa.join(format!(".kroma-prova-cestino-{}", std::process::id())));
        std::fs::create_dir_all(d.0.join("a")).expect("dir");
        let g = Gruppo {
            foto: d.scrivi("a/IMG_1.CR2", "raw"),
            gemella: None,
        };
        d.scrivi("a/IMG_1.CR2.kroma", "kroma");
        let m = cestina(&g).expect("trash");
        assert!(d.nomi("a").is_empty());
        dal_cestino(&m).expect("back");
        assert_eq!(d.nomi("a"), ["IMG_1.CR2", "IMG_1.CR2.kroma"]);
        assert_eq!(std::fs::read(&g.foto).expect("read"), b"raw");
    }
}
