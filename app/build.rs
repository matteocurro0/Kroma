//! Compiles the Slint UI. Translations (`translations/<lang>/LC_MESSAGES/kroma.po`) are
//! compiled into the binary, so no gettext runtime is needed on any platform.

fn main() {
    // The compiler goes deep into the interface: more than the 1 MB a Windows main thread has.
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(interfaccia)
        .expect("a thread")
        .join()
        .expect("Slint UI failed to compile");
    println!("cargo:rerun-if-changed=translations");
    risorse();
}

fn interfaccia() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI failed to compile");
}

fn risorse() {
    // The exe icon and version info on Windows (MSVC rc.exe or MinGW windres).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // As deep a stack as elsewhere: the window is built on the main thread.
        let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        println!(
            "cargo:rustc-link-arg-bins={}",
            if msvc {
                "/STACK:16777216"
            } else {
                "-Wl,--stack,16777216"
            }
        );
        println!("cargo:rerun-if-changed=kroma.rc");
        println!("cargo:rerun-if-changed=icons/kroma.ico");
        embed_resource::compile("kroma.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("Windows resources failed to compile");
    }
}
