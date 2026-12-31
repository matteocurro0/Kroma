//! The error log: `registro.txt` in the config folder. Every warning the app prints and every
//! crash (panic, with its backtrace) is appended there with the time, so a problem can be
//! reported after the fact. The file is rotated at 1 MB, keeping one older copy.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "registro.txt";
const VECCHIO: &str = "registro.1.txt";
const LIMITE: u64 = 1024 * 1024;

static REGISTRO: Mutex<Option<File>> = Mutex::new(None);
static PERCORSO: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Prints a warning and appends it to the error log.
#[macro_export]
macro_rules! avviso {
    ($($arg:tt)*) => {
        $crate::registro::scrivi(&format!($($arg)*))
    };
}

/// The config folder, once the log is open there.
pub fn cartella() -> Option<PathBuf> {
    let p = PERCORSO.lock().unwrap_or_else(|e| e.into_inner());
    p.as_ref().and_then(|p| Some(p.parent()?.to_path_buf()))
}

/// Opens the log in `dir` and installs the crash handler. Without a folder, warnings still go to
/// the console (or logcat on Android).
pub fn avvia(dir: Option<&Path>) {
    if let Some(dir) = dir {
        let _ = std::fs::create_dir_all(dir);
        let p = dir.join(FILE);
        if std::fs::metadata(&p).is_ok_and(|m| m.len() > LIMITE) {
            let _ = std::fs::rename(&p, dir.join(VECCHIO));
        }
        match OpenOptions::new().create(true).append(true).open(&p) {
            Ok(f) => {
                *REGISTRO.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
                *PERCORSO.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
            }
            Err(e) => eprintln!("kroma: cannot open the error log {}: {e}", p.display()),
        }
    }
    aggiungi(&format!(
        "--- Kroma {} started ({} {}) ---",
        kroma_motore::novita::questa(),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));

    let precedente = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dove = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let cosa = info
            .payload()
            .downcast_ref::<&str>()
            .map(ToString::to_string)
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        let traccia = std::backtrace::Backtrace::force_capture();
        aggiungi(&format!("CRASH: {cosa}{dove}\n{traccia}"));
        precedente(info);
    }));
}

/// Where the log is written, if it could be opened.
#[must_use]
pub fn percorso() -> Option<PathBuf> {
    PERCORSO.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Prints `msg` and appends it to the log. Used through [`avviso!`].
pub fn scrivi(msg: &str) {
    let msg = msg.strip_prefix("kroma: ").unwrap_or(msg);
    #[cfg(target_os = "android")]
    log::warn!("{msg}");
    #[cfg(not(target_os = "android"))]
    eprintln!("kroma: {msg}");
    aggiungi(msg);
}

/// Appends `msg` to the log alone, not to the console.
pub fn annota(msg: &str) {
    aggiungi(msg);
}

/// The last lines of the log, some `lungo` bytes of them.
#[cfg(target_os = "android")]
#[must_use]
pub fn coda(lungo: usize) -> String {
    let t = percorso()
        .and_then(|p| std::fs::read(p).ok())
        .unwrap_or_default();
    String::from_utf8_lossy(&t[t.len().saturating_sub(lungo)..]).into_owned()
}

fn aggiungi(msg: &str) {
    let mut g = REGISTRO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = g.as_mut() {
        let _ = writeln!(f, "{} {msg}", ora());
        let _ = f.flush();
    }
}

/// The current time in UTC as `YYYY-MM-DD hh:mm:ss`, without a date library.
fn ora() -> String {
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (a, m, g) = data_civile((s / 86_400) as i64);
    let r = s % 86_400;
    format!(
        "{a:04}-{m:02}-{g:02} {:02}:{:02}:{:02}",
        r / 3600,
        r / 60 % 60,
        r % 60
    )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn data_civile(giorni: i64) -> (i64, u32, u32) {
    let z = giorni + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let g = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let a = yoe + era * 400 + i64::from(m <= 2);
    (a, m, g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(data_civile(0), (1970, 1, 1));
        assert_eq!(data_civile(11_016), (2000, 2, 29));
        assert_eq!(data_civile(20_805), (2026, 12, 18));
    }

    #[test]
    fn crashes_and_warnings_reach_the_file() {
        let dir = std::env::temp_dir().join(format!("kroma-registro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        avvia(Some(&dir));
        scrivi("kroma: a warning");
        let _ = std::panic::catch_unwind(|| panic!("a test crash"));
        let testo = std::fs::read_to_string(dir.join(FILE)).expect("log");
        assert!(testo.contains("started"), "{testo}");
        assert!(testo.contains(" a warning\n"), "{testo}");
        assert!(testo.contains("CRASH: a test crash at"), "{testo}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
