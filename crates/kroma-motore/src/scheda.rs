//! Photos brought in from a camera or a memory card: copied, never moved, into folders by date
//! when asked, with a second copy elsewhere. Every copy is read back and compared before it
//! counts, and photos already brought in are left alone.

use crate::file::{self, Gruppo};
use std::io::Read;
use std::path::{Path, PathBuf};

/// How the photos are laid out where they go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ordine {
    /// All in the folder itself.
    #[default]
    Insieme,
    /// `2026-08-14`
    Giorno,
    /// `2026/2026-08-14`
    Anno,
}

/// What to bring in, and where.
#[derive(Clone, Debug)]
pub struct Importa {
    /// The folder they go to.
    pub a: PathBuf,
    /// Where the second copy goes.
    pub copia: Option<PathBuf>,
    /// The folders made there.
    pub ordine: Ordine,
}

/// How it went.
#[derive(Debug, Default)]
pub struct Esito {
    /// The photos now there.
    pub arrivate: Vec<PathBuf>,
    /// How many were there already.
    pub gia: usize,
    /// Those that could not be copied, and why.
    pub errori: Vec<(PathBuf, String)>,
}

/// The cameras and cards connected: a name and the folder of their photos. Reads the disks: call
/// it on a worker.
#[must_use]
pub fn schede() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = lightcraft_engine::devices::devices_now()
        .into_iter()
        .map(|d| (d.name, d.path.into()))
        .collect();
    if cfg!(target_os = "android")
        && let Ok(dir) = std::fs::read_dir("/storage")
    {
        // The phone's own memory is "emulated"; a card or a reader has a volume's number.
        for d in dir.flatten() {
            let nome = d.file_name().to_string_lossy().into_owned();
            if nome != "emulated"
                && nome != "self"
                && let Some(p) = lightcraft_engine::devices::dcim_in(&d.path())
            {
                v.push((nome, p));
            }
        }
    }
    v
}

/// The photos in `da` and in the folders inside it, each RAW with its JPEG.
#[must_use]
pub fn elenca(da: &Path, e_foto: impl Fn(&Path) -> bool) -> Vec<Gruppo> {
    file::accoppia(dentro(da, e_foto))
}

/// The photos in `da` and in the folders inside it, in the order of their names.
#[must_use]
pub fn dentro(da: &Path, e_foto: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut foto = Vec::new();
    let mut cartelle = vec![(da.to_path_buf(), 0)];
    while let Some((c, livello)) = cartelle.pop() {
        let Ok(dir) = std::fs::read_dir(&c) else {
            continue;
        };
        for d in dir.flatten() {
            let Ok(t) = d.file_type() else { continue };
            let p = d.path();
            if t.is_dir() {
                // Links are not followed: they could go round for ever.
                if livello < 16 && !d.file_name().to_string_lossy().starts_with('.') {
                    cartelle.push((p, livello + 1));
                }
            } else if t.is_file() && e_foto(&p) {
                foto.push(p);
            }
        }
    }
    foto.sort();
    foto
}

/// Year, month and day of a number of days since 1970 (the civil calendar, UTC).
fn data(giorni: i64) -> (i64, u32, u32) {
    let z = giorni + 719_468;
    let era = z.div_euclid(146_097);
    let g = z.rem_euclid(146_097);
    let a = (g - g / 1460 + g / 36_524 - g / 146_096) / 365;
    let nell_anno = g - (365 * a + a / 4 - a / 100);
    let m = (5 * nell_anno + 2) / 153;
    let giorno = (nell_anno - (153 * m + 2) / 5 + 1) as u32;
    let mese = if m < 10 { m + 3 } else { m - 9 } as u32;
    (a + era * 400 + i64::from(mese <= 2), mese, giorno)
}

/// The folder of `a` a photo goes to.
fn cartella(foto: &Path, a: &Path, ordine: Ordine) -> PathBuf {
    if ordine == Ordine::Insieme {
        return a.to_path_buf();
    }
    // A photo that does not say when it was taken: when its file was written, on the card.
    let giorno = crate::esporta::meta_di(foto)
        .capture_time
        .map(|t| (i64::from(t.year), u32::from(t.month), u32::from(t.day)))
        .or_else(|| {
            let t = std::fs::metadata(foto).ok()?.modified().ok()?;
            let s = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(data(i64::try_from(s / 86_400).ok()?))
        });
    let Some((anno, mese, giorno)) = giorno else {
        return a.to_path_buf();
    };
    let giorno = format!("{anno:04}-{mese:02}-{giorno:02}");
    match ordine {
        Ordine::Anno => a.join(format!("{anno:04}")).join(giorno),
        _ => a.join(giorno),
    }
}

/// Whether two files hold the same bytes.
fn uguali(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut f, mut g) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if f.metadata()?.len() != g.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = f.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        g.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// `foto` is already in `dove`, under its name or with the number a copy gets.
fn c_e_gia(foto: &Path, dove: &Path) -> Option<PathBuf> {
    let radice = foto.file_stem()?.to_string_lossy().into_owned();
    let est = foto.extension().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| {
            dove.join(if n == 1 {
                format!("{radice}.{est}")
            } else {
                format!("{radice}-{n}.{est}")
            })
        })
        .take_while(|p| p.exists())
        .find(|p| uguali(foto, p).unwrap_or(false))
}

/// Copies `g` into `dove` and reads it back. The photo there, and whether it is new.
fn porta(g: &Gruppo, dove: &Path) -> Result<(PathBuf, bool), String> {
    if let Some(p) = c_e_gia(&g.foto, dove)
        && g.gemella
            .as_ref()
            .is_none_or(|x| c_e_gia(x, dove).is_some())
    {
        return Ok((p, false));
    }
    std::fs::create_dir_all(dove).map_err(|e| e.to_string())?;
    let mosse = file::copia(g, dove).map_err(|e| e.to_string())?;
    for m in &mosse {
        if !uguali(&m.da, &m.a).map_err(|e| e.to_string())? {
            for m in &mosse {
                let _ = std::fs::remove_file(&m.a);
            }
            return Err("the copy differs from the original".into());
        }
    }
    mosse
        .into_iter()
        .find(|m| m.da == g.foto)
        .map(|m| (m.a, true))
        .ok_or_else(|| "nothing was copied".into())
}

/// Brings `foto` in. `avanza` is told how many are done, and answers whether to go on.
pub fn importa(foto: &[Gruppo], come: &Importa, mut avanza: impl FnMut(usize) -> bool) -> Esito {
    let mut e = Esito::default();
    for (i, g) in foto.iter().enumerate() {
        if !avanza(i) {
            return e;
        }
        let esito = porta(g, &cartella(&g.foto, &come.a, come.ordine)).and_then(|r| {
            if let Some(c) = &come.copia {
                porta(g, &cartella(&g.foto, c, come.ordine))?;
            }
            Ok(r)
        });
        match esito {
            Ok((p, true)) => e.arrivate.push(p),
            Ok((_, false)) => e.gia += 1,
            Err(x) => e.errori.push((g.foto.clone(), x)),
        }
    }
    avanza(foto.len());
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_brought_in_once_with_its_second_copy() {
        let base = std::env::temp_dir().join(format!("kroma-scheda-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dcim = base.join("DCIM/100CANON");
        std::fs::create_dir_all(&dcim).expect("folder");
        for (n, b) in [
            ("IMG_1.CR2", "raw one"),
            ("IMG_1.JPG", "jpeg one"),
            ("IMG_2.CR2", "raw two"),
            ("IMG_2.THM", "no photo"),
        ] {
            std::fs::write(dcim.join(n), b).expect("file");
        }
        let foto = elenca(&base.join("DCIM"), |p| {
            p.extension().is_some_and(|e| e != "THM")
        });
        assert_eq!(foto.len(), 2);
        let (a, copia) = (base.join("foto"), base.join("copia"));
        // Another photo has the name of one of them.
        std::fs::create_dir_all(&a).expect("folder");
        std::fs::write(a.join("IMG_2.CR2"), "older").expect("file");
        let come = Importa {
            a: a.clone(),
            copia: Some(copia.clone()),
            ordine: Ordine::Insieme,
        };
        let e = importa(&foto, &come, |_| true);
        assert!(e.errori.is_empty(), "{:?}", e.errori);
        assert_eq!((e.arrivate.len(), e.gia), (2, 0));
        let leggi = |p: PathBuf| std::fs::read_to_string(p).expect("file");
        assert_eq!(leggi(a.join("IMG_1.JPG")), "jpeg one");
        assert_eq!(leggi(a.join("IMG_2.CR2")), "older");
        assert_eq!(leggi(a.join("IMG_2-2.CR2")), "raw two");
        assert_eq!(leggi(copia.join("IMG_2.CR2")), "raw two");
        // Again: nothing new. The card is as it was.
        let e = importa(&foto, &come, |_| true);
        assert_eq!((e.arrivate.len(), e.gia), (0, 2));
        assert_eq!(std::fs::read_dir(&dcim).expect("folder").count(), 4);
        // Stopped before the first.
        std::fs::remove_file(a.join("IMG_1.CR2")).expect("file");
        assert!(importa(&foto, &come, |_| false).arrivate.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn days_come_from_the_photo() {
        // It does not say when it was taken: the file's own date does.
        let p = std::env::temp_dir().join(format!("kroma-giorno-{}.jpg", std::process::id()));
        std::fs::write(&p, "no date in here").expect("file");
        let quando = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_582_977_600);
        std::fs::File::options()
            .write(true)
            .open(&p)
            .and_then(|f| f.set_modified(quando))
            .expect("date");
        let c = |o| cartella(&p, Path::new("/x"), o);
        assert_eq!(c(Ordine::Giorno), Path::new("/x/2020-02-29"));
        assert_eq!(c(Ordine::Anno), Path::new("/x/2020/2020-02-29"));
        assert_eq!(c(Ordine::Insieme), Path::new("/x"));
        let _ = std::fs::remove_file(&p);
        if let Some(d) = std::env::var_os("KROMA_RAW_SAMPLES") {
            let trovate = elenca(Path::new(&d), |p| p.extension().is_some_and(|e| e == "CR2"));
            for g in trovate {
                let c = cartella(&g.foto, Path::new("/x"), Ordine::Anno);
                assert_eq!(c.components().count(), 4, "{}", c.display());
            }
        }
    }
}
