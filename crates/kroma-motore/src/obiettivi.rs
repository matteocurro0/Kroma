//! Lens profiles for lenses whose files carry no correction of their own (Canon CR2, most
//! Nikon NEF): the lensfun database, read by LightCraft's engine when a photo is opened.
//!
//! The database is lensfun's `data/db` (CC BY-SA 3.0, by the lensfun contributors). It is data,
//! never bundled with Kroma: it is downloaded only when the user asks, into `<config>/lensfun`,
//! pinned to one lensfun commit by name, size and SHA-256 (LightCraft's downloader).

use lightcraft_engine::activity::Activity;
use lightcraft_engine::{lens_profiles, lensfun_download};
use std::path::{Path, PathBuf};

/// Where Kroma keeps the database: `<config>/lensfun`.
#[must_use]
pub fn cartella(config: &Path) -> PathBuf {
    config.join("lensfun")
}

/// Uses the database in `config`, when there is one (call once at start). Photos opened
/// afterwards get their lens's profile.
pub fn avvia(config: Option<&Path>) {
    let Some(config) = config else { return };
    let dir = cartella(config);
    lensfun_download::recover(&dir);
    lens_profiles::use_dir(Some(dir));
}

/// Whether the database is downloaded and complete.
#[must_use]
pub fn installati(config: &Path) -> bool {
    lensfun_download::installed(&cartella(config))
}

/// The download's size, in megabytes (rounded up).
#[must_use]
pub fn megabyte() -> u64 {
    lensfun_download::download_megabytes()
}

/// Where a download stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stato {
    /// Downloading: bytes received of the total.
    InCorso(u64, u64),
    /// Done and in use.
    Fatto,
    /// Failed, with the reason.
    Errore(String),
}

/// A download under way (it stops if dropped).
pub struct Scaricamento {
    lavoro: lensfun_download::Download,
    _attivita: Activity,
}

impl Scaricamento {
    /// Starts downloading the database into `config` on a background thread.
    ///
    /// # Errors
    /// When it cannot start (no download location, already running).
    pub fn avvia(config: &Path) -> Result<Self, String> {
        let attivita = Activity::default();
        let mut lavoro = lensfun_download::Download::default();
        lavoro.start(
            &cartella(config),
            lensfun_download::mirrors(),
            lensfun_download::FILES,
            &attivita,
        )?;
        Ok(Self {
            lavoro,
            _attivita: attivita,
        })
    }

    /// Where it stands now.
    #[must_use]
    pub fn stato(&self) -> Stato {
        match self.lavoro.state() {
            lensfun_download::State::Idle => Stato::InCorso(0, 0),
            lensfun_download::State::Running { bytes, total } => Stato::InCorso(bytes, total),
            lensfun_download::State::Done { .. } => Stato::Fatto,
            lensfun_download::State::Failed(e) => Stato::Errore(e),
            lensfun_download::State::Cancelled => Stato::Errore("cancelled".into()),
        }
    }
}

/// Whether a lens database is loaded (downloaded, or named by `LIGHTCRAFT_LENSFUN_DIR`).
#[must_use]
pub fn disponibili() -> bool {
    lens_profiles::database().is_some()
}
