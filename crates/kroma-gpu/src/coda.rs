//! One caller at a time on the Vulkan queue.
//!
//! Vulkan requires that a queue is never used by two threads at once. wgpu takes care of that for
//! its own submissions, but Slint's Skia renderer (the only one on Android) submits its drawing
//! straight to wgpu's raw queue, behind wgpu's back, while Kroma's develop worker submits through
//! wgpu from another thread. On a phone's driver that ends in a frozen window after some edits.
//!
//! [`istanza_ordinata`] returns a wgpu instance whose queue entry points take one lock first. Both
//! wgpu and Skia look them up through the instance, so every submission goes through it.
#![allow(unsafe_code)] // Vulkan entry points.

use ash::vk::{self, Handle};
use std::ffi::{CStr, c_char};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use wgpu::hal;

/// The loader's own entry points. They dispatch on the handle, so they serve every device.
struct Vere {
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    submit: vk::PFN_vkQueueSubmit,
    wait_idle: vk::PFN_vkQueueWaitIdle,
    device_wait_idle: vk::PFN_vkDeviceWaitIdle,
    submit2: Option<vk::PFN_vkQueueSubmit2>,
    bind_sparse: Option<vk::PFN_vkQueueBindSparse>,
    present: Option<vk::PFN_vkQueuePresentKHR>,
}

static VERE: OnceLock<Vere> = OnceLock::new();
static CODA: Mutex<()> = Mutex::new(());

fn turno() -> MutexGuard<'static, ()> {
    CODA.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits for the queue, then calls entry point `f`. It is only reachable once [`VERE`] is set.
fn in_coda<F>(
    scegli: impl FnOnce(&Vere) -> Option<F>,
    chiama: impl FnOnce(F) -> vk::Result,
) -> vk::Result {
    let Some(f) = VERE.get().and_then(scegli) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let _turno = turno();
    #[cfg(test)]
    let _dentro = tests::Dentro::entra();
    chiama(f)
}

unsafe extern "system" fn submit(
    q: vk::Queue,
    n: u32,
    s: *const vk::SubmitInfo<'_>,
    f: vk::Fence,
) -> vk::Result {
    // SAFETY: the caller's arguments, unchanged.
    in_coda(|v| Some(v.submit), |vera| unsafe { vera(q, n, s, f) })
}

unsafe extern "system" fn submit2(
    q: vk::Queue,
    n: u32,
    s: *const vk::SubmitInfo2<'_>,
    f: vk::Fence,
) -> vk::Result {
    // SAFETY: as above.
    in_coda(|v| v.submit2, |vera| unsafe { vera(q, n, s, f) })
}

unsafe extern "system" fn bind_sparse(
    q: vk::Queue,
    n: u32,
    s: *const vk::BindSparseInfo<'_>,
    f: vk::Fence,
) -> vk::Result {
    // SAFETY: as above.
    in_coda(|v| v.bind_sparse, |vera| unsafe { vera(q, n, s, f) })
}

unsafe extern "system" fn present(q: vk::Queue, p: *const vk::PresentInfoKHR<'_>) -> vk::Result {
    // SAFETY: as above.
    in_coda(|v| v.present, |vera| unsafe { vera(q, p) })
}

unsafe extern "system" fn wait_idle(q: vk::Queue) -> vk::Result {
    // SAFETY: as above.
    in_coda(|v| Some(v.wait_idle), |vera| unsafe { vera(q) })
}

unsafe extern "system" fn device_wait_idle(d: vk::Device) -> vk::Result {
    // SAFETY: as above.
    in_coda(|v| Some(v.device_wait_idle), |vera| unsafe { vera(d) })
}

unsafe extern "system" fn get_device_proc_addr(
    d: vk::Device,
    nome: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let vere = VERE.get()?;
    // SAFETY: the caller's arguments, unchanged.
    let vera = unsafe { (vere.get_device_proc_addr)(d, nome) }?;
    // SAFETY: Vulkan names are NUL-terminated strings.
    let nome = unsafe { CStr::from_ptr(nome) };
    let nostra: *const () = match nome.to_bytes() {
        b"vkQueueSubmit" => submit as *const (),
        b"vkQueueSubmit2" | b"vkQueueSubmit2KHR" if vere.submit2.is_some() => submit2 as *const (),
        b"vkQueueBindSparse" if vere.bind_sparse.is_some() => bind_sparse as *const (),
        b"vkQueuePresentKHR" if vere.present.is_some() => present as *const (),
        b"vkQueueWaitIdle" => wait_idle as *const (),
        b"vkDeviceWaitIdle" => device_wait_idle as *const (),
        b"vkGetDeviceProcAddr" => get_device_proc_addr as *const (),
        _ => return Some(vera),
    };
    // SAFETY: a function of the signature Vulkan gives that name.
    Some(unsafe { std::mem::transmute::<*const (), unsafe extern "system" fn()>(nostra) })
}

/// Reads the loader's entry points once.
fn leggi(entry: &ash::Entry, istanza: vk::Instance) -> Option<&'static Vere> {
    let cerca = |nome: &CStr| {
        // SAFETY: a live instance and a NUL-terminated name.
        unsafe { entry.get_instance_proc_addr(istanza, nome.as_ptr()) }
    };
    macro_rules! vera {
        ($nome:literal, $tipo:ty) => {
            // SAFETY: Vulkan gives the entry point of that name this signature.
            cerca($nome)
                .map(|f| unsafe { std::mem::transmute::<unsafe extern "system" fn(), $tipo>(f) })
        };
    }
    if VERE.get().is_none() {
        let vere = Vere {
            get_device_proc_addr: vera!(c"vkGetDeviceProcAddr", vk::PFN_vkGetDeviceProcAddr)?,
            submit: vera!(c"vkQueueSubmit", vk::PFN_vkQueueSubmit)?,
            wait_idle: vera!(c"vkQueueWaitIdle", vk::PFN_vkQueueWaitIdle)?,
            device_wait_idle: vera!(c"vkDeviceWaitIdle", vk::PFN_vkDeviceWaitIdle)?,
            submit2: vera!(c"vkQueueSubmit2", vk::PFN_vkQueueSubmit2)
                .or(vera!(c"vkQueueSubmit2KHR", vk::PFN_vkQueueSubmit2)),
            bind_sparse: vera!(c"vkQueueBindSparse", vk::PFN_vkQueueBindSparse),
            present: vera!(c"vkQueuePresentKHR", vk::PFN_vkQueuePresentKHR),
        };
        let _ = VERE.set(vere);
    }
    VERE.get()
}

/// A Vulkan-only wgpu instance whose devices never let two threads on their queue at once, however
/// they reach it. `None` when there is no Vulkan (or no device on it).
#[must_use]
pub fn istanza_ordinata() -> Option<wgpu::Instance> {
    use hal::Instance as _;
    type Vulkan = hal::api::Vulkan;
    let flags = wgpu::InstanceFlags::from_build_config().with_env();
    let opzioni = wgpu::BackendOptions::from_env_or_default();
    // SAFETY: the plain creation wgpu itself does.
    let prima = unsafe {
        hal::vulkan::Instance::init(&hal::InstanceDescriptor {
            name: "kroma",
            flags,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: opzioni,
            telemetry: None,
            display: None,
        })
    }
    .ok()?;
    let condivisa = prima.shared_instance();
    let entry = condivisa.entry().clone();
    let grezza = condivisa.raw_instance().handle();
    leggi(&entry, grezza)?;
    let carica = |nome: &CStr| -> *const std::ffi::c_void {
        if nome == c"vkGetDeviceProcAddr" {
            return get_device_proc_addr as *const std::ffi::c_void;
        }
        // SAFETY: a live instance and a NUL-terminated name.
        unsafe { entry.get_instance_proc_addr(grezza, nome.as_ptr()) }
            .map_or(std::ptr::null(), |f| f as *const std::ffi::c_void)
    };
    // SAFETY: the same live handle, with one entry point replaced.
    let ordinata = unsafe { ash::Instance::load_with(carica, grezza) };
    debug_assert!(!ordinata.handle().is_null());
    let versione = condivisa.instance_api_version();
    let estensioni = condivisa.extensions().to_vec();
    // SAFETY: handle, entry, extensions and flags all come from `prima`, which the drop callback
    // keeps alive for as long as the new instance is used.
    let seconda = unsafe {
        hal::vulkan::Instance::from_raw(
            entry,
            ordinata,
            versione,
            versione_android(),
            None,
            estensioni,
            flags,
            wgpu::MemoryBudgetThresholds::default(),
            false,
            Some(Box::new(move || drop(prima))),
        )
    }
    .ok()?;
    // SAFETY: a Vulkan instance made for this.
    Some(unsafe { wgpu::Instance::from_hal::<Vulkan>(seconda) })
}

/// The Android API level (0 elsewhere).
fn versione_android() -> u32 {
    #[cfg(target_os = "android")]
    return android_system_properties::AndroidSystemProperties::new()
        .get("ro.build.version.sdk")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    #[cfg(not(target_os = "android"))]
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    static DENTRO: AtomicU32 = AtomicU32::new(0);
    static CHIAMATE: AtomicU32 = AtomicU32::new(0);
    static SCONTRI: AtomicU32 = AtomicU32::new(0);

    pub(super) struct Dentro;
    impl Dentro {
        pub(super) fn entra() -> Self {
            CHIAMATE.fetch_add(1, SeqCst);
            if DENTRO.fetch_add(1, SeqCst) != 0 {
                SCONTRI.fetch_add(1, SeqCst);
            }
            // Long enough for another thread to walk in, were it let.
            std::thread::sleep(std::time::Duration::from_micros(200));
            Self
        }
    }
    impl Drop for Dentro {
        fn drop(&mut self) {
            DENTRO.fetch_sub(1, SeqCst);
        }
    }

    /// Skia submits to the raw queue while the develop worker submits through wgpu: never at once.
    #[test]
    fn raw_and_wgpu_submissions_take_turns() {
        let Some(istanza) = istanza_ordinata() else {
            eprintln!("no Vulkan here: skipped");
            return;
        };
        let Ok(adattatore) =
            pollster::block_on(istanza.request_adapter(&wgpu::RequestAdapterOptions::default()))
        else {
            eprintln!("no Vulkan device here: skipped");
            return;
        };
        let (device, queue) =
            pollster::block_on(adattatore.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..200 {
                    let enc = device.create_command_encoder(&Default::default());
                    queue.submit(Some(enc.finish()));
                }
            });
            s.spawn(|| {
                // What Skia does: the entry point from the instance, on the raw queue.
                // SAFETY: an empty submission on a live queue, one at a time (tested here).
                unsafe {
                    let q = queue.as_hal::<hal::api::Vulkan>().expect("vulkan");
                    let d = device.as_hal::<hal::api::Vulkan>().expect("vulkan");
                    let f = d
                        .shared_instance()
                        .raw_instance()
                        .get_device_proc_addr(d.raw_device().handle(), c"vkQueueSubmit".as_ptr())
                        .expect("vkQueueSubmit");
                    let f: vk::PFN_vkQueueSubmit = std::mem::transmute(f);
                    for _ in 0..200 {
                        let r = f(q.as_raw(), 0, std::ptr::null(), vk::Fence::null());
                        assert_eq!(r, vk::Result::SUCCESS);
                    }
                }
            });
        });
        assert!(CHIAMATE.load(SeqCst) >= 400, "both go through the lock");
        assert_eq!(SCONTRI.load(SeqCst), 0, "two threads on the queue at once");
    }
}
