//! Why Android closed the app the last time: a crash in native code leaves nothing in the app's
//! own log, but the system keeps it and gives it back at the next start (Android 11+; with the
//! place in the code from Android 12).

use std::fmt::Write as _;

/// How the app ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chiusura {
    /// When, in milliseconds since 1970: tells one from the next.
    pub quando: i64,
    /// What happened, for who has to fix it.
    pub testo: String,
}

/// The last time the app ended badly, if the last time it did. Off Android there is none.
#[must_use]
pub fn ultima() -> Option<Chiusura> {
    #[cfg(target_os = "android")]
    {
        match crate::android::con_env(crate::android::chiusura) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("kroma: cannot read how the app ended: {e:?}");
                None
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    None
}

/// Offers `testo` to the other apps, through the system's sharing sheet; `titolo` heads it.
///
/// # Errors
/// When the system refuses.
pub fn condividi_testo(testo: &str, titolo: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android::con_env(|env, ctx| crate::android::condividi_testo(env, ctx, testo, titolo))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (testo, titolo);
        Ok(())
    }
}

/// The name of an `ApplicationExitInfo` reason, for those that are not the user's doing.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn motivo(n: i32) -> Option<&'static str> {
    Some(match n {
        1 => "exited by itself",
        2 => "killed by a signal",
        3 => "killed: the phone was short of memory",
        4 => "crash (Java)",
        5 => "crash (native)",
        6 => "not responding",
        7 => "could not start",
        9 => "killed: too many resources used",
        12 => "killed: something it needed died",
        _ => return None,
    })
}

/// One field of a protobuf message.
enum Campo<'a> {
    Numero(u64),
    Pezzo(&'a [u8]),
}

/// The fields of a protobuf message, in order; stops where it makes no sense.
struct Campi<'a>(&'a [u8]);

impl<'a> Campi<'a> {
    fn numero(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let (b, resto) = self.0.split_first()?;
            self.0 = resto;
            v |= u64::from(b & 0x7f) << (7 * i).min(63);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn prendi(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
}

impl<'a> Iterator for Campi<'a> {
    type Item = (u64, Campo<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let k = self.numero()?;
        let c = match k & 7 {
            0 => Campo::Numero(self.numero()?),
            1 => Campo::Pezzo(self.prendi(8)?),
            2 => {
                let n = usize::try_from(self.numero()?).ok()?;
                Campo::Pezzo(self.prendi(n)?)
            }
            5 => Campo::Pezzo(self.prendi(4)?),
            _ => return None,
        };
        Some((k >> 3, c))
    }
}

fn testo(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// What matters of a native crash as Android keeps it (`tombstone.proto`): the signal, the
/// message, and where the thread that crashed was.
#[must_use]
pub fn leggi_tombstone(b: &[u8]) -> String {
    let mut out = String::new();
    let mut tid = 0;
    let mut fili: Vec<(u64, &[u8])> = Vec::new();
    for (n, c) in Campi(b) {
        match (n, c) {
            (6, Campo::Numero(v)) => tid = v,
            (10, Campo::Pezzo(p)) => {
                let (mut nome, mut codice, mut dove) = (String::new(), String::new(), None);
                for (n, c) in Campi(p) {
                    match (n, c) {
                        (2, Campo::Pezzo(p)) => nome = testo(p),
                        (4, Campo::Pezzo(p)) => codice = testo(p),
                        (9, Campo::Numero(v)) => dove = Some(v),
                        _ => {}
                    }
                }
                let _ = write!(out, "{nome} {codice}");
                if let Some(v) = dove {
                    let _ = write!(out, " at {v:#x}");
                }
                out.push('\n');
            }
            (14, Campo::Pezzo(p)) => {
                let _ = writeln!(out, "message: {}", testo(p));
            }
            (15, Campo::Pezzo(p)) => {
                for (n, c) in Campi(p) {
                    if let (1, Campo::Pezzo(p)) = (n, c) {
                        let _ = writeln!(out, "cause: {}", testo(p));
                    }
                }
            }
            (16, Campo::Pezzo(p)) => {
                let (mut k, mut v) = (0, &[][..]);
                for (n, c) in Campi(p) {
                    match (n, c) {
                        (1, Campo::Numero(x)) => k = x,
                        (2, Campo::Pezzo(x)) => v = x,
                        _ => {}
                    }
                }
                fili.push((k, v));
            }
            _ => {}
        }
    }
    let Some((_, filo)) = fili.into_iter().find(|f| f.0 == tid) else {
        return out;
    };
    let mut i = 0;
    for (n, c) in Campi(filo) {
        match (n, c) {
            (2, Campo::Pezzo(p)) => {
                let _ = writeln!(out, "thread: {}", testo(p));
            }
            (4, Campo::Pezzo(p)) if i < 48 => {
                let (mut pc, mut piu) = (0, 0);
                let (mut nome, mut file) = (String::new(), String::new());
                for (n, c) in Campi(p) {
                    match (n, c) {
                        (1, Campo::Numero(v)) => pc = v,
                        (4, Campo::Pezzo(p)) => nome = testo(p),
                        (5, Campo::Numero(v)) => piu = v,
                        (6, Campo::Pezzo(p)) => file = testo(p),
                        _ => {}
                    }
                }
                let file = file.rsplit('/').next().unwrap_or_default();
                let _ = write!(out, "#{i:02} {pc:#x} {file}");
                if !nome.is_empty() {
                    let _ = write!(out, " ({nome}+{piu})");
                }
                out.push('\n');
                i += 1;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numero(n: u64, mut v: u64) -> Vec<u8> {
        let mut o = vec![(n << 3) as u8];
        // Tags past 15 take two bytes.
        if n > 15 {
            o = vec![((n << 3) as u8 & 0x7f) | 0x80, (n >> 4) as u8];
        }
        while v > 0x7f {
            o.push(v as u8 | 0x80);
            v >>= 7;
        }
        o.push(v as u8);
        o
    }

    fn pezzo(n: u64, p: &[u8]) -> Vec<u8> {
        let mut o = numero(n, p.len() as u64);
        if n > 15 {
            o[0] |= 2;
        } else {
            o[0] = (n << 3 | 2) as u8;
        }
        o.extend(p);
        o
    }

    #[test]
    fn the_thread_that_crashed_is_told() {
        let punto = |pc, nome: &str| {
            [
                numero(1, pc),
                pezzo(4, nome.as_bytes()),
                numero(5, 12),
                pezzo(6, b"/data/app/x/lib/arm64/libkroma.so"),
            ]
            .concat()
        };
        let filo = |id, nome: &str, f: &str| {
            let t = [
                numero(1, id),
                pezzo(2, nome.as_bytes()),
                pezzo(4, &punto(0x1234, f)),
            ]
            .concat();
            pezzo(16, &[numero(1, id), pezzo(2, &t)].concat())
        };
        let b = [
            numero(6, 4242),
            pezzo(
                10,
                &[
                    numero(1, 11),
                    pezzo(2, b"SIGSEGV"),
                    pezzo(4, b"SEGV_MAPERR"),
                    numero(9, 0xdead),
                ]
                .concat(),
            ),
            pezzo(14, b"oh no"),
            filo(7, "main", "wait"),
            filo(4242, "kroma-rete", "kernel"),
        ]
        .concat();
        let t = leggi_tombstone(&b);
        assert_eq!(
            t,
            "SIGSEGV SEGV_MAPERR at 0xdead\nmessage: oh no\nthread: kroma-rete\n\
             #00 0x1234 libkroma.so (kernel+12)\n"
        );
        // Cut short, it says what it can.
        assert!(leggi_tombstone(&b[..40]).len() < t.len());
        assert_eq!(leggi_tombstone(b"not a protobuf at all"), "");
    }

    /// A real one, `KROMA_TOMBSTONE=file.pb`: printed.
    #[test]
    #[ignore = "needs a file"]
    fn a_real_one() {
        let f = std::env::var_os("KROMA_TOMBSTONE").expect("KROMA_TOMBSTONE");
        println!("{}", leggi_tombstone(&std::fs::read(f).expect("file")));
    }

    #[test]
    fn what_the_user_did_is_not_a_crash() {
        assert!(motivo(10).is_none() && motivo(11).is_none());
        assert_eq!(motivo(5), Some("crash (native)"));
    }
}
