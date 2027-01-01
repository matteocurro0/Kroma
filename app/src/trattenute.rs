//! Textures shown by Slint are kept until the GPU has finished drawing them.
//!
//! wgpu frees a texture once its own submissions no longer use it. Slint's Skia renderer (the one
//! on Android) reads textures in submissions wgpu does not see, so a preview replaced by the next
//! one could be freed while the last frame was still drawing it. Every texture handed to Slint
//! therefore goes through [`posa`], which lets the replaced one go only when all the work
//! submitted until then is done.

use slint::wgpu_30::wgpu;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where a texture is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Posto {
    /// The developed photo.
    Foto,
    /// Its part in view, sharp, when zoomed.
    Nitida,
    /// The loupe.
    Lente,
    /// The clipping overlay.
    Tagli,
    /// The halo around the photo.
    Alone,
    /// The dust view.
    Polvere,
    /// The shown mask's colour.
    Velo,
    /// The vectorscope.
    Vettori,
}

const POSTI: usize = 8;

#[derive(Default)]
struct Tenute {
    mostrate: [Option<wgpu::Texture>; POSTI],
    /// Replaced, with a flag raised when the GPU is done with them.
    uscite: Vec<(wgpu::Texture, Arc<AtomicBool>)>,
}

thread_local! {
    static TENUTE: RefCell<Tenute> = RefCell::new(Tenute::default());
}

/// `texture` is now the one Slint shows at `posto` (`None`: nothing on the GPU).
pub fn posa(queue: &wgpu::Queue, posto: Posto, texture: Option<&wgpu::Texture>) {
    let libere = TENUTE.with_borrow_mut(|t| {
        let vecchia = &mut t.mostrate[posto as usize];
        if vecchia.as_ref() != texture
            && let Some(v) = std::mem::replace(vecchia, texture.cloned())
        {
            let finita = Arc::new(AtomicBool::new(false));
            let f = finita.clone();
            queue.on_submitted_work_done(move || f.store(true, Ordering::Release));
            t.uscite.push((v, finita));
        }
        t.uscite
            .extract_if(.., |(_, f)| f.load(Ordering::Acquire))
            .collect::<Vec<_>>()
    });
    drop(libere);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_attesa() -> usize {
        TENUTE.with_borrow(|t| t.uscite.len())
    }

    #[test]
    fn replaced_textures_wait_for_the_gpu_and_do_not_pile_up() {
        let Ok((_, device, queue)) = kroma_gpu::headless_device() else {
            eprintln!("no GPU device here: skipped");
            return;
        };
        let nuova = || {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let prima = nuova();
        posa(&queue, Posto::Foto, Some(&prima));
        posa(&queue, Posto::Nitida, Some(&prima));
        posa(&queue, Posto::Foto, Some(&prima));
        assert_eq!(in_attesa(), 0, "still shown");
        posa(&queue, Posto::Foto, Some(&nuova()));
        assert_eq!(in_attesa(), 1, "held until the GPU is done");
        for _ in 0..100 {
            queue.submit(None);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            posa(&queue, Posto::Foto, Some(&nuova()));
            assert!(in_attesa() <= 1, "freed as the GPU finishes");
        }
    }
}
