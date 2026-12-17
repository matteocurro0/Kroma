//! Haptic feedback for Kroma.
//!
//! On Android it uses the system `Vibrator` service, reached from the `Application`
//! context that `android-activity` registers in `ndk-context`. That works from any
//! thread and needs no window. Every JNI call runs in its own local reference frame, and
//! any Java exception is logged and cleared before returning: a pending exception would
//! make the next JNI call abort the process. After repeated failures haptics turn
//! themselves off instead of failing on every tap. Elsewhere [`vibra`] does nothing.
//!
//! Needs `android.permission.VIBRATE` in the manifest (a normal permission, granted at
//! install). From Android 13 effects are tagged as touch feedback, so the phone's own
//! "touch feedback" setting applies.

/// A haptic effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effetto {
    /// A very light tick: passing a mark on a scale.
    Tacca,
    /// A click: a round value, a tap, a switch.
    Scatto,
    /// A firm click: an action completed, such as a reset.
    Conferma,
    /// A double click: the end of a scale.
    Limite,
}

/// Plays `effetto`, if the device has a vibrator. Never panics and never leaves the
/// JNI environment in an error state.
pub fn vibra(effetto: Effetto) {
    #[cfg(target_os = "android")]
    android::vibra(effetto);
    #[cfg(not(target_os = "android"))]
    let _ = effetto;
}

/// Whether haptics are still enabled (false after repeated failures or with no vibrator).
#[must_use]
pub fn disponibile() -> bool {
    #[cfg(target_os = "android")]
    return android::disponibile();
    #[cfg(not(target_os = "android"))]
    false
}

#[cfg(target_os = "android")]
#[allow(unsafe_code)] // JNI: the raw VM and context pointers registered by android-activity.
mod android {
    use super::Effetto;
    use jni::objects::{GlobalRef, JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::Mutex;

    // android.os.VibrationEffect (API 29) and VibrationAttributes (API 33).
    const EFFECT_CLICK: i32 = 0;
    const EFFECT_DOUBLE_CLICK: i32 = 1;
    const EFFECT_TICK: i32 = 2;
    const EFFECT_HEAVY_CLICK: i32 = 5;
    const DEFAULT_AMPLITUDE: i32 = -1;
    const USAGE_TOUCH: i32 = 18;
    const MAX_FAILURES: u32 = 3;

    struct Stato {
        sdk: i32,
        vibrator: Option<GlobalRef>,
        attributi: Option<GlobalRef>,
        fallimenti: u32,
        pronto: bool,
    }

    static STATO: Mutex<Stato> = Mutex::new(Stato {
        sdk: 0,
        vibrator: None,
        attributi: None,
        fallimenti: 0,
        pronto: false,
    });

    pub fn disponibile() -> bool {
        STATO
            .lock()
            .is_ok_and(|s| s.fallimenti < MAX_FAILURES && (!s.pronto || s.vibrator.is_some()))
    }

    pub fn vibra(effetto: Effetto) {
        let Ok(mut stato) = STATO.lock() else { return };
        if stato.fallimenti >= MAX_FAILURES || (stato.pronto && stato.vibrator.is_none()) {
            return;
        }
        let ctx = ndk_context::android_context();
        if ctx.vm().is_null() || ctx.context().is_null() {
            return;
        }
        // SAFETY: android-activity registers the process's JavaVM, valid for its lifetime.
        let Ok(vm) = (unsafe { JavaVM::from_raw(ctx.vm().cast()) }) else {
            return;
        };
        // The android_main thread is already attached; any other thread stays attached
        // (detaching on every tap would be slow and racy).
        let Ok(mut env) = vm.attach_current_thread_permanently() else {
            return;
        };

        let esito = env.with_local_frame(16, |env| -> jni::errors::Result<()> {
            if !stato.pronto {
                prepara(env, ctx.context(), &mut stato)?;
            }
            if let Some(vibrator) = &stato.vibrator {
                esegui(env, vibrator, stato.attributi.as_ref(), stato.sdk, effetto)?;
            }
            Ok(())
        });

        // Never leave a Java exception pending.
        let mut eccezione = false;
        if env.exception_check().unwrap_or(true) {
            eccezione = true;
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        if esito.is_err() || eccezione {
            stato.fallimenti += 1;
            log::warn!(
                "kroma: haptic feedback failed ({}/{MAX_FAILURES}): {esito:?}",
                stato.fallimenti
            );
        } else {
            stato.fallimenti = 0;
        }
    }

    /// Looks up the SDK level, the Vibrator service and the touch attributes once.
    fn prepara(
        env: &mut JNIEnv<'_>,
        context: *mut std::ffi::c_void,
        stato: &mut Stato,
    ) -> jni::errors::Result<()> {
        stato.pronto = true;
        stato.sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        // SAFETY: a global reference to the Application owned by android-activity, never
        // freed; JObject does not delete it on drop.
        let app = unsafe { JObject::from_raw(context.cast()) };
        let nome = env.new_string("vibrator")?;
        let servizio = env
            .call_method(
                &app,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&nome)],
            )?
            .l()?;
        if servizio.is_null() {
            log::info!("kroma: no vibrator service");
            return Ok(());
        }
        if !env.call_method(&servizio, "hasVibrator", "()Z", &[])?.z()? {
            log::info!("kroma: device has no vibrator");
            return Ok(());
        }
        stato.vibrator = Some(env.new_global_ref(&servizio)?);
        if stato.sdk >= 33 {
            let attributi = env
                .call_static_method(
                    "android/os/VibrationAttributes",
                    "createForUsage",
                    "(I)Landroid/os/VibrationAttributes;",
                    &[JValue::Int(USAGE_TOUCH)],
                )?
                .l()?;
            stato.attributi = Some(env.new_global_ref(&attributi)?);
        }
        log::info!("kroma: haptics ready (API {})", stato.sdk);
        Ok(())
    }

    fn esegui(
        env: &mut JNIEnv<'_>,
        vibrator: &GlobalRef,
        attributi: Option<&GlobalRef>,
        sdk: i32,
        effetto: Effetto,
    ) -> jni::errors::Result<()> {
        let effect = if sdk >= 29 {
            let id = match effetto {
                Effetto::Tacca => EFFECT_TICK,
                Effetto::Scatto => EFFECT_CLICK,
                Effetto::Conferma => EFFECT_HEAVY_CLICK,
                Effetto::Limite => EFFECT_DOUBLE_CLICK,
            };
            env.call_static_method(
                "android/os/VibrationEffect",
                "createPredefined",
                "(I)Landroid/os/VibrationEffect;",
                &[JValue::Int(id)],
            )?
            .l()?
        } else {
            let ms: i64 = match effetto {
                Effetto::Tacca => 8,
                Effetto::Scatto => 15,
                Effetto::Conferma => 30,
                Effetto::Limite => 22,
            };
            env.call_static_method(
                "android/os/VibrationEffect",
                "createOneShot",
                "(JI)Landroid/os/VibrationEffect;",
                &[JValue::Long(ms), JValue::Int(DEFAULT_AMPLITUDE)],
            )?
            .l()?
        };
        match attributi {
            Some(a) => env.call_method(
                vibrator,
                "vibrate",
                "(Landroid/os/VibrationEffect;Landroid/os/VibrationAttributes;)V",
                &[JValue::Object(&effect), JValue::Object(a.as_obj())],
            )?,
            None => env.call_method(
                vibrator,
                "vibrate",
                "(Landroid/os/VibrationEffect;)V",
                &[JValue::Object(&effect)],
            )?,
        };
        Ok(())
    }
}
