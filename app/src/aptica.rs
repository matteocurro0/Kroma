//! Haptic feedback. On Android it calls `View.performHapticFeedback` on the activity's
//! window, which follows the user's system setting for touch feedback and needs no
//! permission. Elsewhere it does nothing.

use crate::ui::TipoAptico;

/// Plays one haptic effect, if enabled and supported.
pub fn vibra(kind: TipoAptico) {
    #[cfg(target_os = "android")]
    android::vibra(kind);
    #[cfg(not(target_os = "android"))]
    let _ = kind;
}

#[cfg(target_os = "android")]
#[allow(unsafe_code)] // JNI: raw VM and activity pointers handed over by android-activity.
mod android {
    use super::TipoAptico;
    use jni::JavaVM;
    use jni::objects::{JObject, JValue};
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    // android.view.HapticFeedbackConstants.
    const LONG_PRESS: i32 = 0;
    const CLOCK_TICK: i32 = 4;
    const CONTEXT_CLICK: i32 = 6;
    const CONFIRM: i32 = 16; // API 30
    const REJECT: i32 = 17; // API 30
    const TOGGLE_ON: i32 = 21; // API 34
    const TOGGLE_OFF: i32 = 22; // API 34
    const SEGMENT_TICK: i32 = 26; // API 34
    const SEGMENT_FREQUENT_TICK: i32 = 27; // API 34

    thread_local! {
        static LAST_TICK: Cell<Option<Instant>> = const { Cell::new(None) };
        static SDK: Cell<i32> = const { Cell::new(0) };
    }

    /// The constant for `kind` on this Android version.
    fn constant(kind: TipoAptico, sdk: i32) -> i32 {
        match kind {
            TipoAptico::Tacca if sdk >= 34 => SEGMENT_FREQUENT_TICK,
            TipoAptico::Scatto if sdk >= 34 => SEGMENT_TICK,
            TipoAptico::Tacca | TipoAptico::Scatto => CLOCK_TICK,
            TipoAptico::Tocco => CONTEXT_CLICK,
            TipoAptico::InterruttoreAcceso if sdk >= 34 => TOGGLE_ON,
            TipoAptico::InterruttoreSpento if sdk >= 34 => TOGGLE_OFF,
            TipoAptico::InterruttoreAcceso | TipoAptico::InterruttoreSpento => CONTEXT_CLICK,
            TipoAptico::Conferma if sdk >= 30 => CONFIRM,
            TipoAptico::Limite if sdk >= 30 => REJECT,
            TipoAptico::Conferma | TipoAptico::Limite => LONG_PRESS,
        }
    }

    pub fn vibra(kind: TipoAptico) {
        // Ticks while turning come fast: at most one every 30 ms, or they blur together.
        if matches!(kind, TipoAptico::Tacca) {
            let now = Instant::now();
            let too_soon = LAST_TICK.with(|t| {
                t.get()
                    .is_some_and(|last| now - last < Duration::from_millis(30))
            });
            if too_soon {
                return;
            }
            LAST_TICK.with(|t| t.set(Some(now)));
        }
        if let Err(e) = perform(kind) {
            eprintln!("kroma: haptic feedback failed: {e}");
        }
    }

    fn perform(kind: TipoAptico) -> Result<(), jni::errors::Error> {
        let ctx = ndk_context::android_context();
        // SAFETY: android-activity initialises ndk-context with the process's JavaVM and a
        // global reference to the activity, both valid for the life of the process.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        // SAFETY: a global reference owned by android-activity; JObject does not free it.
        let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

        let mut sdk = SDK.with(Cell::get);
        if sdk == 0 {
            sdk = env
                .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
                .i()?;
            SDK.with(|s| s.set(sdk));
        }

        let window = env
            .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let view = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let result = env.call_method(
            &view,
            "performHapticFeedback",
            "(I)Z",
            &[JValue::Int(constant(kind, sdk))],
        );
        if result.is_err() && env.exception_check()? {
            env.exception_clear()?;
        }
        result.map(|_| ())
    }
}
