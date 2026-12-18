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

    fn sdk(env: &mut JNIEnv) -> jni::errors::Result<i32> {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()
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
}
