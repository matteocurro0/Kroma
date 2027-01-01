//! What the neural networks are asked about a photo, as plain data: a device that has the photo
//! only small lets the computer with the original look, and gets the same answer back.

use crate::cancella::{self, Erase};
use crate::develop::SegMask;
use crate::intelligenti::{self, Cosa, Vista};
use crate::maschere::{MaskShape, Point};
use crate::{DevelopSettings, Foto};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A question about a photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Ricerca {
    /// Where something is.
    Maschera(Cosa),
    /// The thing under these touches, and not under those.
    Tocchi(Vec<Point>, Vec<Point>),
    /// How near everything is.
    Distanze,
    /// The blur following the distances, with the subject in focus. Those the settings have
    /// already are not measured again.
    Sfocatura,
    /// What is found by itself in the settings and not in these ones, found again here.
    Ritrova(Box<DevelopSettings>),
    /// The thing under a touch, to erase; with its shadow.
    Tocco(Point, bool),
    /// Who passes by, with their shadows.
    Passanti(bool),
    /// What one of the improvements works on ([`crate::migliora`]).
    Migliora(usize),
    /// Where the light comes from.
    Sole,
    /// Where the photo's subject is, for a crop.
    Inquadratura,
    /// The fillings of what the settings erase.
    Toppe,
}

/// What was found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Trovato {
    /// To [`Ricerca::Maschera`], [`Ricerca::Tocchi`] and [`Ricerca::Migliora`].
    Forma(Option<Box<MaskShape>>),
    /// To [`Ricerca::Distanze`].
    Mappa(Option<Box<SegMask>>),
    /// To [`Ricerca::Sfocatura`] and [`Ricerca::Ritrova`]: the settings with it.
    Impostazioni(Box<DevelopSettings>),
    /// To [`Ricerca::Tocco`] and [`Ricerca::Passanti`].
    Cancellate(Vec<Erase>),
    /// To [`Ricerca::Sole`].
    Punto(Option<(f64, f64)>),
    /// To [`Ricerca::Inquadratura`].
    Area(Option<crate::ritaglio::Area>),
    /// To [`Ricerca::Toppe`], as [`cancella::toppe`] says them.
    Toppe(Vec<Vec<u8>>),
}

impl Trovato {
    /// The shape found.
    #[must_use]
    pub fn forma(self) -> Option<MaskShape> {
        match self {
            Self::Forma(f) => f.map(|f| *f),
            _ => None,
        }
    }

    /// How near everything is.
    #[must_use]
    pub fn mappa(self) -> Option<SegMask> {
        match self {
            Self::Mappa(m) => m.map(|m| *m),
            _ => None,
        }
    }

    /// The settings with what was found.
    #[must_use]
    pub fn impostazioni(self) -> Option<DevelopSettings> {
        match self {
            Self::Impostazioni(s) => Some(*s),
            _ => None,
        }
    }

    /// What is to be erased.
    #[must_use]
    pub fn cancellate(self) -> Vec<Erase> {
        match self {
            Self::Cancellate(v) => v,
            _ => Vec::new(),
        }
    }
}

/// Looks for `r` on `foto` with settings `s`. Slow: call it on a worker. `occhio` gives what the
/// networks look at, so that it is prepared once for several questions.
pub fn cerca(
    foto: &Foto,
    s: &DevelopSettings,
    r: &Ricerca,
    occhio: &dyn Fn() -> Arc<Vista>,
) -> Result<Trovato, String> {
    let forma = |f: Option<MaskShape>| Trovato::Forma(f.map(Box::new));
    Ok(match r {
        Ricerca::Maschera(c) => forma(intelligenti::trova(&occhio(), *c)),
        Ricerca::Tocchi(si, no) => forma(intelligenti::tocca(&occhio(), si, no)),
        Ricerca::Distanze => Trovato::Mappa(intelligenti::profondita(&occhio()).map(Box::new)),
        Ricerca::Sfocatura => {
            let (mut n, v) = (s.clone(), occhio());
            let mappa = n.lens_blur.depth.take();
            let mappa = mappa.or_else(|| intelligenti::profondita(&v));
            crate::sfocatura::per_profondita(&mut n, &v, mappa);
            Trovato::Impostazioni(Box::new(n))
        }
        Ricerca::Ritrova(prima) => {
            let mut n = s.clone();
            intelligenti::ritrova(foto, &mut n, prima);
            Trovato::Impostazioni(Box::new(n))
        }
        Ricerca::Tocco(p, ombra) => {
            Trovato::Cancellate(cancella::al_tocco(foto, *p, *ombra).into_iter().collect())
        }
        Ricerca::Passanti(ombra) => {
            let v = intelligenti::vista(foto, &DevelopSettings::default());
            let mut t = intelligenti::passanti(&v);
            if *ombra {
                for e in &mut t {
                    cancella::con_ombra(&v, e);
                }
            }
            Trovato::Cancellate(t)
        }
        Ricerca::Migliora(i) => forma(crate::migliora::cerca(&occhio(), *i)),
        Ricerca::Sole => Trovato::Punto(crate::atmosfera::sole(&occhio())),
        Ricerca::Inquadratura => Trovato::Area(crate::ritaglio::soggetto(&occhio())),
        Ricerca::Toppe => {
            cancella::assicura(foto, s)?;
            Trovato::Toppe(cancella::toppe(&foto.percorso, s))
        }
    })
}
