//! Finding the computer on the home network: the one who looks calls out to everybody, and a
//! computer that shares its folders answers it alone. A phone hears an answer meant for it even
//! where the system keeps it from hearing calls to everybody.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// The port the calls go to, and the first a computer tries to answer on.
pub const PORTA: u16 = 47810;
const CHIAMATA: &[u8] = b"KROMA? 1";

/// A computer that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trovato {
    /// Which one ([`crate::id_di`] its key).
    pub id: String,
    /// Its name.
    pub nome: String,
    /// Where its folders are asked for.
    pub indirizzo: SocketAddr,
}

#[derive(Serialize, Deserialize)]
struct Risposta {
    id: String,
    nome: String,
    porta: u16,
}

/// The port of the calls: a test has its own (`KROMA_PORTA`).
#[must_use]
pub fn porta() -> u16 {
    std::env::var("KROMA_PORTA")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(PORTA)
}

/// The addresses this device has on the home network, the likeliest first.
#[must_use]
pub fn miei() -> Vec<IpAddr> {
    let mut v: Vec<(u8, IpAddr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && i.ip().is_ipv4() && crate::canale::di_casa(i.ip()))
        .map(|i| {
            // Containers and virtual machines have networks of their own nobody else is on.
            let finta = [
                "docker",
                "br-",
                "veth",
                "virbr",
                "vmnet",
                "vEthernet",
                "tun",
            ]
            .iter()
            .any(|n| i.name.starts_with(n));
            (u8::from(finta), i.ip())
        })
        .collect();
    // Two copies of Kroma tried on one machine, which may have no network.
    if v.is_empty() && std::env::var_os("KROMA_PORTA").is_some() {
        v.push((0, Ipv4Addr::LOCALHOST.into()));
    }
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// Answers the calls on `s` until `basta`. `chi` gives the name, or nothing to keep silent.
pub fn rispondi(
    s: &UdpSocket,
    id: &str,
    porta: u16,
    chi: &dyn Fn() -> Option<String>,
    basta: &dyn Fn() -> bool,
) {
    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    let mut b = [0; 64];
    while !basta() {
        let Ok((n, da)) = s.recv_from(&mut b) else {
            continue;
        };
        if &b[..n] != CHIAMATA || !crate::canale::di_casa(da.ip()) {
            continue;
        }
        if let Some(nome) = chi()
            && let Ok(r) = serde_json::to_vec(&Risposta {
                id: id.to_owned(),
                nome,
                porta,
            })
        {
            let _ = s.send_to(&r, da);
        }
    }
}

/// Calls out, and listens for `quanto`. `gia` ends it sooner.
#[must_use]
pub fn chiama(quanto: Duration, gia: &dyn Fn(&[Trovato]) -> bool) -> Vec<Trovato> {
    let mut trovati: Vec<Trovato> = Vec::new();
    let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        return trovati;
    };
    let _ = s.set_broadcast(true);
    let _ = s.set_read_timeout(Some(Duration::from_millis(120)));
    // Everybody, on every network this device is on: the general call leaves by one alone.
    let mut a: Vec<IpAddr> = vec![Ipv4Addr::BROADCAST.into(), Ipv4Addr::LOCALHOST.into()];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v) = &i.addr
            && let Some(b) = v.broadcast
            && !a.contains(&b.into())
        {
            a.push(b.into());
        }
    }
    let da = Instant::now();
    let mut ultima: Option<Instant> = None;
    let mut b = [0; 512];
    while da.elapsed() < quanto && !gia(&trovati) {
        if ultima.is_none_or(|u| u.elapsed() > Duration::from_millis(600)) {
            ultima = Some(Instant::now());
            for ip in &a {
                let _ = s.send_to(CHIAMATA, (*ip, porta()));
            }
        }
        let Ok((n, chi)) = s.recv_from(&mut b) else {
            continue;
        };
        let Ok(r) = serde_json::from_slice::<Risposta>(&b[..n]) else {
            continue;
        };
        if !crate::canale::di_casa(chi.ip()) || r.id.len() != 16 {
            continue;
        }
        if !trovati.iter().any(|t| t.id == r.id) {
            trovati.push(Trovato {
                id: r.id,
                nome: r
                    .nome
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(40)
                    .collect(),
                indirizzo: SocketAddr::new(chi.ip(), r.porta),
            });
        }
    }
    trovati
}
