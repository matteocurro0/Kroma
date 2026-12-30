//! Soft proofing: how a photo will look elsewhere, in a smaller colour space or printed on a paper
//! whose profile the user has, and which of its colours do not fit there.

use lightcraft_engine::proof::{self, ProofIntent};
use lightcraft_pipeline::{OutputSpace, Proof};
use std::path::{Path, PathBuf};

/// What to simulate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Prova {
    /// A paper loaded with [`carta`], 0 for none: the space counts then.
    pub carta: u64,
    /// 0 sRGB, 1 Display P3, 2 Adobe RGB.
    pub spazio: u8,
    /// The colours that do not fit there, in red.
    pub fuori: bool,
    /// The colours that do not fit on this screen, in blue.
    pub schermo: bool,
}

impl Prova {
    pub(crate) fn per_richiesta(self) -> Proof {
        Proof {
            space: match self.spazio {
                1 => OutputSpace::DisplayP3,
                2 => OutputSpace::AdobeRgb,
                _ => OutputSpace::Srgb,
            },
            dest_warning: self.fuori,
            display_warning: self.schermo,
            profile: self.carta,
        }
    }
}

/// Whether `p` is named like a printer's profile.
#[must_use]
pub fn e_carta(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("icc") || e.eq_ignore_ascii_case("icm"))
}

/// Reads the profile of a paper: what [`Prova::carta`] takes, and its name. `bianco` also shows
/// the white of the paper and the black of the ink; `relativo` cuts the colours that do not fit
/// instead of making room for them.
///
/// # Errors
/// The file cannot be read, or is no profile of a printer.
pub fn carta(p: &Path, bianco: bool, relativo: bool) -> Result<(u64, String), String> {
    let come = if relativo {
        ProofIntent::Relative
    } else {
        ProofIntent::Perceptual
    };
    proof::load(&p.to_string_lossy(), come, bianco).map(|p| (p.id, p.name))
}

/// Copies profiles, or those in the folders of `da`, into `cartella`: how many, and what failed.
pub fn importa(da: &[PathBuf], cartella: &Path) -> (usize, Vec<(String, String)>) {
    let mut file = Vec::new();
    for p in da {
        if p.is_dir() {
            file.extend(crate::scheda::dentro(p, e_carta));
        } else {
            file.push(p.clone());
        }
    }
    let (mut quanti, mut errori) = (0, Vec::new());
    for p in file {
        let nome = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let fatto = carta(&p, false, false).and_then(|_| {
            std::fs::create_dir_all(cartella).map_err(|e| e.to_string())?;
            std::fs::copy(&p, cartella.join(&nome)).map_err(|e| e.to_string())
        });
        match fatto {
            Ok(_) => quanti += 1,
            Err(e) => errori.push((nome, e)),
        }
    }
    (quanti, errori)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Foto, Risultato, Sopra, StageCache, sviluppa_con_velo};

    #[test]
    fn colours_that_do_not_fit_are_marked() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foto/astronauta.jpg");
        let foto: Foto = crate::carica(&p, 800).expect("opens");
        // The orange of the suit pushed well past what sRGB holds.
        let mut s = crate::DevelopSettings::default();
        s.color.saturation = 100.0;
        let rossi = |prova: Option<Prova>| {
            let sopra = Sopra {
                prova,
                ..Sopra::default()
            };
            let c = StageCache::default();
            match sviluppa_con_velo(&foto, &s, (400, 400), None, sopra, &c) {
                Risultato::Pixel { immagine, .. } => immagine
                    .data
                    .iter()
                    .filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 0)
                    .count(),
                Risultato::Texture { .. } => unreachable!("no window"),
            }
        };
        let con = |spazio, fuori| {
            rossi(Some(Prova {
                spazio,
                fuori,
                ..Prova::default()
            }))
        };
        let (niente, srgb, adobe) = (con(0, false), con(0, true), con(2, true));
        assert!(srgb > niente + 1000, "sRGB {srgb}, unmarked {niente}");
        assert!(adobe < srgb, "Adobe RGB is larger: {adobe} against {srgb}");
    }
}
