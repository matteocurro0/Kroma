//! Compiles the Slint UI. Translations (`translations/<lang>/LC_MESSAGES/kroma.po`) are
//! compiled into the binary, so no gettext runtime is needed on any platform.

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI failed to compile");
    println!("cargo:rerun-if-changed=translations");

    // The exe icon and version info on Windows (MSVC rc.exe or MinGW windres).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=kroma.rc");
        println!("cargo:rerun-if-changed=icons/kroma.ico");
        embed_resource::compile("kroma.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("Windows resources failed to compile");
    }
}
