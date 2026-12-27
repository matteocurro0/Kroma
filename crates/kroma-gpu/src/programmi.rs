//! The compiled GPU programs, kept in a file between one start and the next. Compiling them takes
//! seconds on a phone, and Android's drivers leave keeping them to the app.
//!
//! The file is moved away while it is being used and comes back once the programs were built from
//! it: one that makes the driver fail is met once, not at every start.
#![allow(unsafe_code)] // wgpu cannot check the driver's own part of the file.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

struct Programmi {
    device: wgpu::Device,
    cache: wgpu::PipelineCache,
    file: PathBuf,
}

static APERTI: Mutex<Option<Programmi>> = Mutex::new(None);

fn in_uso(file: &Path) -> PathBuf {
    file.with_extension("in-uso")
}

/// Opens the programs `cartella` holds for `device`, if its driver can keep them.
pub fn apri(device: &wgpu::Device, cartella: &Path) {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return;
    }
    let Some(nome) = wgpu::util::pipeline_cache_key(&device.adapter_info()) else {
        return;
    };
    let file = cartella.join(nome).with_extension("bin");
    let _ = std::fs::create_dir_all(cartella);
    let uso = in_uso(&file);
    let _ = std::fs::remove_file(&uso);
    let dati = std::fs::rename(&file, &uso)
        .and_then(|()| std::fs::read(&uso))
        .ok();
    // SAFETY: the data was written by `salva`, whole, from `get_data`; wgpu checks its header
    // (driver, version) and starts empty when it does not match.
    let cache = unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("kroma"),
            data: dati.as_deref(),
            fallback: true,
        })
    };
    *APERTI.lock().unwrap_or_else(PoisonError::into_inner) = Some(Programmi {
        device: device.clone(),
        cache,
        file,
    });
}

/// The programs opened for `device`, to build pipelines from.
#[must_use]
pub fn di(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    APERTI
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|p| p.device == *device)
        .map(|p| p.cache.clone())
}

/// Writes the programs opened back, with those compiled since.
///
/// # Errors
/// The file could not be written.
pub fn salva() -> std::io::Result<()> {
    let aperti = APERTI.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(p) = aperti.as_ref() else {
        return Ok(());
    };
    let Some(dati) = p.cache.get_data() else {
        return Ok(());
    };
    let uso = in_uso(&p.file);
    std::fs::write(&uso, dati)?;
    std::fs::rename(&uso, &p.file)
}
