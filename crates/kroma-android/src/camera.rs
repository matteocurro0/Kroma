//! The phone's camera, to read the code a computer shows: the system's own camera interface for
//! native code, small frames, nothing kept.
//!
//! Off Android there is none.

/// A frame, turned the way the screen is held.
pub struct Fotogramma {
    /// Width of [`Self::grigi`].
    pub w: usize,
    /// Height of [`Self::grigi`].
    pub h: usize,
    /// The light of each pixel.
    pub grigi: Vec<u8>,
    /// The same picture in colour at half the size, RGBA: what is shown.
    pub colori: Vec<u8>,
}

/// Why the camera gives nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Errore {
    /// The user has not allowed it.
    Permesso,
    /// There is none, or it did not start.
    Guasta(String),
}

/// Whether Kroma may use the camera.
#[must_use]
pub fn permessa() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::android::con_env(crate::android::puo_riprendere).unwrap_or(false)
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// Shows the system's question about the camera; the answer is seen with [`permessa`].
/// `attivita` as in [`crate::margini`].
pub fn chiedi(attivita: *mut std::ffi::c_void) {
    #[cfg(target_os = "android")]
    if !attivita.is_null() {
        let r = crate::android::con_env(|env, _| {
            // SAFETY: as in `margini`.
            let a = unsafe { jni::objects::JObject::from_raw(attivita.cast()) };
            crate::android::chiedi_camera(env, &a)
        });
        if let Err(e) = r {
            log::warn!("kroma: cannot ask for the camera: {e:?}");
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = attivita;
}

/// Gives the back camera's frames to `f` until it says `false`. Blocks: on a thread of its own.
///
/// # Errors
/// When the camera may not be used, or does not work.
pub fn riprendi(f: &mut dyn FnMut(Fotogramma) -> bool) -> Result<(), Errore> {
    #[cfg(target_os = "android")]
    {
        if !permessa() {
            return Err(Errore::Permesso);
        }
        ndk::riprendi(f).map_err(Errore::Guasta)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = f;
        Err(Errore::Guasta("no camera".into()))
    }
}

/// Where pixel (`x`, `y`) of the frame turned by `gradi` clockwise is in the one of `w × h`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn da_girato(x: usize, y: usize, (w, h): (usize, usize), gradi: i32) -> (usize, usize) {
    match gradi.rem_euclid(360) {
        90 => (y, h - 1 - x),
        180 => (w - 1 - x, h - 1 - y),
        270 => (w - 1 - y, x),
        _ => (x, y),
    }
}

/// A plane of a frame: its bytes, those from a row to the next, those from a pixel to the next.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
struct Piano<'a> {
    dati: &'a [u8],
    riga: usize,
    pixel: usize,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Piano<'_> {
    fn a(&self, x: usize, y: usize) -> u8 {
        self.dati
            .get(y * self.riga + x * self.pixel)
            .copied()
            .unwrap_or(0)
    }
}

/// The frame of `w × h` in the three planes (light, blue, red), turned by `gradi`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn componi([y, u, v]: &[Piano; 3], (w, h): (usize, usize), gradi: i32) -> Fotogramma {
    let di_lato = gradi.rem_euclid(180) == 90;
    let (gw, gh) = if di_lato { (h, w) } else { (w, h) };
    let mut grigi = Vec::with_capacity(gw * gh);
    for gy in 0..gh {
        for gx in 0..gw {
            let (a, b) = da_girato(gx, gy, (w, h), gradi);
            grigi.push(y.a(a, b));
        }
    }
    let mut colori = Vec::with_capacity(gw / 2 * (gh / 2) * 4);
    for gy in 0..gh / 2 {
        for gx in 0..gw / 2 {
            let (a, b) = da_girato(gx * 2, gy * 2, (w, h), gradi);
            let l = f32::from(y.a(a, b));
            let (cb, cr) = (
                f32::from(u.a(a / 2, b / 2)) - 128.0,
                f32::from(v.a(a / 2, b / 2)) - 128.0,
            );
            let rgb = [l + 1.402 * cr, l - 0.344 * cb - 0.714 * cr, l + 1.772 * cb];
            colori.extend(rgb.map(|c| c.clamp(0.0, 255.0) as u8));
            colori.push(255);
        }
    }
    Fotogramma {
        w: gw,
        h: gh,
        grigi,
        colori,
    }
}

#[cfg(target_os = "android")]
mod ndk {
    use super::{Fotogramma, Piano, componi};
    use ndk_sys as s;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    // `ndk-sys` links the library of the images, and not this one.
    #[link(name = "camera2ndk")]
    unsafe extern "C" {}

    /// The size asked for: enough to read a code held at arm's length.
    const MISURA: (i32, i32) = (1280, 720);

    /// Undoes what was done, last first, however the function ends.
    struct Poi<F: FnMut()>(F);

    impl<F: FnMut()> Drop for Poi<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }

    fn cam(cosa: &str, r: s::camera_status_t) -> Result<(), String> {
        if r == s::camera_status_t::ACAMERA_OK {
            Ok(())
        } else {
            Err(format!("{cosa}: camera error {}", r.0))
        }
    }

    fn media(cosa: &str, r: s::media_status_t) -> Result<(), String> {
        if r == s::media_status_t::AMEDIA_OK {
            Ok(())
        } else {
            Err(format!("{cosa}: media error {}", r.0))
        }
    }

    unsafe extern "C" fn persa(ctx: *mut c_void, _: *mut s::ACameraDevice) {
        // SAFETY: the flag outlives the device, closed before it goes.
        unsafe { &*ctx.cast::<AtomicBool>() }.store(true, Ordering::SeqCst);
    }

    unsafe extern "C" fn errore(ctx: *mut c_void, _: *mut s::ACameraDevice, _: std::ffi::c_int) {
        // SAFETY: as above.
        unsafe { &*ctx.cast::<AtomicBool>() }.store(true, Ordering::SeqCst);
    }

    unsafe extern "C" fn niente(_: *mut c_void, _: *mut s::ACameraCaptureSession) {}

    /// The back camera's name, and how it is turned in the phone.
    fn posteriore(m: *mut s::ACameraManager) -> Result<(std::ffi::CString, i32), String> {
        let mut elenco: *mut s::ACameraIdList = null_mut();
        // SAFETY: the manager is alive; the list is freed below.
        cam("list", unsafe {
            s::ACameraManager_getCameraIdList(m, &raw mut elenco)
        })?;
        let _via = Poi(|| {
            // SAFETY: made above, freed once.
            unsafe { s::ACameraManager_deleteCameraIdList(elenco) }
        });
        // SAFETY: the list has this many names.
        let nomi = unsafe {
            let l = &*elenco;
            if l.numCameras <= 0 || l.cameraIds.is_null() {
                return Err("no camera".into());
            }
            std::slice::from_raw_parts(l.cameraIds, l.numCameras as usize)
        };
        let mut prima = None;
        for n in nomi {
            let mut c: *mut s::ACameraMetadata = null_mut();
            // SAFETY: the name comes from the list; the data are freed below.
            if cam("data", unsafe {
                s::ACameraManager_getCameraCharacteristics(m, *n, &raw mut c)
            })
            .is_err()
            {
                continue;
            }
            // SAFETY: an entry is plain data, filled by the call.
            let voce = |tag: s::acamera_metadata_tag| unsafe {
                let mut e: s::ACameraMetadata_const_entry = std::mem::zeroed();
                (cam(
                    "entry",
                    s::ACameraMetadata_getConstEntry(c, tag.0, &raw mut e),
                )
                .is_ok()
                    && e.count > 0)
                    .then_some(e)
            };
            // SAFETY: the facing is a byte and the orientation an int, by their definition.
            let (dietro, giro) = unsafe {
                (
                    voce(s::acamera_metadata_tag::ACAMERA_LENS_FACING).is_some_and(|e| {
                        u32::from(*e.data.u8_)
                            == s::acamera_metadata_enum_acamera_lens_facing::ACAMERA_LENS_FACING_BACK
                                .0
                    }),
                    voce(s::acamera_metadata_tag::ACAMERA_SENSOR_ORIENTATION)
                        .map_or(90, |e| *e.data.i32_),
                )
            };
            // SAFETY: the name is a C string; the data are not used after this.
            let nome = unsafe {
                s::ACameraMetadata_free(c);
                std::ffi::CStr::from_ptr(*n).to_owned()
            };
            if dietro {
                return Ok((nome, giro));
            }
            prima.get_or_insert((nome, giro));
        }
        prima.ok_or_else(|| "no camera".into())
    }

    pub fn riprendi(f: &mut dyn FnMut(Fotogramma) -> bool) -> Result<(), String> {
        let persa_ora = Box::new(AtomicBool::new(false));
        let ctx = std::ptr::from_ref(&*persa_ora).cast_mut().cast::<c_void>();
        // SAFETY: each object is made here, used while alive and freed once, in the opposite
        // order; what the callbacks point at outlives the device.
        unsafe {
            let gestore = s::ACameraManager_create();
            let _g = Poi(|| s::ACameraManager_delete(gestore));
            let (nome, giro_sensore) = posteriore(gestore)?;

            let mut lettore: *mut s::AImageReader = null_mut();
            media(
                "reader",
                s::AImageReader_new(
                    MISURA.0,
                    MISURA.1,
                    s::AIMAGE_FORMATS::AIMAGE_FORMAT_YUV_420_888.0 as i32,
                    3,
                    &raw mut lettore,
                ),
            )?;
            let _l = Poi(|| s::AImageReader_delete(lettore));
            let mut finestra: *mut s::ANativeWindow = null_mut();
            media(
                "window",
                s::AImageReader_getWindow(lettore, &raw mut finestra),
            )?;

            let mut avvisi = s::ACameraDevice_StateCallbacks {
                context: ctx,
                onDisconnected: Some(persa),
                onError: Some(errore),
            };
            let mut camera: *mut s::ACameraDevice = null_mut();
            cam(
                "open",
                s::ACameraManager_openCamera(
                    gestore,
                    nome.as_ptr(),
                    &raw mut avvisi,
                    &raw mut camera,
                ),
            )?;
            let _c = Poi(|| {
                s::ACameraDevice_close(camera);
            });

            let mut contenitore: *mut s::ACaptureSessionOutputContainer = null_mut();
            cam(
                "outputs",
                s::ACaptureSessionOutputContainer_create(&raw mut contenitore),
            )?;
            let _k = Poi(|| s::ACaptureSessionOutputContainer_free(contenitore));
            let mut uscita: *mut s::ACaptureSessionOutput = null_mut();
            cam(
                "output",
                s::ACaptureSessionOutput_create(finestra, &raw mut uscita),
            )?;
            let _u = Poi(|| s::ACaptureSessionOutput_free(uscita));
            cam(
                "add",
                s::ACaptureSessionOutputContainer_add(contenitore, uscita),
            )?;
            let mut bersaglio: *mut s::ACameraOutputTarget = null_mut();
            cam(
                "target",
                s::ACameraOutputTarget_create(finestra, &raw mut bersaglio),
            )?;
            let _b = Poi(|| s::ACameraOutputTarget_free(bersaglio));
            let mut richiesta: *mut s::ACaptureRequest = null_mut();
            cam(
                "request",
                s::ACameraDevice_createCaptureRequest(
                    camera,
                    s::ACameraDevice_request_template::TEMPLATE_PREVIEW,
                    &raw mut richiesta,
                ),
            )?;
            let _r = Poi(|| s::ACaptureRequest_free(richiesta));
            cam(
                "request target",
                s::ACaptureRequest_addTarget(richiesta, bersaglio),
            )?;
            // It focuses by itself; a camera of fixed focus does not mind.
            let fuoco =
                s::acamera_metadata_enum_acamera_control_af_mode::ACAMERA_CONTROL_AF_MODE_CONTINUOUS_PICTURE
                    .0 as u8;
            let _ = s::ACaptureRequest_setEntry_u8(
                richiesta,
                s::acamera_metadata_tag::ACAMERA_CONTROL_AF_MODE.0,
                1,
                &raw const fuoco,
            );

            let stati = s::ACameraCaptureSession_stateCallbacks {
                context: null_mut(),
                onClosed: Some(niente),
                onReady: Some(niente),
                onActive: Some(niente),
            };
            let mut sessione: *mut s::ACameraCaptureSession = null_mut();
            cam(
                "session",
                s::ACameraDevice_createCaptureSession(
                    camera,
                    contenitore,
                    &raw const stati,
                    &raw mut sessione,
                ),
            )?;
            let _s = Poi(|| s::ACameraCaptureSession_close(sessione));
            let mut ripetute = [richiesta];
            cam(
                "start",
                s::ACameraCaptureSession_setRepeatingRequest(
                    sessione,
                    null_mut(),
                    1,
                    ripetute.as_mut_ptr(),
                    null_mut(),
                ),
            )?;

            let mut ultima = Instant::now();
            loop {
                if persa_ora.load(Ordering::SeqCst) {
                    return Err("the camera was taken away".into());
                }
                let mut img: *mut s::AImage = null_mut();
                let c_e = s::AImageReader_acquireLatestImage(lettore, &raw mut img)
                    == s::media_status_t::AMEDIA_OK
                    && !img.is_null();
                if !c_e {
                    if ultima.elapsed() > Duration::from_secs(6) {
                        return Err("no frames".into());
                    }
                    std::thread::sleep(Duration::from_millis(12));
                    continue;
                }
                ultima = Instant::now();
                let giro = crate::android::con_env(crate::android::giro_schermo).unwrap_or(0);
                let foto = leggi(img, giro_sensore - giro);
                s::AImage_delete(img);
                if let Some(foto) = foto
                    && !f(foto)
                {
                    return Ok(());
                }
            }
        }
    }

    /// The picture in `img`, turned by `gradi`.
    ///
    /// # Safety
    /// `img` must be alive.
    unsafe fn leggi(img: *mut s::AImage, gradi: i32) -> Option<Fotogramma> {
        // SAFETY: the planes live as long as the picture, and each says how long it is.
        unsafe {
            let (mut w, mut h) = (0, 0);
            media("w", s::AImage_getWidth(img, &raw mut w)).ok()?;
            media("h", s::AImage_getHeight(img, &raw mut h)).ok()?;
            let piano = |i| {
                let (mut riga, mut pixel, mut n) = (0, 0, 0);
                let mut p: *mut u8 = null_mut();
                media("row", s::AImage_getPlaneRowStride(img, i, &raw mut riga)).ok()?;
                media(
                    "step",
                    s::AImage_getPlanePixelStride(img, i, &raw mut pixel),
                )
                .ok()?;
                media(
                    "data",
                    s::AImage_getPlaneData(img, i, &raw mut p, &raw mut n),
                )
                .ok()?;
                if p.is_null() || n <= 0 {
                    return None;
                }
                Some(Piano {
                    dati: std::slice::from_raw_parts(p, n as usize),
                    riga: riga.max(0) as usize,
                    pixel: pixel.max(1) as usize,
                })
            };
            Some(componi(
                &[piano(0)?, piano(1)?, piano(2)?],
                (w.max(0) as usize, h.max(0) as usize),
                gradi,
            ))
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn a_frame_is_turned_as_the_screen() {
        // 4 × 2, with a stride: the top left corner is the brightest.
        let y = [200, 10, 20, 30, 0, 40, 50, 60, 70, 0];
        let c = [128; 4];
        let piani = [
            Piano {
                dati: &y,
                riga: 5,
                pixel: 1,
            },
            Piano {
                dati: &c,
                riga: 2,
                pixel: 1,
            },
            Piano {
                dati: &c,
                riga: 2,
                pixel: 1,
            },
        ];
        let f = componi(&piani, (4, 2), 0);
        assert_eq!((f.w, f.h), (4, 2));
        assert_eq!(f.grigi, [200, 10, 20, 30, 40, 50, 60, 70]);
        assert_eq!(f.colori[..4], [200, 200, 200, 255]);
        // A quarter clockwise: the top left goes to the top right.
        let f = componi(&piani, (4, 2), 90);
        assert_eq!((f.w, f.h), (2, 4));
        assert_eq!(f.grigi, [40, 200, 50, 10, 60, 20, 70, 30]);
        let f = componi(&piani, (4, 2), 270);
        assert_eq!(f.grigi, [30, 70, 20, 60, 10, 50, 200, 40]);
    }
}
