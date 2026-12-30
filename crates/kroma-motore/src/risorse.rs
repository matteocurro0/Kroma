//! The files an edit needs besides the photo: the user's skies, the pictures of the layers,
//! camera profiles and LUTs. On another device the same edit needs them too.

use crate::{DevelopSettings, cielo, livelli, miei_profili};
use std::path::PathBuf;

/// The largest one sent.
pub const PESO: u64 = 80 << 20;

/// What `s` names. The ones that come with Kroma are named too: they have no file ([`file`]).
#[must_use]
pub fn nominate(s: &DevelopSettings) -> Vec<String> {
    let mut v = vec![s.sky.image.clone(), s.profile.id.clone()];
    v.extend(s.layers.iter().map(|l| l.image.clone()));
    v.retain(|n| {
        cielo::file(n).is_some()
            || livelli::file(n).is_some()
            || n.starts_with("dcp:")
            || n.starts_with("lut:")
    });
    v.sort();
    v.dedup();
    v
}

/// The file of `nome`, when it is on this device.
#[must_use]
pub fn file(nome: &str) -> Option<PathBuf> {
    cielo::file(nome)
        .or_else(|| livelli::file(nome))
        .filter(|f| f.is_file())
        .or_else(|| miei_profili::file_di(nome))
}

/// Keeps what another device sent under `nome`.
pub fn ricevi(nome: &str, bytes: &[u8]) -> Result<(), String> {
    match cielo::file(nome).or_else(|| livelli::file(nome)) {
        Some(f) => {
            let prova = f.with_extension("tmp");
            std::fs::write(&prova, bytes)
                .and_then(|()| std::fs::rename(&prova, &f))
                .map_err(|e| e.to_string())
        }
        None => miei_profili::ricevi(nome, bytes),
    }
}
