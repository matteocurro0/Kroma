//! Who looks for things on a photo: the computer that has it, when it is there, else this device.

use crate::maschere::occhio;
use kroma_motore::ricerca::{self, Ricerca, Trovato};
use kroma_motore::{DevelopSettings, Foto};
use std::sync::Arc;

/// Looks for `r` on `foto` with settings `s`. Slow: call it on a worker ([`crate::lavoro::rete`]).
pub fn fai(foto: &Arc<Foto>, s: &DevelopSettings, r: &Ricerca) -> Result<Trovato, String> {
    if let Some(t) = crate::lontano::cerca(&foto.percorso, s, r) {
        return Ok(t);
    }
    ricerca::cerca(foto, s, r, &|| occhio(foto, s))
}

/// [`fai`], for what has no use for the reason it could not.
pub fn trova(foto: &Arc<Foto>, s: &DevelopSettings, r: &Ricerca) -> Option<Trovato> {
    fai(foto, s, r)
        .inspect_err(|e| avviso!("the search failed: {e}"))
        .ok()
}

/// Finds on `foto` what the masks and the blur of `s`, copied from elsewhere, cover here; `prima`
/// are the photo's own settings. Slow: on a worker.
pub fn completa(
    foto: &Arc<Foto>,
    s: DevelopSettings,
    prima: &DevelopSettings,
) -> Result<DevelopSettings, String> {
    match fai(foto, &s, &Ricerca::Ritrova(Box::new(prima.clone())))? {
        Trovato::Impostazioni(n) => Ok(*n),
        _ => Ok(s),
    }
}
