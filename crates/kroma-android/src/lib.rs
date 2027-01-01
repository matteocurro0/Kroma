//! Access to the photo folders on Android.
//!
//! Kroma reads photos where they are (DCIM, Pictures, any folder) and writes each photo's
//! `.kroma` file beside it, so it needs "All files access" (Android 11+), which the user
//! grants once in the system settings Kroma opens. Android 8–10 use the older storage
//! permission instead. The system folder picker (SAF) would need Java code in the package;
//! Kroma's package is native only.
//!
//! On other platforms every function answers as if access were granted.

#![cfg_attr(target_os = "android", allow(unsafe_code))]

use std::path::PathBuf;

pub mod camera;
pub mod chiusura;

/// Whether Kroma may read and write the shared storage.
#[must_use]
pub fn ha_accesso() -> bool {
    #[cfg(target_os = "android")]
    {
        android::con_env(android::ha_accesso).unwrap_or(false)
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

/// Opens the system page where the user grants access (Android 11+), or asks for the storage
/// permission (older versions). The answer is read later with [`ha_accesso`].
pub fn chiedi_accesso() {
    #[cfg(target_os = "android")]
    {
        if let Err(e) = android::con_env(android::chiedi_accesso) {
            log::warn!("kroma: cannot ask for file access: {e:?}");
        }
    }
}

/// Offers `file` to the other apps, through the system's sharing sheet; `titolo` heads it.
/// Blocks until the system has indexed the files (up to a few seconds): call it off the UI
/// thread. Off Android it does nothing.
///
/// # Errors
/// Fails when the system refuses, or none of the files can be shared.
pub fn condividi(file: &[PathBuf], titolo: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android::con_env(|env, ctx| android::condividi(env, ctx, file, titolo))
            .map_err(|e| e.to_string())
            .and_then(|quanti| {
                if quanti == 0 {
                    Err("the system does not know these files".to_owned())
                } else {
                    Ok(())
                }
            })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (file, titolo);
        Ok(())
    }
}

/// Gives the current thread the normal priority: a new one starts with that of the thread that
/// made it, and the UI's is the highest.
pub fn priorita_normale() {
    #[cfg(target_os = "android")]
    if let Err(e) = android::con_env(|env, _| {
        env.call_static_method(
            "android/os/Process",
            "setThreadPriority",
            "(I)V",
            // THREAD_PRIORITY_DEFAULT
            &[jni::objects::JValue::Int(0)],
        )
        .map(|_| ())
    }) {
        log::warn!("kroma: cannot change a thread's priority: {e:?}");
    }
}

/// The name of the chip, as `SM8650`; empty where Android does not tell it (before 12).
#[must_use]
pub fn chip() -> String {
    #[cfg(target_os = "android")]
    {
        android::con_env(|env, _| android::chip(env)).unwrap_or_default()
    }
    #[cfg(not(target_os = "android"))]
    String::new()
}

/// Opens a web page in the user's browser.
///
/// # Errors
/// When nothing on the phone opens it.
pub fn apri_pagina(url: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android::con_env(|env, ctx| android::apri_pagina(env, ctx, url)).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = url;
        Ok(())
    }
}

/// Whether the system bars' symbols are drawn dark, for a light window under them (Android 11+;
/// before, they stay light). `attivita` as in [`margini`].
///
/// # Errors
/// When Android refuses.
pub fn barre(attivita: *mut std::ffi::c_void, scure: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        if attivita.is_null() {
            return Ok(());
        }
        android::con_env(|env, _| {
            // SAFETY: as in `margini`.
            let a = unsafe { jni::objects::JObject::from_raw(attivita.cast()) };
            android::barre(env, &a, scure)
        })
        .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (attivita, scure);
        Ok(())
    }
}

/// The root of the shared storage (`/storage/emulated/0`), where the folder picker starts.
#[must_use]
pub fn radice() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        android::con_env(|env, _| android::radice(env))
            .unwrap_or_else(|_| PathBuf::from("/storage/emulated/0"))
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }
}

/// The window's edges covered by the system bars, the camera cutout and the on-screen keyboard,
/// in physical pixels: `[top, bottom, left, right]`. `None` off Android or before the window is
/// laid out. Used by the HDR window, which has no Slint backend to tell it. `attivita` is the
/// activity's `jobject` (`AndroidApp::activity_as_ptr`): the context `ndk-context` holds is the
/// application, which has no window.
#[must_use]
pub fn margini(attivita: *mut std::ffi::c_void) -> Option<[i32; 4]> {
    #[cfg(target_os = "android")]
    {
        if attivita.is_null() {
            return None;
        }
        android::con_env(|env, _| {
            // SAFETY: the activity reference stays valid while the activity lives, and the
            // caller runs on the activity's own event loop.
            let a = unsafe { jni::objects::JObject::from_raw(attivita.cast()) };
            android::margini(env, &a)
        })
        .ok()
        .flatten()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = attivita;
        None
    }
}

/// Whether the screen can show HDR; `None` off Android or when it cannot be told.
#[must_use]
pub fn schermo_hdr() -> Option<bool> {
    #[cfg(target_os = "android")]
    {
        android::con_env(android::schermo_hdr).ok()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// Asks for the screen's fastest refresh rate at its present size (Android 11+): left to
/// themselves many phones show an app at 60 frames a second on a 90, 120 or 144 Hz screen.
/// `attivita` as in [`margini`]; `finestra` is the activity's `ANativeWindow`, alive during the
/// call. Returns the rate asked for.
#[must_use]
pub fn fluidita(attivita: *mut std::ffi::c_void, finestra: *mut std::ffi::c_void) -> Option<f32> {
    #[cfg(target_os = "android")]
    {
        if attivita.is_null() || finestra.is_null() {
            return None;
        }
        let hz = android::con_env(|env, _| {
            // SAFETY: as in `margini`.
            let a = unsafe { jni::objects::JObject::from_raw(attivita.cast()) };
            android::frequenza(env, &a)
        })
        .ok()?;
        android::chiedi_frequenza(finestra, hz).then_some(hz)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (attivita, finestra);
        None
    }
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::path::PathBuf;

    /// Runs `f` with an attached JNI environment and the application context; a pending Java
    /// exception is always described and cleared.
    pub fn con_env<R>(
        f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>,
    ) -> jni::errors::Result<R> {
        let ctx = ndk_context::android_context();
        if ctx.vm().is_null() || ctx.context().is_null() {
            return Err(jni::errors::Error::NullPtr("android context"));
        }
        // SAFETY: android-activity registers the process's JavaVM, valid for its lifetime.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
        let mut env = vm.attach_current_thread_permanently()?;
        // SAFETY: the application context is a global reference kept by android-activity.
        let contesto = unsafe { JObject::from_raw(ctx.context().cast()) };
        let esito = env.with_local_frame(16, |env| f(env, &contesto));
        if env.exception_check().unwrap_or(true) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            return Err(jni::errors::Error::JavaException);
        }
        esito
    }

    /// What the system's configuration says of the screen.
    pub fn schermo_hdr(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<bool> {
        let risorse = env
            .call_method(
                ctx,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?
            .l()?;
        let c = env
            .call_method(
                &risorse,
                "getConfiguration",
                "()Landroid/content/res/Configuration;",
                &[],
            )?
            .l()?;
        env.call_method(&c, "isScreenHdr", "()Z", &[])?.z()
    }

    /// The fastest refresh rate the activity's display has at the size it is using.
    pub fn frequenza(env: &mut JNIEnv, attivita: &JObject) -> jni::errors::Result<f32> {
        let gestore = env
            .call_method(
                attivita,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )?
            .l()?;
        let schermo = env
            .call_method(
                &gestore,
                "getDefaultDisplay",
                "()Landroid/view/Display;",
                &[],
            )?
            .l()?;
        let ora = env
            .call_method(&schermo, "getMode", "()Landroid/view/Display$Mode;", &[])?
            .l()?;
        let misura = |env: &mut JNIEnv, m: &JObject| -> jni::errors::Result<(i32, i32, f32)> {
            Ok((
                env.call_method(m, "getPhysicalWidth", "()I", &[])?.i()?,
                env.call_method(m, "getPhysicalHeight", "()I", &[])?.i()?,
                env.call_method(m, "getRefreshRate", "()F", &[])?.f()?,
            ))
        };
        let (w, h, mut hz) = misura(env, &ora)?;
        let modi: jni::objects::JObjectArray = env
            .call_method(
                &schermo,
                "getSupportedModes",
                "()[Landroid/view/Display$Mode;",
                &[],
            )?
            .l()?
            .into();
        for i in 0..env.get_array_length(&modi)? {
            let m = env.get_object_array_element(&modi, i)?;
            let (mw, mh, mhz) = misura(env, &m)?;
            env.delete_local_ref(m)?;
            if (mw, mh) == (w, h) {
                hz = hz.max(mhz);
            }
        }
        Ok(hz)
    }

    /// `ANativeWindow_setFrameRate`, looked up because Android 8 to 10 do not have it.
    pub fn chiedi_frequenza(finestra: *mut std::ffi::c_void, hz: f32) -> bool {
        use std::ffi::{c_char, c_void};
        type Imposta = unsafe extern "C" fn(*mut c_void, f32, i8) -> i32;
        unsafe extern "C" {
            fn dlsym(libreria: *mut c_void, nome: *const c_char) -> *mut c_void;
        }
        // SAFETY: a null library is RTLD_DEFAULT on 64-bit Android (libandroid is linked by the
        // activity), and the name ends with a zero.
        let f = unsafe { dlsym(std::ptr::null_mut(), c"ANativeWindow_setFrameRate".as_ptr()) };
        if f.is_null() {
            return false;
        }
        // SAFETY: the function's signature in <android/native_window.h>; the caller keeps the
        // window alive. 0 is ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT.
        unsafe {
            let f = std::mem::transmute::<*mut c_void, Imposta>(f);
            f(finestra, hz, 0) == 0
        }
    }

    fn sdk(env: &mut JNIEnv) -> jni::errors::Result<i32> {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()
    }

    pub fn chip(env: &mut JNIEnv) -> jni::errors::Result<String> {
        if sdk(env)? < 31 {
            return Ok(String::new());
        }
        let v = env
            .get_static_field("android/os/Build", "SOC_MODEL", "Ljava/lang/String;")?
            .l()?;
        Ok(String::from(env.get_string(&v.into())?))
    }

    pub fn ha_accesso(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<bool> {
        if sdk(env)? >= 30 {
            return env
                .call_static_method(
                    "android/os/Environment",
                    "isExternalStorageManager",
                    "()Z",
                    &[],
                )?
                .z();
        }
        let permesso = env.new_string("android.permission.WRITE_EXTERNAL_STORAGE")?;
        let r = env
            .call_method(
                ctx,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&permesso)],
            )?
            .i()?;
        Ok(r == 0)
    }

    /// Whether Kroma may use the camera.
    pub fn puo_riprendere(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<bool> {
        let permesso = env.new_string("android.permission.CAMERA")?;
        let r = env
            .call_method(
                ctx,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&permesso)],
            )?
            .i()?;
        Ok(r == 0)
    }

    /// Shows the system's question about the camera, over the activity.
    pub fn chiedi_camera(env: &mut JNIEnv, attivita: &JObject) -> jni::errors::Result<()> {
        let permesso = env.new_string("android.permission.CAMERA")?;
        let tutti = env.new_object_array(1, "java/lang/String", &permesso)?;
        env.call_method(
            attivita,
            "requestPermissions",
            "([Ljava/lang/String;I)V",
            &[JValue::Object(&tutti), JValue::Int(1)],
        )?;
        Ok(())
    }

    /// How far the screen is turned from the way the phone is made, in degrees.
    pub fn giro_schermo(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<i32> {
        let nome = env.new_string("window")?;
        let gestore = env
            .call_method(
                ctx,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&nome)],
            )?
            .l()?;
        let schermo = env
            .call_method(
                &gestore,
                "getDefaultDisplay",
                "()Landroid/view/Display;",
                &[],
            )?
            .l()?;
        Ok(env.call_method(&schermo, "getRotation", "()I", &[])?.i()? * 90)
    }

    pub fn chiedi_accesso(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<()> {
        // FLAG_ACTIVITY_NEW_TASK: started from the application context.
        const NUOVO_COMPITO: i32 = 0x1000_0000;
        if sdk(env)? >= 30 {
            let pacchetto = env
                .call_method(ctx, "getPackageName", "()Ljava/lang/String;", &[])?
                .l()?;
            let pacchetto = String::from(env.get_string(&pacchetto.into())?);
            let uri_testo = env.new_string(format!("package:{pacchetto}"))?;
            let uri = env
                .call_static_method(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(&uri_testo)],
                )?
                .l()?;
            let azione =
                env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
            let intento = env.new_object(
                "android/content/Intent",
                "(Ljava/lang/String;Landroid/net/Uri;)V",
                &[JValue::Object(&azione), JValue::Object(&uri)],
            )?;
            env.call_method(
                &intento,
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[JValue::Int(NUOVO_COMPITO)],
            )?;
            env.call_method(
                ctx,
                "startActivity",
                "(Landroid/content/Intent;)V",
                &[JValue::Object(&intento)],
            )?;
            return Ok(());
        }
        // Android 8–10: the app's settings page, where the storage permission is switched on
        // (asking in a dialog needs the activity's result, which a native activity cannot get).
        let pacchetto = env
            .call_method(ctx, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        let pacchetto = String::from(env.get_string(&pacchetto.into())?);
        let uri_testo = env.new_string(format!("package:{pacchetto}"))?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&uri_testo)],
            )?
            .l()?;
        let azione = env.new_string("android.settings.APPLICATION_DETAILS_SETTINGS")?;
        let intento = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&azione), JValue::Object(&uri)],
        )?;
        env.call_method(
            &intento,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(NUOVO_COMPITO)],
        )?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intento)],
        )?;
        Ok(())
    }

    pub fn apri_pagina(env: &mut JNIEnv, ctx: &JObject, url: &str) -> jni::errors::Result<()> {
        // FLAG_ACTIVITY_NEW_TASK: started from the application context.
        const NUOVO_COMPITO: i32 = 0x1000_0000;
        let testo = env.new_string(url)?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&testo)],
            )?
            .l()?;
        let azione = env.new_string("android.intent.action.VIEW")?;
        let intento = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&azione), JValue::Object(&uri)],
        )?;
        env.call_method(
            &intento,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(NUOVO_COMPITO)],
        )?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intento)],
        )?;
        Ok(())
    }

    /// How the app ended the last time, when it was not the user closing it.
    pub fn chiusura(
        env: &mut JNIEnv,
        ctx: &JObject,
    ) -> jni::errors::Result<Option<crate::chiusura::Chiusura>> {
        use std::fmt::Write as _;
        // `ApplicationExitInfo` came with Android 11.
        let api = sdk(env)?;
        if api < 30 {
            return Ok(None);
        }
        let nome = env.new_string("activity")?;
        let gestore = env
            .call_method(
                ctx,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&nome)],
            )?
            .l()?;
        let elenco = env
            .call_method(
                &gestore,
                "getHistoricalProcessExitReasons",
                "(Ljava/lang/String;II)Ljava/util/List;",
                &[
                    JValue::Object(&JObject::null()),
                    JValue::Int(0),
                    JValue::Int(1),
                ],
            )?
            .l()?;
        if env.call_method(&elenco, "size", "()I", &[])?.i()? == 0 {
            return Ok(None);
        }
        let info = env
            .call_method(&elenco, "get", "(I)Ljava/lang/Object;", &[JValue::Int(0)])?
            .l()?;
        let numero = env.call_method(&info, "getReason", "()I", &[])?.i()?;
        let stato = env.call_method(&info, "getStatus", "()I", &[])?.i()?;
        let Some(motivo) = crate::chiusura::motivo(numero) else {
            return Ok(None);
        };
        // Leaving by itself with nothing wrong is how the app closes.
        if numero == 1 && stato == 0 {
            return Ok(None);
        }
        let quando = env.call_method(&info, "getTimestamp", "()J", &[])?.j()?;
        let rss = env.call_method(&info, "getRss", "()J", &[])?.j()?;
        let mut testo = format!("{motivo}, status {stato}, {} MB in use\n", rss / 1024);
        let d = env
            .call_method(&info, "getDescription", "()Ljava/lang/String;", &[])?
            .l()?;
        if !d.is_null() {
            let d = String::from(env.get_string(&d.into())?);
            let _ = writeln!(testo, "{d}");
        }
        for c in ["MANUFACTURER", "MODEL"] {
            let v = env
                .get_static_field("android/os/Build", c, "Ljava/lang/String;")?
                .l()?;
            let v = String::from(env.get_string(&v.into())?);
            let _ = write!(testo, "{v} ");
        }
        let _ = writeln!(testo, "(API {api})");
        // Text for an app that does not respond, a protobuf for a native crash (Android 12+).
        let flusso = env
            .call_method(&info, "getTraceInputStream", "()Ljava/io/InputStream;", &[])?
            .l()?;
        if !flusso.is_null() {
            let mut tutto = Vec::new();
            let pezzo = env.new_byte_array(64 * 1024)?;
            while tutto.len() < 8 << 20 {
                let n = env
                    .call_method(&flusso, "read", "([B)I", &[JValue::Object(&pezzo)])?
                    .i()?;
                let Ok(n) = usize::try_from(n) else { break };
                let mut b = env.convert_byte_array(&pezzo)?;
                b.truncate(n);
                tutto.append(&mut b);
            }
            env.call_method(&flusso, "close", "()V", &[])?;
            if numero == 5 {
                testo += &crate::chiusura::leggi_tombstone(&tutto);
            } else {
                testo.extend(String::from_utf8_lossy(&tutto).chars().take(6000));
            }
        }
        Ok(Some(crate::chiusura::Chiusura { quando, testo }))
    }

    pub fn condividi_testo(
        env: &mut JNIEnv,
        ctx: &JObject,
        testo: &str,
        titolo: &str,
    ) -> jni::errors::Result<()> {
        // FLAG_ACTIVITY_NEW_TASK: started from the application context.
        const NUOVO_COMPITO: i32 = 0x1000_0000;
        let azione = env.new_string("android.intent.action.SEND")?;
        let intento = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&azione)],
        )?;
        let tipo = env.new_string("text/plain")?;
        env.call_method(
            &intento,
            "setType",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&tipo)],
        )?;
        let chiave = env.new_string("android.intent.extra.TEXT")?;
        let testo = env.new_string(testo)?;
        env.call_method(
            &intento,
            "putExtra",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&chiave), JValue::Object(&testo)],
        )?;
        let titolo = env.new_string(titolo)?;
        let scelta = env
            .call_static_method(
                "android/content/Intent",
                "createChooser",
                "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                &[JValue::Object(&intento), JValue::Object(&titolo)],
            )?
            .l()?;
        env.call_method(
            &scelta,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(NUOVO_COMPITO)],
        )?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&scelta)],
        )?;
        Ok(())
    }

    pub fn barre(env: &mut JNIEnv, ctx: &JObject, scure: bool) -> jni::errors::Result<()> {
        // `APPEARANCE_LIGHT_STATUS_BARS | APPEARANCE_LIGHT_NAVIGATION_BARS`.
        const CHIARE: i32 = 8 | 16;
        if sdk(env)? < 30 {
            return Ok(());
        }
        let finestra = env
            .call_method(ctx, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let c = env
            .call_method(
                &finestra,
                "getInsetsController",
                "()Landroid/view/WindowInsetsController;",
                &[],
            )?
            .l()?;
        if c.is_null() {
            return Ok(());
        }
        env.call_method(
            &c,
            "setSystemBarsAppearance",
            "(II)V",
            &[
                JValue::Int(if scure { CHIARE } else { 0 }),
                JValue::Int(CHIARE),
            ],
        )?;
        Ok(())
    }

    pub fn margini(env: &mut JNIEnv, ctx: &JObject) -> jni::errors::Result<Option<[i32; 4]>> {
        let finestra = env
            .call_method(ctx, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let vista = env
            .call_method(&finestra, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let insets = env
            .call_method(
                &vista,
                "getRootWindowInsets",
                "()Landroid/view/WindowInsets;",
                &[],
            )?
            .l()?;
        if insets.is_null() {
            return Ok(None);
        }
        if sdk(env)? >= 30 {
            let tipo = |env: &mut JNIEnv, nome: &str| -> jni::errors::Result<i32> {
                env.call_static_method("android/view/WindowInsets$Type", nome, "()I", &[])?
                    .i()
            };
            let tipi = tipo(env, "systemBars")? | tipo(env, "displayCutout")? | tipo(env, "ime")?;
            let r = env
                .call_method(
                    &insets,
                    "getInsets",
                    "(I)Landroid/graphics/Insets;",
                    &[JValue::Int(tipi)],
                )?
                .l()?;
            let mut campo = |n: &str| env.get_field(&r, n, "I").and_then(|v| v.i());
            return Ok(Some([
                campo("top")?,
                campo("bottom")?,
                campo("left")?,
                campo("right")?,
            ]));
        }
        let mut lato = |n: &str| env.call_method(&insets, n, "()I", &[]).and_then(|v| v.i());
        Ok(Some([
            lato("getSystemWindowInsetTop")?,
            lato("getSystemWindowInsetBottom")?,
            lato("getSystemWindowInsetLeft")?,
            lato("getSystemWindowInsetRight")?,
        ]))
    }

    pub fn radice(env: &mut JNIEnv) -> jni::errors::Result<PathBuf> {
        let dir = env
            .call_static_method(
                "android/os/Environment",
                "getExternalStorageDirectory",
                "()Ljava/io/File;",
                &[],
            )?
            .l()?;
        let p = env
            .call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?
            .l()?;
        Ok(PathBuf::from(String::from(env.get_string(&p.into())?)))
    }

    /// Has the system index `file`, so that they have an address other apps can open.
    fn indicizza(env: &mut JNIEnv, ctx: &JObject, file: &[PathBuf]) -> jni::errors::Result<()> {
        let stringa = env.find_class("java/lang/String")?;
        let n = i32::try_from(file.len()).unwrap_or(i32::MAX);
        let percorsi = env.new_object_array(n, stringa, JObject::null())?;
        for (i, p) in (0..n).zip(file) {
            let t = env.new_string(p.to_string_lossy())?;
            let t = env.auto_local(t);
            env.set_object_array_element(&percorsi, i, &t)?;
        }
        let nulla = JObject::null();
        env.call_static_method(
            "android/media/MediaScannerConnection",
            "scanFile",
            "(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;\
             Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V",
            &[
                JValue::Object(ctx),
                JValue::Object(&percorsi),
                JValue::Object(&nulla),
                JValue::Object(&nulla),
            ],
        )?;
        Ok(())
    }

    /// The `content://` address of an indexed picture; `None` when it is not indexed (yet).
    fn indirizzo<'a>(
        env: &mut JNIEnv<'a>,
        archivio: &JObject,
        file: &std::path::Path,
    ) -> jni::errors::Result<Option<JObject<'a>>> {
        let immagini = env
            .get_static_field(
                "android/provider/MediaStore$Images$Media",
                "EXTERNAL_CONTENT_URI",
                "Landroid/net/Uri;",
            )?
            .l()?;
        let stringa = env.find_class("java/lang/String")?;
        let id = env.new_string("_id")?;
        let colonne = env.new_object_array(1, &stringa, &id)?;
        let dove = env.new_string("_data=?")?;
        let percorso = env.new_string(file.to_string_lossy())?;
        let argomenti = env.new_object_array(1, &stringa, &percorso)?;
        let nulla = JObject::null();
        let righe = env
            .call_method(
                archivio,
                "query",
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;\
                 Ljava/lang/String;)Landroid/database/Cursor;",
                &[
                    JValue::Object(&immagini),
                    JValue::Object(&colonne),
                    JValue::Object(&dove),
                    JValue::Object(&argomenti),
                    JValue::Object(&nulla),
                ],
            )?
            .l()?;
        if righe.is_null() {
            return Ok(None);
        }
        let n = if env.call_method(&righe, "moveToFirst", "()Z", &[])?.z()? {
            Some(
                env.call_method(&righe, "getLong", "(I)J", &[JValue::Int(0)])?
                    .j()?,
            )
        } else {
            None
        };
        env.call_method(&righe, "close", "()V", &[])?;
        let Some(n) = n else { return Ok(None) };
        let uri = env
            .call_static_method(
                "android/content/ContentUris",
                "withAppendedId",
                "(Landroid/net/Uri;J)Landroid/net/Uri;",
                &[JValue::Object(&immagini), JValue::Long(n)],
            )?
            .l()?;
        Ok(Some(uri))
    }

    pub fn condividi(
        env: &mut JNIEnv,
        ctx: &JObject,
        file: &[PathBuf],
        titolo: &str,
    ) -> jni::errors::Result<usize> {
        // FLAG_GRANT_READ_URI_PERMISSION, and FLAG_ACTIVITY_NEW_TASK.
        const LETTURA: i32 = 0x1;
        const NUOVO_COMPITO: i32 = 0x1000_0000;
        indicizza(env, ctx, file)?;
        let archivio = env
            .call_method(
                ctx,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let elenco = env.new_object("java/util/ArrayList", "()V", &[])?;
        // The indexing goes on by itself: ask again until it is done.
        let fine = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut quanti = 0;
        for f in file {
            loop {
                let trovato = env.with_local_frame(16, |env| -> jni::errors::Result<bool> {
                    let Some(uri) = indirizzo(env, &archivio, f)? else {
                        return Ok(false);
                    };
                    env.call_method(
                        &elenco,
                        "add",
                        "(Ljava/lang/Object;)Z",
                        &[JValue::Object(&uri)],
                    )?;
                    Ok(true)
                })?;
                if trovato {
                    quanti += 1;
                    break;
                }
                if std::time::Instant::now() > fine {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
        if quanti == 0 {
            return Ok(0);
        }
        let azione = env.new_string(if quanti == 1 {
            "android.intent.action.SEND"
        } else {
            "android.intent.action.SEND_MULTIPLE"
        })?;
        let intento = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&azione)],
        )?;
        let tipo = env.new_string("image/*")?;
        env.call_method(
            &intento,
            "setType",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&tipo)],
        )?;
        let chiave = env.new_string("android.intent.extra.STREAM")?;
        if quanti == 1 {
            let uri = env
                .call_method(&elenco, "get", "(I)Ljava/lang/Object;", &[JValue::Int(0)])?
                .l()?;
            env.call_method(
                &intento,
                "putExtra",
                "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;",
                &[JValue::Object(&chiave), JValue::Object(&uri)],
            )?;
        } else {
            env.call_method(
                &intento,
                "putParcelableArrayListExtra",
                "(Ljava/lang/String;Ljava/util/ArrayList;)Landroid/content/Intent;",
                &[JValue::Object(&chiave), JValue::Object(&elenco)],
            )?;
        }
        let bandiere = |env: &mut JNIEnv, i: &JObject, b: i32| -> jni::errors::Result<()> {
            env.call_method(
                i,
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[JValue::Int(b)],
            )?;
            Ok(())
        };
        bandiere(env, &intento, LETTURA)?;
        let titolo = env.new_string(titolo)?;
        let scelta = env
            .call_static_method(
                "android/content/Intent",
                "createChooser",
                "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                &[JValue::Object(&intento), JValue::Object(&titolo)],
            )?
            .l()?;
        bandiere(env, &scelta, LETTURA | NUOVO_COMPITO)?;
        env.call_method(
            ctx,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&scelta)],
        )?;
        Ok(quanti)
    }
}
