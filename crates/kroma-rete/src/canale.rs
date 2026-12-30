//! The encrypted line between two devices, and pairing.
//!
//! Every device has its own X25519 key. Paired devices know each other's: they open a line with
//! Noise's `IK` handshake, where the caller proves who it is in its first words and a computer
//! that does not know it hangs up without a word.
//!
//! Pairing has two ways. The **QR code** carries the computer's key and a secret good once: who
//! has not seen the screen can neither answer in its place nor call in the phone's
//! (`XXpsk3`). Without a camera, both screens show **six digits** taken from the handshake: if
//! someone stands in the middle, they differ. Each side commits to its random part before seeing
//! the other's, so the digits cannot be steered either (as Bluetooth's numeric comparison).

use sha2::{Digest, Sha256};
use snow::{Builder, HandshakeState, TransportState};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

const PROLOGO: &[u8] = b"kroma 1";
/// The most a Noise message holds, without its 16 bytes of proof.
const PEZZO: usize = 65535 - 16;
/// The most a message can be: nobody makes the other fill its memory.
const MASSIMO: usize = 96 << 20;
/// Before the other device is known, words are short and quick.
const ATTESA_BREVE: Duration = Duration::from_secs(8);
/// Longer than the longest question waits (`protocollo::ATTESA`).
const ATTESA: Duration = Duration::from_secs(60);
/// The user walks from one device to the other to compare the digits.
const ATTESA_NUMERI: Duration = Duration::from_secs(120);

/// Why the line failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum Errore {
    /// The network.
    Io(std::io::Error),
    /// The other device does not know this one (any more), or is not who it should be.
    Rifiutato,
    /// The user said the digits differ, or nobody answered in time.
    Annullato,
    /// Something unexpected was said.
    Protocollo(String),
}

impl std::fmt::Display for Errore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Rifiutato => f.write_str("the other device refused"),
            Self::Annullato => f.write_str("pairing was not confirmed"),
            Self::Protocollo(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Errore {}

impl From<std::io::Error> for Errore {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<snow::Error> for Errore {
    fn from(e: snow::Error) -> Self {
        match e {
            snow::Error::Decrypt => Self::Rifiutato,
            e => Self::Protocollo(e.to_string()),
        }
    }
}

type Esito<T> = Result<T, Errore>;

/// A device's key.
#[derive(Clone)]
pub struct Chiavi {
    /// Never leaves the device.
    pub privata: [u8; 32],
    /// What the others know it by.
    pub pubblica: [u8; 32],
}

/// How a line begins, said in its first byte.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Modo {
    Noti = 1,
    Qr = 2,
    Numeri = 3,
}

impl Modo {
    fn costruttore(self) -> Esito<Builder<'static>> {
        let nome = match self {
            Self::Noti => "Noise_IK_25519_ChaChaPoly_BLAKE2s",
            Self::Qr => "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s",
            Self::Numeri => "Noise_XX_25519_ChaChaPoly_BLAKE2s",
        };
        let p = nome
            .parse()
            .map_err(|e: snow::Error| Errore::Protocollo(e.to_string()))?;
        Ok(Builder::new(p).prologue(PROLOGO)?)
    }
}

impl Chiavi {
    /// A new one.
    pub fn nuove() -> Esito<Self> {
        let k = Modo::Noti.costruttore()?.generate_keypair()?;
        let di = |v: Vec<u8>| v.try_into().map_err(|_| Errore::Protocollo("key".into()));
        Ok(Self {
            privata: di(k.private)?,
            pubblica: di(k.public)?,
        })
    }
}

/// Bytes nobody can guess.
pub fn casuali() -> Esito<[u8; 32]> {
    // The library's own source of keys.
    Ok(Sha256::digest(Chiavi::nuove()?.privata).into())
}

/// The other side of a pairing: its key, and the name it gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Altro {
    /// Its public key.
    pub chiave: [u8; 32],
    /// What it calls itself.
    pub nome: String,
}

/// What a computer decides about who calls.
pub trait Portiere {
    /// This device's name.
    fn nome(&self) -> String;
    /// Whether the device with this key was paired.
    fn conosce(&self, chiave: &[u8; 32]) -> bool;
    /// The secret of the QR code on the screen, if one is.
    fn segreto(&self) -> Option<[u8; 32]>;
    /// Whether pairing by digits is open (the devices' page is on the screen).
    fn numeri(&self) -> bool;
    /// Shows the six digits: whether the user says they are the same on the other device.
    fn confronta(&self, altro: &Altro, numeri: &str) -> bool;
    /// `altro` is paired.
    fn associa(&self, altro: &Altro);
}

fn manda_breve(s: &mut TcpStream, b: &[u8]) -> Esito<()> {
    let n = u16::try_from(b.len()).map_err(|_| Errore::Protocollo("too long".into()))?;
    let mut v = n.to_be_bytes().to_vec();
    v.extend_from_slice(b);
    s.write_all(&v)?;
    Ok(())
}

fn ricevi_breve(s: &mut TcpStream) -> Esito<Vec<u8>> {
    let mut n = [0; 2];
    s.read_exact(&mut n).map_err(chiusa)?;
    let mut b = vec![0; usize::from(u16::from_be_bytes(n))];
    s.read_exact(&mut b).map_err(chiusa)?;
    Ok(b)
}

/// During a handshake, a line cut is a refusal.
fn chiusa(e: std::io::Error) -> Errore {
    use std::io::ErrorKind::{ConnectionAborted, ConnectionReset, UnexpectedEof};
    if matches!(
        e.kind(),
        UnexpectedEof | ConnectionReset | ConnectionAborted
    ) {
        Errore::Rifiutato
    } else {
        Errore::Io(e)
    }
}

/// Writes the handshake's next message, with `dentro` in it.
fn dico(h: &mut HandshakeState, s: &mut TcpStream, dentro: &[u8]) -> Esito<()> {
    let mut b = vec![0; 1024];
    let n = h.write_message(dentro, &mut b)?;
    manda_breve(s, &b[..n])
}

fn sento(h: &mut HandshakeState, s: &mut TcpStream) -> Esito<Vec<u8>> {
    let m = ricevi_breve(s)?;
    let mut b = vec![0; m.len()];
    let n = h.read_message(&m, &mut b)?;
    b.truncate(n);
    Ok(b)
}

/// A name as it is shown: what the other device says may be anything.
fn nome_pulito(b: &[u8]) -> String {
    let t: String = String::from_utf8_lossy(b)
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let t = t.trim();
    if t.is_empty() { "?".into() } else { t.into() }
}

fn altro(h: &HandshakeState, nome: &[u8]) -> Esito<Altro> {
    let chiave = h
        .get_remote_static()
        .and_then(|k| k.try_into().ok())
        .ok_or(Errore::Rifiutato)?;
    Ok(Altro {
        chiave,
        nome: nome_pulito(nome),
    })
}

/// A line between two devices that know who the other is.
pub struct Canale {
    s: TcpStream,
    t: TransportState,
    /// The other device's key.
    pub chiave: [u8; 32],
    buf: Vec<u8>,
}

impl Canale {
    fn nuovo(s: TcpStream, h: HandshakeState, chiave: [u8; 32]) -> Esito<Self> {
        s.set_read_timeout(Some(ATTESA))?;
        s.set_write_timeout(Some(ATTESA))?;
        Ok(Self {
            s,
            t: h.into_transport_mode()?,
            chiave,
            buf: vec![0; PEZZO + 16],
        })
    }

    /// Where the other device is.
    pub fn indirizzo(&self) -> Esito<SocketAddr> {
        Ok(self.s.peer_addr()?)
    }

    /// A handle that hangs up from another thread.
    pub fn gancio(&self) -> Esito<TcpStream> {
        Ok(self.s.try_clone()?)
    }

    fn attesa(&self, quanto: Duration) -> Esito<()> {
        self.s.set_read_timeout(Some(quanto))?;
        Ok(())
    }

    /// Says a message: a short text and any bytes.
    pub fn manda(&mut self, testa: &[u8], corpo: &[u8]) -> Esito<()> {
        if testa.len() + corpo.len() > MASSIMO {
            return Err(Errore::Protocollo("message too long".into()));
        }
        let mut inizio = Vec::with_capacity(8 + testa.len());
        inizio.extend((testa.len() as u32).to_be_bytes());
        inizio.extend((corpo.len() as u32).to_be_bytes());
        inizio.extend(testa);
        // The body's beginning goes with it, so a short message is one packet.
        let insieme = corpo.len().min(PEZZO.saturating_sub(inizio.len()));
        inizio.extend(&corpo[..insieme]);
        let mut fuori = Vec::with_capacity(PEZZO + 18);
        for p in inizio.chunks(PEZZO).chain(corpo[insieme..].chunks(PEZZO)) {
            let n = self.t.write_message(p, &mut self.buf)?;
            fuori.clear();
            fuori.extend((n as u16).to_be_bytes());
            fuori.extend(&self.buf[..n]);
            self.s.write_all(&fuori)?;
        }
        Ok(())
    }

    fn pezzo(&mut self, dentro: &mut Vec<u8>) -> Esito<()> {
        let mut n = [0; 2];
        self.s.read_exact(&mut n)?;
        let n = usize::from(u16::from_be_bytes(n));
        self.s.read_exact(&mut self.buf[..n])?;
        let da = dentro.len();
        dentro.resize(da + n, 0);
        let m = self.t.read_message(&self.buf[..n], &mut dentro[da..])?;
        dentro.truncate(da + m);
        Ok(())
    }

    /// Hears a message.
    pub fn ricevi(&mut self) -> Esito<(Vec<u8>, Vec<u8>)> {
        let mut v = Vec::new();
        self.pezzo(&mut v)?;
        let n = |i: usize| {
            v.get(i..i + 4)
                .and_then(|b| b.try_into().ok())
                .map(|b| u32::from_be_bytes(b) as usize)
                .ok_or_else(|| Errore::Protocollo("short message".into()))
        };
        let (testa, corpo) = (n(0)?, n(4)?);
        let tutto = testa.saturating_add(corpo).saturating_add(8);
        if tutto > MASSIMO {
            return Err(Errore::Protocollo("message too long".into()));
        }
        while v.len() < tutto {
            let prima = v.len();
            self.pezzo(&mut v)?;
            if v.len() == prima {
                return Err(Errore::Protocollo("empty piece".into()));
            }
        }
        if v.len() != tutto {
            return Err(Errore::Protocollo("wrong length".into()));
        }
        let corpo = v.split_off(8 + testa);
        v.drain(..8);
        Ok((v, corpo))
    }
}

/// Whether `ip` is of the home network: Kroma does not go outside it.
#[must_use]
pub fn di_casa(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(i) => i.is_private() || i.is_loopback() || i.is_link_local(),
        IpAddr::V6(i) => i.is_loopback() || i.is_unique_local() || i.is_unicast_link_local(),
    }
}

fn chiama(a: SocketAddr, modo: Modo) -> Esito<TcpStream> {
    if !di_casa(a.ip()) {
        return Err(Errore::Protocollo("not on the home network".into()));
    }
    let mut s = TcpStream::connect_timeout(&a, Duration::from_secs(4))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(ATTESA_BREVE))?;
    s.set_write_timeout(Some(ATTESA_BREVE))?;
    s.write_all(&[modo as u8])?;
    Ok(s)
}

/// Opens a line with a paired device at `a`, whose key is `sua`.
pub fn collega(a: SocketAddr, mie: &Chiavi, sua: &[u8; 32]) -> Esito<Canale> {
    let mut s = chiama(a, Modo::Noti)?;
    let mut h = Modo::Noti
        .costruttore()?
        .local_private_key(&mie.privata)?
        .remote_public_key(sua)?
        .build_initiator()?;
    dico(&mut h, &mut s, &[])?;
    sento(&mut h, &mut s)?;
    Canale::nuovo(s, h, *sua)
}

/// Pairs with the computer at `a` whose QR code says its key is `sua` and its secret `segreto`.
pub fn associa_qr(
    a: SocketAddr,
    mie: &Chiavi,
    nome: &str,
    sua: &[u8; 32],
    segreto: &[u8; 32],
) -> Esito<Altro> {
    let mut s = chiama(a, Modo::Qr)?;
    let mut h = Modo::Qr
        .costruttore()?
        .local_private_key(&mie.privata)?
        .psk(3, segreto)?
        .build_initiator()?;
    dico(&mut h, &mut s, &[])?;
    let suo = sento(&mut h, &mut s)?;
    let pc = altro(&h, &suo)?;
    if pc.chiave != *sua {
        return Err(Errore::Rifiutato);
    }
    dico(&mut h, &mut s, nome.as_bytes())?;
    // It answers only when the secret was right.
    let mut c = Canale::nuovo(s, h, pc.chiave)?;
    c.attesa(ATTESA_BREVE)?;
    match c.ricevi() {
        Ok(_) => Ok(pc),
        Err(Errore::Io(e)) => Err(chiusa(e)),
        Err(e) => Err(e),
    }
}

/// The six digits both screens show.
fn numeri(impronta: &[u8], suo: &[u8], mio: &[u8]) -> String {
    let d = Sha256::new()
        .chain_update(b"kroma digits")
        .chain_update(impronta)
        .chain_update(suo)
        .chain_update(mio)
        .finalize();
    let n = d.iter().take(8).fold(0u64, |n, b| (n << 8) | u64::from(*b));
    format!("{:06}", n % 1_000_000)
}

/// Pairs with the computer at `a` by comparing six digits: `confronta` shows them and says
/// whether the user found the same ones there.
pub fn associa_numeri(
    a: SocketAddr,
    mie: &Chiavi,
    nome: &str,
    confronta: &dyn Fn(&Altro, &str) -> bool,
) -> Esito<Altro> {
    let mut s = chiama(a, Modo::Numeri)?;
    let mut h = Modo::Numeri
        .costruttore()?
        .local_private_key(&mie.privata)?
        .build_initiator()?;
    dico(&mut h, &mut s, &[])?;
    let suo = sento(&mut h, &mut s)?;
    let pc = altro(&h, &suo)?;
    dico(&mut h, &mut s, nome.as_bytes())?;
    let impronta = h.get_handshake_hash().to_vec();
    let mut c = Canale::nuovo(s, h, pc.chiave)?;
    c.attesa(ATTESA_BREVE)?;
    let impegno = c.ricevi()?.0;
    let mio = casuali()?;
    c.manda(&mio, &[])?;
    let suo = c.ricevi()?.0;
    if Sha256::digest(&suo)[..] != impegno[..] {
        return Err(Errore::Rifiutato);
    }
    let si = confronta(&pc, &numeri(&impronta, &suo, &mio));
    c.manda(if si { b"si" } else { b"no" }, &[])?;
    if !si {
        return Err(Errore::Annullato);
    }
    c.attesa(ATTESA_NUMERI)?;
    match c.ricevi() {
        Ok((r, _)) if r == b"si" => Ok(pc),
        _ => Err(Errore::Annullato),
    }
}

/// Answers who called on `s`: a line when it is a paired device, nothing when it was a pairing.
pub fn rispondi(mut s: TcpStream, mie: &Chiavi, p: &dyn Portiere) -> Esito<Option<Canale>> {
    if !di_casa(s.peer_addr()?.ip()) {
        return Err(Errore::Rifiutato);
    }
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(ATTESA_BREVE))?;
    s.set_write_timeout(Some(ATTESA_BREVE))?;
    let mut m = [0];
    s.read_exact(&mut m).map_err(chiusa)?;
    match m[0] {
        1 => {
            let mut h = Modo::Noti
                .costruttore()?
                .local_private_key(&mie.privata)?
                .build_responder()?;
            sento(&mut h, &mut s)?;
            let chi = altro(&h, &[])?.chiave;
            if !p.conosce(&chi) {
                return Err(Errore::Rifiutato);
            }
            dico(&mut h, &mut s, &[])?;
            Canale::nuovo(s, h, chi).map(Some)
        }
        2 => {
            let segreto = p.segreto().ok_or(Errore::Rifiutato)?;
            let mut h = Modo::Qr
                .costruttore()?
                .local_private_key(&mie.privata)?
                .psk(3, &segreto)?
                .build_responder()?;
            sento(&mut h, &mut s)?;
            dico(&mut h, &mut s, p.nome().as_bytes())?;
            let suo = sento(&mut h, &mut s)?;
            let chi = altro(&h, &suo)?;
            let mut c = Canale::nuovo(s, h, chi.chiave)?;
            p.associa(&chi);
            c.manda(b"si", &[])?;
            Ok(None)
        }
        3 => {
            if !p.numeri() {
                return Err(Errore::Rifiutato);
            }
            let mut h = Modo::Numeri
                .costruttore()?
                .local_private_key(&mie.privata)?
                .build_responder()?;
            sento(&mut h, &mut s)?;
            dico(&mut h, &mut s, p.nome().as_bytes())?;
            let suo = sento(&mut h, &mut s)?;
            let chi = altro(&h, &suo)?;
            let impronta = h.get_handshake_hash().to_vec();
            let mut c = Canale::nuovo(s, h, chi.chiave)?;
            c.attesa(ATTESA_BREVE)?;
            let mio = casuali()?;
            c.manda(&Sha256::digest(mio), &[])?;
            let suo = c.ricevi()?.0;
            c.manda(&mio, &[])?;
            // The digits are on both screens at once: here the user may answer first.
            let si = p.confronta(&chi, &numeri(&impronta, &mio, &suo));
            c.attesa(ATTESA_NUMERI)?;
            let anche = si && matches!(c.ricevi(), Ok((r, _)) if r == b"si");
            if anche {
                p.associa(&chi);
            }
            c.manda(if anche { b"si" } else { b"no" }, &[])?;
            Ok(None)
        }
        _ => Err(Errore::Rifiutato),
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;

    struct Porta {
        noti: Mutex<Vec<[u8; 32]>>,
        segreto: Option<[u8; 32]>,
        visti: Mutex<Vec<String>>,
        si: bool,
    }

    impl Portiere for Porta {
        fn nome(&self) -> String {
            "PC di prova".into()
        }
        fn conosce(&self, k: &[u8; 32]) -> bool {
            self.noti.lock().expect("lock").contains(k)
        }
        fn segreto(&self) -> Option<[u8; 32]> {
            self.segreto
        }
        fn numeri(&self) -> bool {
            true
        }
        fn confronta(&self, _: &Altro, n: &str) -> bool {
            self.visti.lock().expect("lock").push(n.into());
            self.si
        }
        fn associa(&self, a: &Altro) {
            self.noti.lock().expect("lock").push(a.chiave);
        }
    }

    fn porta(segreto: Option<[u8; 32]>, si: bool) -> Porta {
        Porta {
            noti: Mutex::default(),
            segreto,
            visti: Mutex::default(),
            si,
        }
    }

    /// Answers one call while `f` makes it.
    fn insieme<R>(pc: &Chiavi, p: &Porta, f: impl FnOnce(SocketAddr) -> R) -> R
    where
        R: Send,
    {
        let l = TcpListener::bind("127.0.0.1:0").expect("port");
        let a = l.local_addr().expect("address");
        std::thread::scope(|t| {
            t.spawn(|| {
                let (s, _) = l.accept().expect("call");
                if let Ok(Some(mut c)) = rispondi(s, pc, p) {
                    while let Ok((t, b)) = c.ricevi() {
                        c.manda(&t, &b).expect("echo");
                    }
                }
            });
            f(a)
        })
    }

    #[test]
    fn the_qr_code_pairs_and_the_line_carries_anything() {
        let (pc, tel) = (Chiavi::nuove().expect("k"), Chiavi::nuove().expect("k"));
        let segreto = casuali().expect("random");
        let p = porta(Some(segreto), false);
        // A stranger is not answered.
        assert!(matches!(
            insieme(&pc, &p, |a| collega(a, &tel, &pc.pubblica).map(|_| ())),
            Err(Errore::Rifiutato)
        ));
        // Nor who guesses the secret, nor a computer that is not the one on the screen.
        assert!(
            insieme(&pc, &p, |a| associa_qr(
                a,
                &tel,
                "x",
                &pc.pubblica,
                &[7; 32]
            ))
            .is_err()
        );
        assert!(insieme(&pc, &p, |a| associa_qr(a, &tel, "x", &[7; 32], &segreto)).is_err());
        assert!(p.noti.lock().expect("lock").is_empty());

        let r = insieme(&pc, &p, |a| {
            associa_qr(a, &tel, "Telefono\n", &pc.pubblica, &segreto)
        });
        assert_eq!(r.expect("paired").nome, "PC di prova");
        insieme(&pc, &p, |a| {
            let mut c = collega(a, &tel, &pc.pubblica).expect("line");
            for n in [0usize, 1, PEZZO - 8, PEZZO, 3 * PEZZO + 17, 5 << 20] {
                let corpo: Vec<u8> = (0..n).map(|i| (i * 7) as u8).collect();
                c.manda(b"testa", &corpo).expect("said");
                let (t, b) = c.ricevi().expect("heard");
                assert!(t == b"testa" && b == corpo, "{n}");
            }
        });
    }

    #[test]
    fn six_digits_are_the_same_on_both_and_both_must_agree() {
        let (pc, tel) = (Chiavi::nuove().expect("k"), Chiavi::nuove().expect("k"));
        for (qui, la) in [(true, true), (true, false), (false, true)] {
            let p = porta(None, la);
            let mio = Mutex::new(String::new());
            let r = insieme(&pc, &p, |a| {
                associa_numeri(a, &tel, "Tel", &|_, n| {
                    n.clone_into(&mut mio.lock().expect("lock"));
                    qui
                })
            });
            assert_eq!(r.is_ok(), qui && la);
            assert_eq!(p.noti.lock().expect("lock").len(), usize::from(qui && la));
            assert_eq!(p.visti.lock().expect("lock")[0], *mio.lock().expect("lock"));
        }
    }

    #[test]
    fn the_internet_is_not_home() {
        for (ip, casa) in [
            ("192.168.1.4", true),
            ("10.0.0.9", true),
            ("127.0.0.1", true),
            ("8.8.8.8", false),
            ("::ffff:192.168.1.4", true),
            ("::ffff:1.1.1.1", false),
            ("2001:db8::1", false),
        ] {
            assert_eq!(di_casa(ip.parse().expect("ip")), casa, "{ip}");
        }
    }
}
