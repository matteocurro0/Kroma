//! User preferences, saved as JSON in the platform's config folder and restored at start.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Everything the Settings page can change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// UI language code (a folder of `translations/`, or "en"); empty = follow the system.
    pub language: String,
    /// Background around the photo: 0 blurred halo, 1 dominant colours, 2 neutral grey.
    pub halo_mode: i32,
    /// Halo brightness, 0–1 on the display scale.
    pub halo_intensity: f32,
    /// Show the frame rate and preview size in the top bar.
    pub show_performance: bool,
    /// The vectorscope beside the histogram, and how close it is looked at.
    pub vectorscope: bool,
    pub vectorscope_zoom: bool,
    /// Turn animations into instant changes.
    pub reduce_motion: bool,
    /// Haptic feedback on Android (also subject to the system's touch feedback setting).
    pub haptics: bool,
    /// Show photos in HDR: Kroma's own HDR window (desktop), applied at the next start.
    pub hdr_display: bool,
    /// Width of the library's thumbnails, in logical pixels.
    pub thumbnail_size: f32,
    /// Write stars, labels and keywords in `.xmp` files too, for other editors.
    pub write_xmp: bool,
    /// Show a RAW and the camera's JPEG of the same shot as one photo.
    pub pair_raw_jpeg: bool,
    /// Go to the next photo after giving stars, a flag or a label in the develop view.
    pub auto_advance: bool,
    /// The strip of photos under the one open.
    pub filmstrip: bool,
    /// 0 dark, 1 light, 2 like the system.
    pub theme: i32,
    /// Menus and windows are opaque: what is behind is not seen, blurred, through them.
    pub solid_menus: bool,
    /// Shortcuts the user changed: the default keys, and the ones that do it now.
    pub shortcuts: BTreeMap<String, String>,
    /// The develop groups in the user's order; the ones not named follow in theirs.
    pub panel_order: Vec<String>,
    /// The develop groups not shown.
    pub panel_hidden: Vec<String>,
    /// Ask GitHub, at most once a day, whether there is a newer Kroma.
    pub check_updates: bool,
    /// When it was asked last, in seconds since 1970.
    pub updates_asked: u64,
    /// The newer version the user already knows of.
    pub update_seen: String,
    /// The monitor's colour profile: empty the system's, "-" none, else a file kept beside this.
    pub monitor_profile: String,
    /// What the neural networks run on: empty the fastest, `cpu`, or an accelerator.
    pub neural: String,
    /// The eraser takes only what it covers, not the whole thing under it.
    pub erase_by_hand: bool,
    /// The first steps were shown.
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: String::new(),
            halo_mode: 0,
            halo_intensity: 0.5,
            show_performance: false,
            vectorscope: false,
            vectorscope_zoom: true,
            reduce_motion: false,
            haptics: true,
            hdr_display: false,
            thumbnail_size: 190.0,
            write_xmp: false,
            pair_raw_jpeg: true,
            auto_advance: false,
            filmstrip: true,
            theme: 0,
            solid_menus: false,
            shortcuts: BTreeMap::new(),
            panel_order: Vec::new(),
            panel_hidden: Vec::new(),
            // Someone who already used Kroma is not greeted, nor asked: they find it in Settings.
            check_updates: false,
            updates_asked: 0,
            update_seen: String::new(),
            monitor_profile: String::new(),
            neural: String::new(),
            erase_by_hand: false,
            welcomed: true,
        }
    }
}

const FILE: &str = "settings.json";

impl Settings {
    /// Reads the settings from `dir`, or the defaults if there are none or they are unreadable.
    #[must_use]
    pub fn load(dir: Option<&Path>) -> Self {
        let Some(dir) = dir else {
            return Self::default();
        };
        match std::fs::read_to_string(dir.join(FILE)) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                avviso!("ignoring unreadable settings: {e}");
                Self::default()
            }),
            // The first time: greeted, with the updates to agree to.
            Err(_) => Self {
                check_updates: true,
                welcomed: false,
                ..Self::default()
            },
        }
    }

    /// Writes the settings to `dir` atomically (temporary file, then rename).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, dir.join(FILE))
    }
}

/// The desktop config folder for Kroma: `%APPDATA%\Kroma` on Windows,
/// `$XDG_CONFIG_HOME/kroma` (or `~/.config/kroma`) elsewhere. Android passes its own.
#[must_use]
pub fn desktop_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Kroma"));
    }
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("kroma"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("kroma"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_or_partial_files() {
        let dir = std::env::temp_dir().join(format!("kroma-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!Settings::load(Some(&dir)).welcomed);

        let s = Settings {
            language: "it".into(),
            halo_mode: 1,
            halo_intensity: 0.3,
            show_performance: true,
            vectorscope: true,
            vectorscope_zoom: false,
            reduce_motion: true,
            haptics: false,
            hdr_display: true,
            thumbnail_size: 250.0,
            write_xmp: true,
            pair_raw_jpeg: false,
            auto_advance: true,
            filmstrip: false,
            theme: 1,
            solid_menus: true,
            shortcuts: [("r".to_string(), "k".to_string())].into(),
            panel_order: vec!["curva".into()],
            panel_hidden: vec!["calibra".into()],
            ..Settings::default()
        };
        s.save(&dir).expect("save");
        assert_eq!(Settings::load(Some(&dir)), s);

        // A file from an older version with fewer fields still loads.
        std::fs::write(dir.join(FILE), r#"{"language":"fr"}"#).expect("write");
        let old = Settings::load(Some(&dir));
        assert_eq!(old.language, "fr");
        assert!((old.halo_intensity - 0.5).abs() < f32::EPSILON);
        assert!(old.haptics && !old.reduce_motion);
        assert!(old.welcomed && !old.check_updates);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
