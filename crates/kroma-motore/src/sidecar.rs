//! The `.kroma` file next to each photo: its develop settings and its rating, flag and colour
//! label. Kroma keeps no catalogue: this file is the photo's edit (`IMG_1813.CR2.kroma`).
//!
//! JSON, written atomically (a temporary file renamed over the old one), so a crash never
//! leaves half a file. Unknown fields from a newer Kroma are kept when the file is rewritten.

use crate::DevelopSettings;
use crate::cronologia::Salvata;
use crate::segni::Marchi;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The format's version; a reader refuses files from a newer major version.
pub const VERSIONE: u32 = 1;

/// A photo's flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bandiera {
    /// Neither picked nor rejected.
    #[default]
    Nessuna,
    /// Picked.
    Scelta,
    /// Rejected.
    Scartata,
}

/// What a `.kroma` file holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sidecar {
    /// Format version ([`VERSIONE`]).
    pub kroma: u32,
    /// LightCraft's develop settings, as LightCraft writes them.
    pub impostazioni: DevelopSettings,
    /// Stars, 0 to 5.
    #[serde(default)]
    pub valutazione: u8,
    /// Picked, rejected or neither.
    #[serde(default)]
    pub bandiera: Bandiera,
    /// Colour label: "", "red", "yellow", "green", "blue", "purple".
    #[serde(default)]
    pub etichetta: String,
    /// Keywords.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parole: Vec<String>,
    /// Title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub titolo: String,
    /// Caption.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub didascalia: String,
    /// Seconds the camera's clock was behind: the capture time is moved by them.
    #[serde(default, skip_serializing_if = "zero")]
    pub sposta_data: i64,
    /// Where it was taken, latitude and longitude, when the user says so; else what the camera
    /// wrote counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luogo: Option<[f64; 2]>,
    /// The pile the photo is in: the name of the photo on top of it, in the same folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pila: String,
    /// The steps of the edit, so undo works after the photo is closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cronologia: Option<Salvata>,
    /// Edits set aside, to go back to or to compare.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versioni: Vec<Versione>,
    /// Settings another device changed in another way, until the user chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflitto: Option<crate::unione::Conflitto>,
    /// The marks the photo's XMP had when Kroma last read or wrote it: what differs from them
    /// was changed by another editor since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp: Option<Marchi>,
    /// Fields this version does not know, kept as they were.
    #[serde(flatten)]
    pub altro: serde_json::Map<String, serde_json::Value>,
}

fn zero(n: &i64) -> bool {
    *n == 0
}

/// An edit of the photo set aside under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Versione {
    /// The user's name for it.
    pub nome: String,
    /// All its settings.
    pub impostazioni: DevelopSettings,
}

impl Sidecar {
    /// A file for a photo never edited.
    #[must_use]
    pub fn nuovo(impostazioni: DevelopSettings) -> Self {
        Self {
            kroma: VERSIONE,
            impostazioni,
            valutazione: 0,
            bandiera: Bandiera::Nessuna,
            etichetta: String::new(),
            parole: Vec::new(),
            titolo: String::new(),
            didascalia: String::new(),
            sposta_data: 0,
            luogo: None,
            pila: String::new(),
            cronologia: None,
            versioni: Vec::new(),
            conflitto: None,
            xmp: None,
            altro: serde_json::Map::new(),
        }
    }
}

/// Where the `.kroma` file of `foto` lives: next to it, the photo's whole name plus `.kroma`.
#[must_use]
pub fn percorso(foto: &Path) -> PathBuf {
    let mut nome = foto.as_os_str().to_owned();
    nome.push(".kroma");
    PathBuf::from(nome)
}

/// Why a `.kroma` file could not be read.
#[derive(Debug)]
#[non_exhaustive]
pub enum ErroreSidecar {
    /// Reading or writing failed.
    Io(std::io::Error),
    /// Not a `.kroma` file, or damaged.
    Formato(String),
    /// Written by a newer Kroma with an incompatible format.
    TroppoNuovo(u32),
}

impl std::fmt::Display for ErroreSidecar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Formato(m) => write!(f, "damaged .kroma file: {m}"),
            Self::TroppoNuovo(v) => write!(f, ".kroma file from a newer Kroma (format {v})"),
        }
    }
}

impl std::error::Error for ErroreSidecar {}

/// Reads the `.kroma` file at `path`; `Ok(None)` when there is none.
pub fn leggi(path: &Path) -> Result<Option<Sidecar>, ErroreSidecar> {
    let testo = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ErroreSidecar::Io(e)),
    };
    let v: serde_json::Value =
        serde_json::from_str(&testo).map_err(|e| ErroreSidecar::Formato(e.to_string()))?;
    let versione = v
        .get("kroma")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    if versione > VERSIONE {
        return Err(ErroreSidecar::TroppoNuovo(versione));
    }
    serde_json::from_value(v)
        .map(Some)
        .map_err(|e| ErroreSidecar::Formato(e.to_string()))
}

/// Writes `s` to `path` atomically.
pub fn scrivi(path: &Path, s: &Sidecar) -> Result<(), ErroreSidecar> {
    let testo =
        serde_json::to_string_pretty(s).map_err(|e| ErroreSidecar::Formato(e.to_string()))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, testo).map_err(ErroreSidecar::Io)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        ErroreSidecar::Io(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cartella(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kroma-sidecar-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    #[test]
    fn round_trips_settings_and_keeps_unknown_fields() {
        let d = cartella("rt");
        let foto = d.join("IMG_1813.CR2");
        let p = percorso(&foto);
        assert_eq!(p, d.join("IMG_1813.CR2.kroma"));
        assert!(leggi(&p).expect("read").is_none());

        let mut s = DevelopSettings::default();
        s.light.exposure = 0.7;
        s.curve.master = vec![
            lightcraft_geom::Point { x: 0.0, y: 0.0 },
            lightcraft_geom::Point { x: 1.0, y: 0.9 },
        ];
        let mut file = Sidecar::nuovo(s.clone());
        file.valutazione = 4;
        file.bandiera = Bandiera::Scelta;
        file.altro
            .insert("futuro".into(), serde_json::json!({"a": 1}));
        scrivi(&p, &file).expect("write");
        let letto = leggi(&p).expect("read").expect("present");
        assert_eq!(letto, file);
        assert_eq!(letto.impostazioni, s);
        assert!(!d.join("IMG_1813.CR2.kroma.tmp").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refuses_newer_formats_and_damage() {
        let d = cartella("bad");
        let p = d.join("a.jpg.kroma");
        std::fs::write(&p, r#"{"kroma": 99, "impostazioni": {}}"#).expect("write");
        assert!(matches!(leggi(&p), Err(ErroreSidecar::TroppoNuovo(99))));
        std::fs::write(&p, "not json").expect("write");
        assert!(matches!(leggi(&p), Err(ErroreSidecar::Formato(_))));
        let _ = std::fs::remove_dir_all(&d);
    }
}
