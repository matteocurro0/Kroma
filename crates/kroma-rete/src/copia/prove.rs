use super::*;
use crate::canale::{Altro, Chiavi, Portiere, collega};
use crate::casa::{Acceso, Casa, accendi, id_cartella, scrivi_su};
use kroma_motore::DevelopSettings;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

struct Scrivania {
    noti: Vec<[u8; 32]>,
    cartelle: Vec<PathBuf>,
}

impl Portiere for Scrivania {
    fn nome(&self) -> String {
        "PC".into()
    }
    fn conosce(&self, k: &[u8; 32]) -> bool {
        self.noti.contains(k)
    }
    fn segreto(&self) -> Option<[u8; 32]> {
        None
    }
    fn numeri(&self) -> bool {
        false
    }
    fn confronta(&self, _: &Altro, _: &str) -> bool {
        false
    }
    fn associa(&self, _: &Altro) {}
}

fn foto(p: &Path) -> bool {
    kroma_motore::copie::e_copia(p)
        || p.extension()
            .is_some_and(|e| ["jpg", "CR2"].iter().any(|x| e == *x))
}

impl Casa for Scrivania {
    fn cartelle(&self) -> Vec<PathBuf> {
        self.cartelle.clone()
    }
    fn e_foto(&self, p: &Path) -> bool {
        foto(p)
    }
    fn miniatura(&self, _: &Path) -> Option<Rgba8> {
        None
    }
    fn scrivi(&self, p: &Path, su: Option<&str>, f: Sidecar) -> Result<bool, String> {
        scrivi_su(p, su, &f)
    }
    fn tiene(&self, _: &[u8; 32], v: Vec<Tenuta>) -> Vec<String> {
        v.into_iter().map(|t| t.cartella).collect()
    }
    fn collegato(&self, _: &[u8; 32], _: &str, _: bool) {}
}

#[derive(Default)]
struct Telefono {
    basta: AtomicBool,
    /// Stops after so many calls to `avanza` with bytes; 0 for never.
    dopo: AtomicU32,
}

impl Qui for Telefono {
    fn e_foto(&self, p: &Path) -> bool {
        foto(p)
    }
    fn nome(&self) -> String {
        "Telefono".into()
    }
    fn scrivi(&self, p: &Path, su: Option<&str>, f: Sidecar) -> Result<bool, String> {
        scrivi_su(p, su, &f)
    }
    fn avanza(&self, _: u32, _: u32, byte: u64) {
        if byte > 0 && self.dopo.load(Ordering::SeqCst) > 0 {
            self.basta.store(
                self.dopo.fetch_sub(1, Ordering::SeqCst) == 1,
                Ordering::SeqCst,
            );
        }
    }
    fn basta(&self) -> bool {
        self.basta.load(Ordering::SeqCst)
    }
}

struct Prova {
    dir: PathBuf,
    pc: PathBuf,
    tel: PathBuf,
    a: SocketAddr,
    mie: Chiavi,
    sua: [u8; 32],
    _acceso: Acceso,
}

impl Drop for Prova {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Prova {
    fn nuova(nome: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kroma-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (pc, tel) = (dir.join("pc/Viaggio"), dir.join("tel/Viaggio"));
        std::fs::create_dir_all(pc.join("mare")).expect("folder");
        let (k, mie) = (Chiavi::nuove().expect("k"), Chiavi::nuove().expect("k"));
        let sua = k.pubblica;
        let casa = Scrivania {
            noti: vec![mie.pubblica],
            cartelle: vec![pc.clone()],
        };
        let acceso = accendi(Arc::new(casa), k, dir.join("fatte")).expect("on");
        Self {
            a: SocketAddr::from(([127, 0, 0, 1], acceso.porta)),
            dir,
            pc,
            tel,
            mie,
            sua,
            _acceso: acceso,
        }
    }

    fn linea(&self) -> Esito<Pc> {
        Pc::nuovo(collega(self.a, &self.mie, &self.sua)?, "Telefono")
    }

    fn copia(&self, modo: Modo) -> Copia {
        let c = Collegata {
            pc: crate::id_di(&self.sua),
            cartella: id_cartella(&self.pc),
            nome: "Viaggio".into(),
            locale: self.tel.clone(),
            modo,
        };
        Copia::apri(c, &self.dir.join("stato"))
    }

    fn giro(&self, c: &mut Copia, t: &Telefono) -> Fatto {
        let mut pc = self.linea().expect("line");
        c.giro(&mut pc, &|| self.linea(), t).expect("round")
    }
}

/// A photo's file, long enough to travel in pieces; an old one, so it is not still being copied.
fn metti(p: &Path, seme: u8, n: usize) {
    let b: Vec<u8> = (0..n).map(|i| (i / 251) as u8 ^ (i as u8) ^ seme).collect();
    std::fs::create_dir_all(p.parent().expect("folder")).expect("folder");
    std::fs::write(p, b).expect("photo");
    let f = std::fs::File::options().write(true).open(p).expect("open");
    let t = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + u64::from(seme));
    f.set_modified(t).expect("time");
}

fn cambia(p: &Path, f: impl FnOnce(&mut Sidecar)) {
    let k = sidecar::percorso(p);
    let mut s = sidecar::leggi(&k)
        .expect("reads")
        .unwrap_or_else(|| Sidecar::nuovo(DevelopSettings::default()));
    f(&mut s);
    sidecar::scrivi(&k, &s).expect("writes");
}

fn segni_di(p: &Path) -> Option<Sidecar> {
    sidecar::leggi(&sidecar::percorso(p)).expect("reads")
}

#[test]
fn a_folder_is_kept_in_step_and_given_back() {
    let p = Prova::nuova("passo");
    let t = Telefono::default();
    metti(&p.pc.join("a.jpg"), 1, 9 << 20);
    metti(&p.pc.join("mare/b.jpg"), 2, 1000);
    metti(&p.pc.join("c.jpg"), 3, 1000);
    std::fs::write(p.pc.join("segreti.txt"), "no").expect("text");
    metti(&p.pc.join("Kroma export/a.jpg"), 4, 1000);
    cambia(&p.pc.join("a.jpg"), |s| s.valutazione = 4);

    // The first round is cut after a piece, the next one goes on from there.
    let mut c = p.copia(Modo::Originali);
    t.dopo.store(1, Ordering::SeqCst);
    p.giro(&mut c, &t);
    let t = Telefono::default();
    let f = p.giro(&mut c, &t);
    assert_eq!((f.fatte, f.tutte, f.restano), (3, 3, 0), "{f:?}");
    for n in ["a.jpg", "mare/b.jpg", "c.jpg"] {
        let (x, y) = (std::fs::read(p.pc.join(n)), std::fs::read(p.tel.join(n)));
        assert!(x.expect("there") == y.expect("here"), "{n}");
    }
    assert!(!p.tel.join("segreti.txt").exists());
    assert!(!p.tel.join("Kroma export").exists());
    assert_eq!(
        segni_di(&p.tel.join("a.jpg")).expect("edits").valutazione,
        4
    );
    let f = p.giro(&mut c, &t);
    assert!(!f.mosse && f.cambiate.is_empty() && f.mandate == 0, "{f:?}");

    // Each changes a different thing of the same photo; both keep both. The state is read again
    // from the disk, as when the app is closed in between.
    let mut c = p.copia(Modo::Originali);
    cambia(&p.pc.join("a.jpg"), |s| s.impostazioni.light.exposure = 1.0);
    cambia(&p.tel.join("a.jpg"), |s| s.etichetta = "red".into());
    cambia(&p.tel.join("mare/b.jpg"), |s| s.valutazione = 2);
    assert_eq!(c.da_mandare(), 2);
    let f = p.giro(&mut c, &t);
    assert_eq!((f.mandate, f.restano, c.da_mandare()), (2, 0, 0), "{f:?}");
    let (x, y) = (
        segni_di(&p.pc.join("a.jpg")),
        segni_di(&p.tel.join("a.jpg")),
    );
    let (x, y) = (x.expect("there"), y.expect("here"));
    assert_eq!(impronta(&x), impronta(&y));
    assert!((x.impostazioni.light.exposure - 1.0).abs() < 1e-6 && x.etichetta == "red");
    assert!(x.conflitto.is_none());
    assert_eq!(
        segni_di(&p.pc.join("mare/b.jpg")).expect("b").valutazione,
        2
    );

    // The same one in two ways: the computer's shows, the other is kept, on both.
    cambia(&p.pc.join("a.jpg"), |s| s.impostazioni.light.exposure = 2.0);
    cambia(&p.tel.join("a.jpg"), |s| {
        s.impostazioni.light.exposure = -1.0
    });
    p.giro(&mut c, &t);
    for d in [&p.pc, &p.tel] {
        let s = segni_di(&d.join("a.jpg")).expect("edits");
        assert!((s.impostazioni.light.exposure - 2.0).abs() < 1e-6);
        assert!(s.conflitto.is_some());
    }

    // Renamed there, with edits here not sent yet: it is the same photo.
    cambia(&p.tel.join("c.jpg"), |s| s.valutazione = 5);
    std::fs::rename(p.pc.join("c.jpg"), p.pc.join("mare/d.jpg")).expect("renames");
    // Deleted here only: it stays there and does not come back.
    std::fs::remove_file(p.tel.join("mare/b.jpg")).expect("deletes");
    // New here: it goes there.
    metti(&p.tel.join("nuova.jpg"), 9, 5 << 20);
    p.giro(&mut c, &t);
    let f = p.giro(&mut c, &t);
    assert_eq!(f.restano, 0, "{f:?}");
    assert!(!p.tel.join("c.jpg").exists() && p.tel.join("mare/d.jpg").exists());
    assert_eq!(
        segni_di(&p.pc.join("mare/d.jpg")).expect("d").valutazione,
        5
    );
    assert!(p.pc.join("mare/b.jpg").exists() && !p.tel.join("mare/b.jpg").exists());
    assert_eq!(
        std::fs::read(p.pc.join("nuova.jpg")).expect("there").len(),
        5 << 20
    );

    // Gone from there: gone from here, unless it has edits the computer never got.
    cambia(&p.tel.join("nuova.jpg"), |s| s.valutazione = 1);
    std::fs::remove_file(p.pc.join("nuova.jpg")).expect("deletes");
    let f = p.giro(&mut c, &t);
    assert_eq!(f.orfane, 1);
    assert!(p.tel.join("nuova.jpg").exists());
    let mut pc = p.linea().expect("line");
    assert!(c.finisci(&mut pc, &t).is_err() && p.tel.join("a.jpg").exists());
    std::fs::remove_file(sidecar::percorso(&p.tel.join("nuova.jpg"))).expect("deletes");
    p.giro(&mut c, &t);
    assert!(!p.tel.join("nuova.jpg").exists());

    // The end: the last edits go back, the copies go, what is the user's own stays.
    cambia(&p.tel.join("a.jpg"), |s| s.titolo = "Ultima".into());
    std::fs::write(p.tel.join("appunti.txt"), "miei").expect("text");
    c.finisci(&mut pc, &t).expect("ends");
    assert_eq!(segni_di(&p.pc.join("a.jpg")).expect("a").titolo, "Ultima");
    assert!(p.pc.join("a.jpg").exists() && p.pc.join("mare/d.jpg").exists());
    assert!(!p.tel.join("a.jpg").exists() && !p.tel.join("mare").exists());
    assert!(p.tel.join("appunti.txt").exists());
}

#[test]
fn an_emptied_folder_deletes_nothing() {
    let p = Prova::nuova("vuota");
    let t = Telefono::default();
    metti(&p.pc.join("a.jpg"), 1, 100);
    let mut c = p.copia(Modo::Originali);
    p.giro(&mut c, &t);
    std::fs::remove_file(p.pc.join("a.jpg")).expect("deletes");
    assert!(p.giro(&mut c, &t).errore.is_some());
    assert!(p.tel.join("a.jpg").exists());
}

#[test]
fn nothing_outside_the_library_can_be_asked_for() {
    let p = Prova::nuova("fuori");
    metti(&p.dir.join("fuori.jpg"), 1, 100);
    metti(&p.pc.join("a.jpg"), 1, 100);
    #[cfg(unix)]
    std::os::unix::fs::symlink(p.dir.join("fuori.jpg"), p.pc.join("legata.jpg")).expect("link");
    let mut pc = p.linea().expect("line");
    let cartella = id_cartella(&p.pc);
    for posto in [
        "../../fuori.jpg",
        "/etc/passwd",
        "mare/../../../fuori.jpg",
        "legata.jpg",
        "a.jpg.kroma",
        "",
        ".",
        "C:\\a.jpg",
    ] {
        let leggi = Domanda::Leggi {
            cartella: cartella.clone(),
            foto: posto.into(),
            lato: None,
            da: 0,
        };
        assert!(chiedi(&mut pc.c, &leggi).is_err(), "{posto}");
        if posto != "legata.jpg" {
            let porta = Domanda::Porta {
                cartella: cartella.clone(),
                foto: posto.into(),
                da: 0,
                lungo: 1,
                quando: 0,
            };
            assert!(chiedi_con(&mut pc.c, &porta, b"x").is_err(), "{posto}");
        }
    }
    // A photo that is there is not written over, and other folders do not exist.
    let porta = |c: &str| Domanda::Porta {
        cartella: c.into(),
        foto: "a.jpg".into(),
        da: 0,
        lungo: 1,
        quando: 0,
    };
    assert!(chiedi_con(&mut pc.c, &porta(&cartella), b"x").is_err());
    assert!(chiedi_con(&mut pc.c, &porta(&id_cartella(&p.dir)), b"x").is_err());
    assert_eq!(std::fs::read(p.pc.join("a.jpg")).expect("a").len(), 100);
}

/// A computer with an older Kroma is told from one that could not.
#[test]
fn an_old_computer_is_recognised() {
    let e = serde_json::from_str::<Domanda>(r#"{"Mai":{"x":1}}"#).expect_err("unknown");
    assert!(e.to_string().starts_with("unknown variant"), "{e}");
}

/// With a real RAW: reduced, on the fly, developed and exported by the computer.
#[test]
fn a_raw_is_reduced_developed_and_exported_there() {
    let Some(raw) = std::env::var_os("KROMA_RAW_SAMPLES")
        .map(|d| PathBuf::from(d).join("IMG_1813.CR2"))
        .filter(|p| p.is_file())
    else {
        return;
    };
    let p = Prova::nuova("raw");
    std::fs::copy(&raw, p.pc.join("a.CR2")).expect("copies");
    let t = Telefono::default();
    let mut c = p.copia(Modo::Ridotti);
    let f = p.giro(&mut c, &t);
    assert_eq!((f.fatte, f.restano), (1, 0), "{f:?}");
    let qui = p.tel.join("a.CR2");
    assert!(ridotta::e_file_ridotto(&qui));
    let intera = std::fs::metadata(&raw).expect("raw").len();
    assert!(std::fs::metadata(&qui).expect("here").len() * 5 < intera);

    let mut pc = p.linea().expect("line");
    let cartella = id_cartella(&p.pc);
    let s = Sviluppa {
        cartella: cartella.clone(),
        foto: "a.CR2".into(),
        impostazioni: DevelopSettings::default(),
        misura: (600, 600),
        finestra: None,
        sopra: kroma_motore::Sopra::default(),
        hdr: true,
        svelta: false,
    };
    let (i, h) = pc.sviluppa(s).expect("develops");
    assert!(i.width.max(i.height) == 600 && h.is_some());
    let dest = p.dir.join("fuori.jpg");
    let o = kroma_motore::esporta::Opzioni::default();
    pc.esporta(
        &cartella,
        "a.CR2",
        &DevelopSettings::default(),
        &o,
        &dest,
        &|_| true,
    )
    .expect("exports");
    let b = std::fs::read(&dest).expect("exported");
    assert!(b.len() > 200_000, "{}", b.len());
    // The computer looks at the photo and cleans it: here there is only a small one.
    let s = DevelopSettings::default();
    let r = pc.cerca(&cartella, "a.CR2", &s, &Ricerca::Toppe, &|_| true);
    assert!(matches!(r, Ok(Trovato::Toppe(v)) if v.is_empty()));
    let r = Ricerca::Ritrova(Box::new(s.clone()));
    let r = pc.cerca(&cartella, "a.CR2", &s, &r, &|_| true);
    assert!(matches!(r, Ok(Trovato::Impostazioni(n)) if *n == s));
    assert!(
        pc.cerca(&cartella, "../a.CR2", &s, &Ricerca::Sole, &|_| true)
            .is_err()
    );
    let p0 = pc
        .pulisci(&cartella, "a.CR2", &s, (0.5, 0.5), Ordine::Fai)
        .expect("says");
    assert!(!p0.lavora && !p0.parte);
    // Two photos make one there, beside the first.
    std::fs::copy(&raw, p.pc.join("b.CR2")).expect("copies");
    let tipo = kroma_motore::unioni::Unione::Pila(kroma_motore::impila::Pila::Media);
    let due = vec!["a.CR2".to_owned(), "b.CR2".to_owned()];
    let nuova = pc
        .unisci(&cartella, due, tipo, &|_| true)
        .expect("one of two");
    assert!(
        p.pc.join(&nuova).is_file() && nuova.ends_with(".dng"),
        "{nuova}"
    );
    std::fs::remove_file(p.pc.join(&nuova)).expect("ours");
    std::fs::remove_file(p.pc.join("b.CR2")).expect("ours");
    // The line is still good after work on the side, left halfway too.
    let meta = p.dir.join("meta.jpg");
    let r = pc.esporta(&cartella, "a.CR2", &s, &o, &meta, &|_| false);
    assert!(r.is_err() && !meta.exists());
    pc.esporta(&cartella, "a.CR2", &s, &o, &meta, &|_| true)
        .expect("exports again");
    c.finisci(&mut pc, &t).expect("ends");
    assert!(!qui.exists() && p.pc.join("a.CR2").exists());

    let mut c = p.copia(Modo::AlVolo);
    let f = p.giro(&mut c, &t);
    assert_eq!((f.fatte, f.restano), (1, 0), "{f:?}");
    assert_eq!(std::fs::metadata(&qui).expect("name").len(), 0);
    let b = al_volo(&c.c, &mut pc, "a.CR2").expect("fetches");
    assert!(ridotta::e_ridotta(&b) && ridotta::e_file_ridotto(&qui));
    let f = p.giro(&mut c, &t);
    assert!(!f.mosse && f.restano == 0, "{f:?}");
}
