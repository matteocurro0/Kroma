//! Whether a newer Kroma has been released: one question to GitHub, with nothing about the user
//! or the computer in it.

use lightcraft_fetch::http::{self, Limits, Url};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// The last release, as GitHub describes it.
const ULTIMA: &str = "https://api.github.com/repos/matteocurro0/kroma/releases/latest";

/// Where the user gets it.
pub const PAGINA: &str = "https://github.com/matteocurro0/kroma/releases/latest";

/// This Kroma's version, as people see it: stable, groups of features, single features, fixes
/// ("0.3.0.1"). Cargo has room for three numbers, so the last is written after a `+` there.
#[must_use]
pub fn questa() -> String {
    con_quattro(env!("CARGO_PKG_VERSION"))
}

fn con_quattro(v: &str) -> String {
    let (tre, fissi) = v.split_once('+').unwrap_or((v, "0"));
    format!("{tre}.{fissi}")
}

/// Asks which release is the last; `None` when there is none newer than `questa` ("0.3.0.1").
/// Waits for the answer: not for the interface's thread.
///
/// # Errors
/// When GitHub does not answer, or answers something else.
pub fn piu_nuova(questa: &str) -> Result<Option<String>, String> {
    // The variable is for tests.
    chiedi(
        &std::env::var("KROMA_NOVITA").unwrap_or_else(|_| ULTIMA.into()),
        questa,
    )
}

fn chiedi(indirizzo: &str, questa: &str) -> Result<Option<String>, String> {
    let url = Url::parse(indirizzo).map_err(|e| format!("{e:?}"))?;
    let ferma = AtomicBool::new(false);
    let limiti = Limits {
        connect: Duration::from_secs(10),
        stall: Duration::from_secs(10),
        cancel: &ferma,
        deadline: Some(Instant::now() + Duration::from_secs(30)),
    };
    let capi = [
        ("User-Agent", "Kroma".to_string()),
        ("Accept", "application/vnd.github+json".to_string()),
    ];
    let mut r = http::get(&url, &capi, &limiti).map_err(|e| format!("{e:?}"))?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    let mut testo = Vec::new();
    let mut pezzo = [0u8; 8192];
    loop {
        let n = r.read(&mut pezzo, &limiti).map_err(|e| format!("{e:?}"))?;
        if n == 0 {
            break;
        }
        testo.extend_from_slice(&pezzo[..n]);
        if testo.len() > 1 << 20 {
            return Err("answer too long".into());
        }
    }
    Ok(versione(&testo)?.filter(|v| dopo(v, questa)))
}

/// The version a release is of.
fn versione(json: &[u8]) -> Result<Option<String>, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let nome = v["tag_name"].as_str().ok_or("no tag_name")?;
    let nome = nome.strip_prefix('v').unwrap_or(nome);
    Ok(numeri(nome).map(|_| nome.to_string()))
}

/// "0.3.0.1" in numbers, and "0.2.10" of the first releases, which had three; `None` for anything
/// else (a preview, "0.3.0-beta").
fn numeri(v: &str) -> Option<[u32; 4]> {
    let n: Vec<u32> = v
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    match n[..] {
        [a, b, c] => Some([a, b, c, 0]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

/// Whether version `a` comes after `b`.
fn dopo(a: &str, b: &str) -> bool {
    matches!((numeri(a), numeri(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn versions_are_numbers() {
        assert!(dopo("0.2.10", "0.2.9") && dopo("1.0.0", "0.9.9"));
        assert!(!dopo("0.2.1", "0.2.1") && !dopo("0.2.0", "0.2.1"));
        assert!(dopo("0.3.0.1", "0.3.0.0") && dopo("0.3.0.0", "0.2.1"));
        assert!(dopo("0.3.1.0", "0.3.0.12") && !dopo("0.3.0.0", "0.3.0"));
        assert!(!dopo("0.3.0-beta", "0.2.1") && !dopo("nightly", "0.2.1"));
    }

    #[test]
    fn this_version_has_four_numbers() {
        assert_eq!(con_quattro("0.3.0"), "0.3.0.0");
        assert_eq!(con_quattro("0.3.0+12"), "0.3.0.12");
        assert!(numeri(&questa()).is_some());
    }

    #[test]
    fn a_release_newer_than_this_one_is_told() {
        let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dove = format!("http://{}/ultima", porta.local_addr().unwrap());
        let serve = std::thread::spawn(move || {
            let (mut s, _) = porta.accept().unwrap();
            let mut chiesto = [0u8; 2048];
            let n = s.read(&mut chiesto).unwrap();
            let corpo = r#"{"tag_name":"v0.9.0","name":"Kroma 0.9.0"}"#;
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}",
                corpo.len()
            )
            .unwrap();
            String::from_utf8_lossy(&chiesto[..n]).into_owned()
        });
        assert_eq!(chiedi(&dove, "0.2.1").unwrap().as_deref(), Some("0.9.0"));
        let chiesto = serve.join().unwrap();
        assert!(chiesto.starts_with("GET /ultima"), "{chiesto}");
    }
}
