//! UI language selection over Slint's bundled translations.

/// Supported UI languages: (folder under `translations/`, name in its own script).
/// English is the source language and needs no folder. Order is by number of speakers
/// (Ethnologue 2026), then Italian; see `docs/FEATURES.md`.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("zh_CN", "中文（简体）"),
    ("hi", "हिन्दी"),
    ("es", "Español"),
    ("fr", "Français"),
    ("bn", "বাংলা"),
    ("pt", "Português"),
    // The author's language, added on top of the most-spoken ones.
    ("it", "Italiano"),
];

/// Decimal separator for values shown in `LANGUAGES[index]`.
#[must_use]
pub fn decimal_separator(index: usize) -> &'static str {
    match LANGUAGES.get(index).map(|(code, _)| *code) {
        Some("es" | "fr" | "pt" | "it") => ",",
        _ => ".",
    }
}

/// The UI font for `LANGUAGES[index]`. Manrope has no Indic scripts and Slint falls back
/// only to system fonts, so Hindi and Bengali use the bundled Noto families (which also
/// cover Latin). Chinese uses the system's CJK font through Slint's fallback.
#[must_use]
pub fn ui_font(index: usize) -> &'static str {
    match LANGUAGES.get(index).map(|(code, _)| *code) {
        Some("hi") => "Noto Sans Devanagari",
        Some("bn") => "Noto Sans Bengali",
        _ => "Manrope",
    }
}

/// Maps a BCP 47 / POSIX locale (`pt-BR`, `zh_Hans_CN`, `fr_FR.UTF-8`) to an index in
/// [`LANGUAGES`], or `None` if Kroma has no translation for it.
#[must_use]
pub fn match_locale(locale: &str) -> Option<usize> {
    let lower = locale.to_ascii_lowercase().replace('-', "_");
    let lang = lower.split(['_', '.', '@']).next().unwrap_or_default();
    if lang == "zh" {
        // Only Simplified Chinese for now; Traditional regions fall back to English.
        let traditional = ["_tw", "_hk", "_mo", "_hant"]
            .iter()
            .any(|t| lower.contains(t));
        return if traditional { None } else { Some(1) };
    }
    LANGUAGES.iter().position(|(code, _)| *code == lang)
}

/// The language to start in: `KROMA_LANG` if set, else the system locale, else English.
#[must_use]
pub fn initial_language() -> usize {
    std::env::var("KROMA_LANG")
        .ok()
        .or_else(sys_locale::get_locale)
        .and_then(|l| match_locale(&l))
        .unwrap_or(0)
}

/// The language the UI is in now.
static ORA: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The code of the language the UI is in.
#[must_use]
pub fn codice() -> &'static str {
    LANGUAGES
        .get(ORA.load(std::sync::atomic::Ordering::Relaxed))
        .map_or("en", |(c, _)| c)
}

/// Switches the UI to `LANGUAGES[index]`. Must be called after the first component exists.
pub fn select(index: usize) {
    ORA.store(index, std::sync::atomic::Ordering::Relaxed);
    let code = LANGUAGES.get(index).map_or("en", |(code, _)| code);
    if let Err(e) = slint::select_bundled_translation(code) {
        avviso!("cannot select language {code}: {e:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_map_to_supported_languages() {
        assert_eq!(match_locale("pt-BR"), Some(6));
        assert_eq!(match_locale("fr_FR.UTF-8"), Some(4));
        assert_eq!(match_locale("zh-Hans-CN"), Some(1));
        assert_eq!(match_locale("zh_TW"), None);
        assert_eq!(match_locale("hi"), Some(2));
        assert_eq!(match_locale("it-IT"), Some(7));
        assert_eq!(match_locale("de_DE"), None);
    }

    #[test]
    fn decimal_separator_follows_language() {
        assert_eq!(decimal_separator(0), ".");
        assert_eq!(decimal_separator(7), ",");
        assert_eq!(decimal_separator(3), ",");
        assert_eq!(decimal_separator(1), ".");
    }

    #[test]
    fn indic_languages_use_bundled_noto() {
        assert_eq!(ui_font(2), "Noto Sans Devanagari");
        assert_eq!(ui_font(5), "Noto Sans Bengali");
        assert_eq!(ui_font(7), "Manrope");
    }
}
