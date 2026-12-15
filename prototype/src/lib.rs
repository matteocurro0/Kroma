//! Kroma prototype: answers one question before the real project starts —
//! can a wgpu compute develop pass feed a Slint UI zero-copy at 60+ fps on desktop and Android?

slint::include_modules!();

mod app;
pub mod bench;
pub mod pipeline;
pub mod scene;

pub use app::run;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(android_app: slint::android::AndroidApp) {
    slint::android::init(android_app).expect("Slint Android init failed");
    run().expect("Kroma prototype failed");
}
