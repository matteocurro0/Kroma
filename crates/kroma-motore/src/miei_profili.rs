//! Profiles the user brought in: camera profiles (`.dcp`), which take the place of the RAW's own
//! colours when it is decoded, and 3D LUTs (`.cube`), which work on the developed picture. The
//! files are copied in one folder of Kroma's; the photo's settings name them by their id.

use lightcraft_pipeline::lut::{self, Lut3d};
use lightcraft_raw::dcp::{DcpProfile, parse_dcp};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

/// The extensions of the files profiles are read from.
pub const ESTENSIONI: &[&str] = &["dcp", "cube", "zip"];

/// How profile ids begin, by kind.
const DCP: &str = "dcp:";
const LUT: &str = "lut:";

/// The biggest file read: a 64³ LUT in text is about 7 MB, a 256³ one 450.
const PESO: u64 = 512 << 20;

/// A profile of the user's.
#[derive(Clone, Debug)]
pub struct Profilo {
    /// `dcp:…` or `lut:…`.
    pub id: String,
    /// The name its file gives it, else the file's own.
    pub nome: String,
    /// The camera a `.dcp` is for, as the file says it ("" for a LUT).
    pub fotocamera: String,
    file: PathBuf,
    dcp: Option<Arc<DcpProfile>>,
}

fn registro() -> &'static RwLock<Vec<Profilo>> {
    static R: OnceLock<RwLock<Vec<Profilo>>> = OnceLock::new();
    R.get_or_init(RwLock::default)
}

/// The user's profiles, by name.
#[must_use]
pub fn elenco() -> Vec<Profilo> {
    registro()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Whether `id` names a camera profile: the photo is decoded with it.
#[must_use]
pub fn di_fotocamera(id: &str) -> bool {
    id.starts_with(DCP)
}

/// The camera profile called `id`, if it is here.
pub(crate) fn dcp(id: &str) -> Option<Arc<DcpProfile>> {
    if !di_fotocamera(id) {
        return None;
    }
    registro()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|p| p.id == id)?
        .dcp
        .clone()
}

/// Whether the profile is for the camera `marca` `modello`: "Canon EOS 200D" for a Canon whose
/// model says the same. A LUT is for all.
#[must_use]
pub fn adatto(p: &Profilo, marca: &str, modello: &str) -> bool {
    let pulito = |t: &str| -> String {
        t.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    if p.fotocamera.is_empty() {
        return true;
    }
    let (suo, modello) = (pulito(&p.fotocamera), pulito(modello));
    // The file may name the maker differently ("NIKON CORPORATION" and "Nikon").
    let marca = pulito(marca.split_whitespace().next().unwrap_or(""));
    let nudo = |t: &str| t.strip_prefix(&marca).unwrap_or(t).to_owned();
    !modello.is_empty() && nudo(&suo) == nudo(&modello)
}

/// Whether `p` may hold profiles, by its extension.
#[must_use]
pub fn e_profilo(p: &Path) -> bool {
    ESTENSIONI.iter().any(|e| ha_estensione(p, e))
}

/// A name for an id and a file: letters, digits and dashes.
fn lumaca(t: &str) -> String {
    let mut s = String::new();
    for c in t.chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    s.trim_end_matches('-').chars().take(80).collect()
}

/// Reads one profile and makes it ready to use, under the id its file name gives.
fn apri(file: &Path, bytes: &[u8]) -> Result<Profilo, String> {
    let tronco = file
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nome = |t: Option<&str>| {
        t.map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(&tronco)
            .to_owned()
    };
    if ha_estensione(file, "dcp") {
        let p = parse_dcp(bytes).map_err(|e| e.to_string())?;
        return Ok(Profilo {
            id: format!("{DCP}{}", lumaca(&tronco)),
            nome: nome(Some(&p.name)),
            fotocamera: p.camera_model.trim().to_owned(),
            file: file.to_path_buf(),
            dcp: Some(Arc::new(p)),
        });
    }
    let testo = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let l = Lut3d::parse_cube(testo.trim_start_matches('\u{feff}'))?;
    let id = format!("{LUT}{}", lumaca(&tronco));
    let nome = nome(l.title.as_deref());
    lut::register(&id, l);
    Ok(Profilo {
        id,
        nome,
        fotocamera: String::new(),
        file: file.to_path_buf(),
        dcp: None,
    })
}

fn ha_estensione(p: &Path, e: &str) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e))
}

fn leggi(p: &Path) -> Result<Vec<u8>, String> {
    let m = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > PESO {
        return Err("too large".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

/// The profile files under `da`, folders searched.
fn cerca(da: &Path, livelli: usize, fuori: &mut Vec<PathBuf>) {
    if da.is_dir() {
        let Ok(d) = std::fs::read_dir(da) else { return };
        let mut v: Vec<_> = d.filter_map(Result::ok).map(|e| e.path()).collect();
        v.sort();
        for p in v {
            if p.is_file() && ["dcp", "cube"].iter().any(|e| ha_estensione(&p, e)) {
                fuori.push(p);
            } else if p.is_dir() && livelli > 0 {
                cerca(&p, livelli - 1, fuori);
            }
        }
    } else if ESTENSIONI.iter().any(|e| ha_estensione(da, e)) {
        fuori.push(da.to_path_buf());
    }
}

fn metti(p: Profilo) {
    let mut r = registro().write().unwrap_or_else(PoisonError::into_inner);
    r.retain(|x| x.id != p.id);
    r.push(p);
    r.sort_by_key(|p| p.nome.to_lowercase());
}

/// Where they are kept.
static CARTELLA: OnceLock<PathBuf> = OnceLock::new();

/// The file of the profile `id`, when it is here.
#[must_use]
pub fn file_di(id: &str) -> Option<PathBuf> {
    elenco().into_iter().find(|p| p.id == id).map(|p| p.file)
}

/// Keeps the profile `id` as another device sent it.
pub fn ricevi(id: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = CARTELLA.get().ok_or("no folder")?;
    let (nome, est) = match (id.strip_prefix(DCP), id.strip_prefix(LUT)) {
        (Some(n), _) => (n, "dcp"),
        (_, Some(n)) => (n, "cube"),
        _ => return Err("not a profile".into()),
    };
    // The id comes from outside: it can only be what a file's name becomes.
    if nome.is_empty() || lumaca(nome) != nome {
        return Err("not a profile's name".into());
    }
    let f = dir.join(format!("{nome}.{est}"));
    let p = apri(&f, bytes)?;
    if f.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&f, bytes))
        .map_err(|e| e.to_string())?;
    metti(p);
    Ok(())
}

/// Makes the profiles kept in `cartella` ready to use.
pub fn carica(cartella: &Path) {
    let _ = CARTELLA.set(cartella.to_path_buf());
    let mut file = Vec::new();
    cerca(cartella, 0, &mut file);
    for f in file {
        if let Ok(p) = leggi(&f).and_then(|b| apri(&f, &b)) {
            metti(p);
        }
    }
}

/// Copies the profiles of `da` (files, folders with what is inside them, zips) in `cartella` and
/// makes them ready. How many came in, and the files that could not be read.
pub fn importa(da: &[PathBuf], cartella: &Path) -> (usize, Vec<(String, String)>) {
    let mut file = Vec::new();
    for d in da {
        cerca(d, 8, &mut file);
    }
    let mut letti: Vec<(PathBuf, Result<Vec<u8>, String>)> = Vec::new();
    for f in file {
        let b = leggi(&f);
        match b {
            Ok(b) if ha_estensione(&f, "zip") => {
                match lightcraft_engine::preset_import::read_zip(&b) {
                    Ok(v) => letti.extend(
                        v.into_iter()
                            .map(|(n, b)| (PathBuf::from(n), Ok(b)))
                            .filter(|(n, _)| ["dcp", "cube"].iter().any(|e| ha_estensione(n, e))),
                    ),
                    Err(e) => letti.push((f, Err(e))),
                }
            }
            b => letti.push((f, b)),
        }
    }
    let mut quanti = 0;
    let mut falliti = Vec::new();
    for (f, b) in letti {
        let nome = f
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let esito = b.and_then(|b| {
            let e = if ha_estensione(&f, "dcp") {
                "dcp"
            } else {
                "cube"
            };
            // Two files of the same name that differ are two profiles.
            let tronco = lumaca(&f.file_stem().unwrap_or_default().to_string_lossy());
            let mut posto = cartella.join(format!("{tronco}.{e}"));
            let mut k = 2;
            while std::fs::read(&posto).is_ok_and(|c| c != b) {
                posto = cartella.join(format!("{tronco}-{k}.{e}"));
                k += 1;
            }
            let mut p = apri(&posto, &b)?;
            if p.nome == p.file.file_stem().unwrap_or_default().to_string_lossy() {
                // Without a name inside, the original file's one, as it was written.
                p.nome = f
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            }
            std::fs::create_dir_all(cartella)
                .and_then(|()| std::fs::write(&posto, &b))
                .map_err(|e| e.to_string())?;
            Ok(p)
        });
        match esito {
            Ok(p) => {
                metti(p);
                quanti += 1;
            }
            Err(e) => falliti.push((nome, e)),
        }
    }
    (quanti, falliti)
}

/// Takes the profile `id` away, with its copy.
pub fn togli(id: &str) {
    let mut r = registro().write().unwrap_or_else(PoisonError::into_inner);
    r.retain(|p| {
        if p.id == id {
            let _ = std::fs::remove_file(&p.file);
        }
        p.id != id
    });
    lut::unregister(id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DevelopSettings, carica_byte};

    fn cubo(titolo: &str, scambia: bool) -> String {
        let mut t = format!("TITLE \"{titolo}\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    t += &if scambia {
                        format!("{b} {g} {r}\n")
                    } else {
                        format!("{r} {g} {b}\n")
                    };
                }
            }
        }
        t
    }

    #[test]
    fn profiles_come_in_are_kept_and_change_the_photo() {
        let d = std::env::temp_dir().join(format!("kroma-profili-{}", std::process::id()));
        let (da, a) = (d.join("da/dentro"), d.join("a"));
        std::fs::create_dir_all(&da).expect("dir");
        std::fs::write(da.join("Teal Look.cube"), cubo("Scambia", true)).expect("write");
        std::fs::write(da.join("rotta.cube"), "LUT_3D_SIZE x").expect("write");
        let p = DcpProfile {
            name: "Vivid mia".into(),
            camera_model: "Canon EOS 200D".into(),
            color: lightcraft_raw::ColorData {
                illuminant: [21, 0],
                color_matrix: [
                    Some(lightcraft_color::Mat3([
                        [0.8, -0.2, -0.1],
                        [-0.4, 1.2, 0.2],
                        [-0.1, 0.2, 0.6],
                    ])),
                    None,
                ],
                ..Default::default()
            },
        };
        let dcp = lightcraft_raw::dcp::write_dcp(&p).expect("dcp");
        std::fs::write(da.join("Canon Vivid.dcp"), dcp).expect("write");

        let (quanti, falliti) = importa(&[d.join("da")], &a);
        assert_eq!((quanti, falliti.len()), (2, 1), "{falliti:?}");
        assert_eq!(falliti[0].0, "rotta.cube");
        // Again: the same two, not four.
        importa(&[d.join("da")], &a);
        let miei = |id: &str| {
            elenco()
                .into_iter()
                .filter(|p| p.id.starts_with(id))
                .count()
        };
        assert_eq!((miei("lut:teal-look"), miei("dcp:canon-vivid")), (1, 1));
        let v = elenco();
        let c = v.iter().find(|p| p.id == "dcp:canon-vivid").expect("dcp");
        assert_eq!(c.nome, "Vivid mia");
        assert!(adatto(c, "Canon", "Canon EOS 200D"));
        assert!(adatto(c, "Canon", "EOS 200D"));
        assert!(!adatto(c, "Canon", "Canon EOS 250D"));

        // The LUT swaps red and blue, on the pipeline.
        let mut png = Vec::new();
        {
            let mut e = png::Encoder::new(&mut png, 8, 8);
            e.set_color(png::ColorType::Rgb);
            let mut w = e.write_header().expect("png");
            w.write_image_data(&[200, 60, 30].repeat(64)).expect("png");
        }
        let foto = carica_byte(Path::new("x.png"), &png, 100).expect("photo");
        let mut s = DevelopSettings::default();
        let colore =
            |s: &DevelopSettings| match crate::sviluppa(&foto, s, 8, 8, &Default::default()) {
                crate::Risultato::Pixel { immagine, .. } => immagine.data[30],
                crate::Risultato::Texture { .. } => unreachable!("no window here"),
            };
        let prima = colore(&s);
        s.profile.id = "lut:teal-look".into();
        let dopo = colore(&s);
        assert!(
            prima[0] > prima[2] && dopo[2] > dopo[0],
            "{prima:?} {dopo:?}"
        );

        togli("lut:teal-look");
        assert_eq!(miei("lut:teal-look"), 0);
        assert!(!a.join("teal-look.cube").exists());
        // Started again, what was kept is there.
        carica(&a);
        assert_eq!(miei("dcp:canon-vivid"), 1);
        togli("dcp:canon-vivid");
        let _ = std::fs::remove_dir_all(&d);
    }
}
