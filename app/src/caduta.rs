//! When Kroma closes by itself on a phone, the next start says so and offers the report.
//!
//! A crash inside a driver or in native code never reaches the app's own log: Android keeps it,
//! and tells at the next start.

use crate::ui::MainWindow;
use slint::ComponentHandle;
use std::path::Path;

/// Remembers the last end already told, in the config folder.
const VISTA: &str = "caduta.txt";

/// Asks how the app ended the last time, off the UI thread.
pub fn controlla(app: &MainWindow, dir: Option<&Path>) {
    // Test hook: shows the notice.
    if std::env::var_os("KROMA_CADUTA").is_some() {
        app.set_caduta(true);
    }
    let Some(f) = dir.map(|d| d.join(VISTA)) else {
        return;
    };
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let Some(c) = kroma_android::chiusura::ultima() else {
            return;
        };
        let quando = c.quando.to_string();
        if std::fs::read_to_string(&f).is_ok_and(|v| v == quando) {
            return;
        }
        avviso!("the last time it ended badly: {}", c.testo);
        if let Err(e) = std::fs::write(&f, quando) {
            avviso!("cannot write {}: {e}", f.display());
        }
        let _ = weak.upgrade_in_event_loop(|app| app.set_caduta(true));
    });
}

/// Offers the end of the log to the other apps, as text.
#[cfg(target_os = "android")]
pub fn condividi() {
    std::thread::spawn(|| {
        // An intent holds a few hundred thousand characters at most.
        let t = crate::registro::coda(60_000);
        if let Err(e) = kroma_android::chiusura::condividi_testo(&t, "Kroma") {
            avviso!("cannot share the log: {e}");
        }
    });
}
