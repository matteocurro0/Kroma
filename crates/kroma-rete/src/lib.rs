//! Kroma on more than one device.
//!
//! The computer is the main one: it has the photos. A phone (or another computer) is paired with
//! it once, by a QR code or by comparing six digits, and from then on finds it by itself on the
//! home network. What goes between them is encrypted from one to the other with the Noise
//! protocol, and only paired devices are answered.
//!
//! - [`canale`]: the encrypted line, and pairing;
//! - [`cerca`]: finding the computer on the network;
//! - [`codice`]: what the QR code says;
//! - [`protocollo`]: what is asked and answered on the line;
//! - [`casa`]: the computer's side, which answers;
//! - [`copia`]: the other side: folders kept in step, photos fetched when needed.

pub mod canale;
pub mod casa;
pub mod cerca;
pub mod codice;
pub mod copia;
pub mod protocollo;

/// The first 16 letters of a device's name on the network: its key, digested.
#[must_use]
pub fn id_di(chiave: &[u8]) -> String {
    use sha2::Digest;
    esadecimale(&sha2::Sha256::digest(chiave)[..8])
}

/// `b` in hexadecimal.
#[must_use]
pub fn esadecimale(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter().fold(String::new(), |mut t, b| {
        let _ = write!(t, "{b:02x}");
        t
    })
}

/// The bytes of a hexadecimal text of 32 of them.
#[must_use]
pub fn da_esadecimale(t: &str) -> Option<[u8; 32]> {
    let mut o = [0; 32];
    if t.len() != 64 || !t.is_ascii() {
        return None;
    }
    for (i, b) in o.iter_mut().enumerate() {
        *b = u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(o)
}
