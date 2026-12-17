//! Stress test for kroma-aptica on a real Android runtime (emulator or phone).

use android_activity::{AndroidApp, MainEvent, PollEvent};
use kroma_aptica::{Effetto, vibra};
use std::time::{Duration, Instant};

const EFFETTI: [Effetto; 4] = [Effetto::Tacca, Effetto::Scatto, Effetto::Conferma, Effetto::Limite];

/// The implementation shipped in the crashing build: performHapticFeedback on
/// getWindow().getDecorView() of the ndk-context object, with `?` on every call.
#[cfg(feature = "vecchio")]
#[allow(unsafe_code)]
fn vecchio() -> Result<(), jni::errors::Error> {
    use jni::objects::{JObject, JValue};
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
    let window = env.call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    let view = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
    env.call_method(&view, "performHapticFeedback", "(I)Z", &[JValue::Int(4)])?;
    Ok(())
}

fn raffica(da: &str, n: usize) {
    #[cfg(feature = "vecchio")]
    {
        for i in 0..n {
            let r = vecchio();
            if i < 3 {
                log::info!("{da}: old implementation call {i}: {r:?}");
            }
        }
        log::info!("{da}: old implementation survived {n} calls");
        return;
    }
    let t = Instant::now();
    for i in 0..n {
        vibra(EFFETTI[i % EFFETTI.len()]);
    }
    log::info!(
        "{da}: {n} calls in {:?}, haptics still available: {}",
        t.elapsed(),
        kroma_aptica::disponibile()
    );
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("kroma-prova"),
    );
    log::info!("START");
    // More than the JNI local reference table (512): a leak would abort here.
    raffica("android_main", 3000);
    let altro = std::thread::spawn(|| raffica("other thread", 1000));
    let _ = altro.join();
    raffica("android_main again", 1000);
    log::info!("DONE");

    let mut fine = false;
    while !fine {
        app.poll_events(Some(Duration::from_millis(500)), |e| {
            if let PollEvent::Main(MainEvent::Destroy) = e {
                fine = true;
            }
        });
    }
}
