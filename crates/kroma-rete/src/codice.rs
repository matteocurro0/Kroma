//! What the QR code says, and the code itself.
//!
//! Only capitals and digits, which a QR code packs best:
//! `KROMA:1:<key><secret>:<port>:<address>-<address>…:<name>`.

use std::net::{IpAddr, SocketAddr};

const INIZIO: &str = "KROMA:1:";

/// All a phone needs to pair with a computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invito {
    /// The computer's key.
    pub chiave: [u8; 32],
    /// Good for one pairing.
    pub segreto: [u8; 32],
    /// Where it may be: it can have more than one address.
    pub indirizzi: Vec<SocketAddr>,
    /// Its name.
    pub nome: String,
}

impl Invito {
    /// The code's text.
    #[must_use]
    pub fn testo(&self) -> String {
        let porta = self.indirizzi.first().map_or(0, SocketAddr::port);
        let ip: Vec<String> = self
            .indirizzi
            .iter()
            .map(|a| a.ip().to_string())
            .filter(|t| !t.contains(':'))
            .collect();
        format!(
            "{INIZIO}{}{}:{porta}:{}:{}",
            crate::esadecimale(&self.chiave).to_uppercase(),
            crate::esadecimale(&self.segreto).to_uppercase(),
            ip.join("-"),
            crate::esadecimale(self.nome.as_bytes()).to_uppercase()
        )
    }

    /// Reads a code's text; `None` when it is not one of Kroma's.
    #[must_use]
    pub fn leggi(t: &str) -> Option<Self> {
        let mut p = t.trim().strip_prefix(INIZIO)?.split(':');
        let (chiavi, porta, ip, nome) = (p.next()?, p.next()?, p.next()?, p.next()?);
        if !chiavi.is_ascii() || chiavi.len() != 128 || !nome.is_ascii() {
            return None;
        }
        let porta: u16 = porta.parse().ok()?;
        let nome: Option<Vec<u8>> = nome
            .as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
            .collect();
        Some(Self {
            chiave: crate::da_esadecimale(&chiavi[..64])?,
            segreto: crate::da_esadecimale(&chiavi[64..])?,
            indirizzi: ip
                .split('-')
                .filter_map(|i| Some(SocketAddr::new(i.parse::<IpAddr>().ok()?, porta)))
                .collect(),
            nome: String::from_utf8_lossy(&nome?).chars().take(40).collect(),
        })
    }
}

/// The QR code of `testo`: its side in squares, and which are dark, row by row.
#[must_use]
pub fn disegna(testo: &str) -> Option<(usize, Vec<bool>)> {
    let q = fast_qr::QRBuilder::new(testo)
        .ecl(fast_qr::ECL::M)
        .build()
        .ok()?;
    let v = (0..q.size)
        .flat_map(|y| q[y][..q.size].iter().map(|m| m.value()))
        .collect();
    Some((q.size, v))
}

/// Looks for one of Kroma's codes in a grey picture, one byte per pixel.
#[must_use]
pub fn trova(w: usize, h: usize, grigi: &[u8]) -> Option<Invito> {
    if grigi.len() < w * h {
        return None;
    }
    let mut p = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| grigi[y * w + x]);
    p.detect_grids()
        .into_iter()
        .filter_map(|g| g.decode().ok())
        .find_map(|(_, t)| Invito::leggi(&t))
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn a_code_is_read_back_from_a_photo_of_it() {
        let i = Invito {
            chiave: std::array::from_fn(|i| i as u8 * 5),
            segreto: std::array::from_fn(|i| 255 - i as u8),
            indirizzi: vec![
                "192.168.1.20:47810".parse().expect("a"),
                "10.0.0.2:47810".parse().expect("a"),
            ],
            nome: "Studio di Ànna".into(),
        };
        assert_eq!(Invito::leggi(&i.testo()).as_ref(), Some(&i));
        let (n, v) = disegna(&i.testo()).expect("code");
        // Seen from a phone: grey, tilted, uneven light, noise.
        let (w, h) = (640usize, 480usize);
        let (cos, sen) = (0.2f64.cos(), 0.2f64.sin());
        let lato = 300.0 / n as f64;
        let mut caso = 1u32;
        let foto: Vec<u8> = (0..w * h)
            .map(|k| {
                let (x, y) = ((k % w) as f64 - 320.0, (k / w) as f64 - 240.0);
                let (a, b) = (x * cos + y * sen + 150.0, y * cos - x * sen + 150.0);
                let (c, r) = ((a / lato).floor(), (b / lato).floor());
                let dentro = c >= 0.0 && r >= 0.0 && c < n as f64 && r < n as f64;
                let scuro = dentro && v[r as usize * n + c as usize];
                caso = caso.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let luce = 0.7 + 0.3 * (k % w) as f64 / w as f64;
                let base = if scuro { 40.0 } else { 200.0 };
                (base * luce + f64::from(caso >> 28)) as u8
            })
            .collect();
        assert_eq!(trova(w, h, &foto).as_ref(), Some(&i));
        assert!(trova(w, h, &vec![200; w * h]).is_none());
        for t in ["", "KROMA:1:", "KROMA:1:AB:1:1:1", "https://x.y"] {
            assert!(Invito::leggi(t).is_none());
        }
    }
}
