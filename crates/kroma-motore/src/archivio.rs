//! The archive's index: a card for each photo of the user's folders (camera, lens, date,
//! keywords…), so searching never opens the photos. Only a cache: everything in it comes from
//! the files, and a missing or damaged index is simply made again.

use crate::{orologio, segni, sidecar};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use unicode_normalization::UnicodeNormalization;

/// The index's format: another one is thrown away and made again.
const VERSIONE: u32 = 3;

/// How much of a file is read first: the metadata of nearly every format is in it.
const TESTA: u64 = 1 << 20;

/// What the index knows of a photo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scheda {
    /// Size and dates of the photo, its `.kroma` and its `.xmp`: changed, it is read again.
    impronta: [u64; 4],
    /// Camera.
    pub fotocamera: String,
    /// Lens.
    pub obiettivo: String,
    /// When it was taken, as `2024-07-13 18:20`.
    pub quando: String,
    /// The same in seconds ([`crate::orologio::secondi`]), as the camera wrote it.
    pub secondi: Option<i64>,
    /// Seconds the user moved it by.
    pub spostata: i64,
    /// ISO.
    pub iso: u32,
    /// Focal length in millimetres.
    pub focale: f64,
    /// F-number.
    pub diaframma: f64,
    /// Exposure time in seconds.
    pub tempo: f64,
    /// Title, caption and place, as other editors wrote them.
    pub testo: String,
    /// Keywords.
    pub parole: Vec<String>,
    /// Where it was taken, latitude and longitude.
    pub luogo: Option<[f64; 2]>,
    /// The user said where, not the camera.
    pub luogo_dato: bool,
    /// The town there, its region and country: searched like the rest.
    pub dove: String,
    /// Minutes from universal time, when the camera wrote them.
    pub fuso: Option<i32>,
}

/// The town of a place, as it is searched.
fn dove(luogo: Option<[f64; 2]>) -> String {
    luogo
        .and_then(|[la, lo]| crate::mappa::vicino(la, lo))
        .map_or_else(String::new, crate::mappa::Luogo::cercabile)
}

/// The index.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Archivio {
    versione: u32,
    schede: BTreeMap<PathBuf, Scheda>,
}

impl Default for Archivio {
    fn default() -> Self {
        Self {
            versione: VERSIONE,
            schede: BTreeMap::new(),
        }
    }
}

/// `t` for comparing: lower case, without accents.
pub(crate) fn piano(t: &str) -> String {
    t.nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect::<String>()
        .to_lowercase()
}

/// Seconds since 1970 of a file's last change; 0 when there is none.
fn data(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

fn impronta(foto: &Path) -> [u64; 4] {
    let vero = crate::copie::vero(foto);
    [
        std::fs::metadata(&vero).map_or(0, |m| m.len()),
        data(&vero),
        data(&sidecar::percorso(foto)),
        segni::xmp_di(foto).map_or(0, |x| data(&x)),
    ]
}

/// Reads the card of `foto` from its file.
fn leggi(foto: &Path, impronta: [u64; 4]) -> Scheda {
    let mut m = segni::testa(foto, TESTA)
        .map(|b| lightcraft_meta::extract(&b))
        .unwrap_or_default();
    // Some raws keep their metadata far inside.
    if m.model.is_none()
        && impronta[0] > TESTA
        && let Ok(b) = crate::copie::byte(foto)
    {
        m = lightcraft_meta::extract(&b);
    }
    let salvati = segni::leggi(foto).ok().flatten();
    let testo = [
        &m.title,
        &m.caption,
        &m.sublocation,
        &m.city,
        &m.state,
        &m.country,
        &m.artist,
    ]
    .into_iter()
    .flatten()
    .chain(salvati.iter().flat_map(|s| [&s.titolo, &s.didascalia]))
    .cloned()
    .collect::<Vec<_>>()
    .join(" ");
    let dato = salvati.as_ref().and_then(|s| s.luogo);
    // Zero and zero is a receiver that had not found the sky yet.
    let scritto = m
        .gps
        .map(|g| [g.latitude, g.longitude])
        .filter(|g| g.iter().any(|v| v.abs() > 1e-6));
    let luogo = dato.or(scritto);
    let secondi = m.capture_time.map(|t| orologio::secondi(&t));
    let spostata = salvati.as_ref().map_or(0, |s| s.sposta_data);
    Scheda {
        impronta,
        // Photos made of several say who made them, not with what.
        fotocamera: m.model.filter(|m| m != "LightCraft").unwrap_or_default(),
        obiettivo: m.lens_model.unwrap_or_default(),
        quando: orologio::scritta(secondi.map(|s| s + spostata)),
        secondi,
        spostata,
        iso: m.iso.unwrap_or(0),
        focale: m.focal_length.unwrap_or(0.0),
        diaframma: m.f_number.unwrap_or(0.0),
        tempo: m.exposure_time.unwrap_or(0.0),
        testo,
        parole: salvati.map_or(m.keywords, |s| s.parole),
        luogo,
        luogo_dato: dato.is_some(),
        dove: dove(luogo),
        fuso: m.capture_time.and_then(|t| t.offset_minutes).map(i32::from),
    }
}

/// The photos inside `dir` and its subfolders; hidden ones and links are left out.
fn foto_in(dir: &Path, e_foto: &dyn Fn(&Path) -> bool, fuori: &mut Vec<PathBuf>) {
    let Ok(d) = std::fs::read_dir(dir) else {
        return;
    };
    for e in d.filter_map(Result::ok) {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => foto_in(&p, e_foto, fuori),
            Ok(t) if t.is_file() && e_foto(&p) => fuori.push(p),
            _ => {}
        }
    }
}

/// The files inside `dir` and its subfolders that `quali` wants.
#[must_use]
pub fn trova(dir: &Path, quali: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut v = Vec::new();
    foto_in(dir, quali, &mut v);
    v
}

/// A search, taken apart.
struct Ricerca {
    parole: Vec<String>,
    /// Whole keywords asked for with `#`.
    chiavi: Vec<String>,
}

impl Ricerca {
    fn nuova(testo: &str) -> Self {
        let mut r = Self {
            parole: Vec::new(),
            chiavi: Vec::new(),
        };
        let mut resto = testo.trim();
        while !resto.is_empty() {
            let chiave = resto.starts_with('#');
            let da = resto.trim_start_matches('#');
            let (pezzo, dopo) = match da.strip_prefix('"') {
                Some(q) => q.split_once('"').unwrap_or((q, "")),
                None => da.split_once(char::is_whitespace).unwrap_or((da, "")),
            };
            let p = piano(pezzo.trim());
            if !p.is_empty() {
                if chiave { &mut r.chiavi } else { &mut r.parole }.push(p);
            }
            resto = dopo.trim_start();
        }
        r
    }

    fn passa(&self, foto: &Path, s: &Scheda) -> bool {
        let chiavi: Vec<String> = s.parole.iter().map(|p| piano(p)).collect();
        if !self.chiavi.iter().all(|c| chiavi.contains(c)) {
            return false;
        }
        if self.parole.is_empty() {
            return true;
        }
        let nome = |p: Option<&std::ffi::OsStr>| {
            p.map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let mucchio = piano(&format!(
            "{} {} {} {} {} iso {} iso{} {}mm f/{} {} {} {}",
            nome(foto.file_name()),
            nome(foto.parent().and_then(Path::file_name)),
            s.fotocamera,
            s.obiettivo,
            s.quando,
            s.iso,
            s.iso,
            s.focale,
            s.diaframma,
            s.testo,
            s.dove,
            s.parole.join(" "),
        ));
        self.parole.iter().all(|p| mucchio.contains(p.as_str()))
    }
}

impl Archivio {
    /// The index saved at `path`, or an empty one.
    #[must_use]
    pub fn carica(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Self>(&t).ok())
            .filter(|a| a.versione == VERSIONE)
            .unwrap_or_default()
    }

    /// Saves the index at `path`.
    pub fn salva(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }

    /// Brings the index up to date with `cartelle`: new and changed photos are read, the ones
    /// gone are dropped. `avanti` hears how many are read out of how many to read, and stops
    /// everything by answering `false`; then the answer is `None`.
    #[must_use]
    pub fn aggiornato(
        &self,
        cartelle: &[PathBuf],
        e_foto: &dyn Fn(&Path) -> bool,
        avanti: &(dyn Fn(usize, usize) -> bool + Sync),
    ) -> Option<Self> {
        let mut nuovo = Self::default();
        let mut da_leggere = Vec::new();
        for c in cartelle {
            // A drive not connected now keeps its cards.
            if std::fs::read_dir(c).is_err() {
                nuovo.schede.extend(
                    self.schede
                        .iter()
                        .filter(|(p, _)| p.starts_with(c))
                        .map(|(p, s)| (p.clone(), s.clone())),
                );
                continue;
            }
            let mut foto = Vec::new();
            foto_in(c, e_foto, &mut foto);
            for f in foto {
                let i = impronta(&f);
                match self.schede.get(&f) {
                    Some(s) if s.impronta == i => {
                        nuovo.schede.insert(f, s.clone());
                    }
                    _ => da_leggere.push((f, i)),
                }
            }
        }
        // One folder inside another lists its photos twice.
        da_leggere.sort();
        da_leggere.dedup();
        let tutte = da_leggere.len();
        if !avanti(0, tutte) {
            return None;
        }
        let coda = Mutex::new((da_leggere, Vec::with_capacity(tutte), true));
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    loop {
                        let Some((f, i)) = coda
                            .lock()
                            .ok()
                            .and_then(|mut c| if c.2 { c.0.pop() } else { None })
                        else {
                            return;
                        };
                        let scheda = leggi(&f, i);
                        let Ok(mut c) = coda.lock() else { return };
                        c.1.push((f, scheda));
                        let fatte = c.1.len();
                        drop(c);
                        if !avanti(fatte, tutte)
                            && let Ok(mut c) = coda.lock()
                        {
                            c.2 = false;
                        }
                    }
                });
            }
        });
        let (_, lette, intera) = coda.into_inner().ok()?;
        nuovo.schede.extend(lette);
        intera.then_some(nuovo)
    }

    /// The photos that match every word of `testo` in any of their data; a word with `#` before
    /// it is a whole keyword. The newest first.
    #[must_use]
    pub fn cerca(&self, testo: &str) -> Vec<PathBuf> {
        let r = Ricerca::nuova(testo);
        let mut v: Vec<_> = self.schede.iter().filter(|(p, s)| r.passa(p, s)).collect();
        v.sort_by(|a, b| b.1.quando.cmp(&a.1.quando).then_with(|| a.0.cmp(b.0)));
        v.into_iter().map(|(p, _)| p.clone()).collect()
    }

    /// Every photo, the newest first.
    #[must_use]
    pub fn foto(&self) -> Vec<PathBuf> {
        let mut v: Vec<_> = self.schede.iter().collect();
        v.sort_by(|a, b| b.1.quando.cmp(&a.1.quando).then_with(|| a.0.cmp(b.0)));
        v.into_iter().map(|(p, _)| p.clone()).collect()
    }

    /// Every keyword and how many photos have it, the most used first.
    #[must_use]
    pub fn parole(&self) -> Vec<(String, usize)> {
        let mut conta: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for p in self.schede.values().flat_map(|s| &s.parole) {
            conta.entry(piano(p)).or_insert_with(|| (p.clone(), 0)).1 += 1;
        }
        let mut v: Vec<_> = conta.into_values().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Keywords `foto` may want: those of the photos taken close to it in time or kept with it,
    /// and those that go with the ones it has.
    #[must_use]
    pub fn suggerite(&self, foto: &Path, ha: &[String], quante: usize) -> Vec<String> {
        let mia = self.schede.get(foto);
        let giorno = mia.and_then(|s| s.quando.get(..10));
        let ora = mia.and_then(|s| s.quando.get(..13));
        let ha: Vec<String> = ha.iter().map(|p| piano(p)).collect();
        let mut punti: BTreeMap<String, (String, f64)> = BTreeMap::new();
        for (p, s) in &self.schede {
            if p == foto || s.parole.is_empty() {
                continue;
            }
            let mut n = 0.0;
            if ora.is_some() && s.quando.get(..13) == ora {
                n += 4.0;
            } else if giorno.is_some() && s.quando.get(..10) == giorno {
                n += 2.0;
            }
            if p.parent() == foto.parent() {
                n += 1.0;
            }
            n += 1.5 * s.parole.iter().filter(|p| ha.contains(&piano(p))).count() as f64;
            if n == 0.0 {
                continue;
            }
            for p in &s.parole {
                let k = piano(p);
                if !ha.contains(&k) {
                    punti.entry(k).or_insert_with(|| (p.clone(), 0.0)).1 += n;
                }
            }
        }
        let mut v: Vec<_> = punti.into_values().collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.into_iter().take(quante).map(|(p, _)| p).collect()
    }

    /// The card of `foto`.
    #[must_use]
    pub fn scheda(&self, foto: &Path) -> Option<&Scheda> {
        self.schede.get(foto)
    }

    /// The title or caption of `foto` changed: `testo` is added to what is searched.
    pub fn scrivi_testo(&mut self, foto: &Path, testo: &str) {
        if let Some(s) = self.schede.get_mut(foto) {
            testo.clone_into(&mut s.testo);
        }
    }

    /// Moves the capture time of `foto` by `di` seconds without waiting for the next update.
    pub fn sposta_data(&mut self, foto: &Path, di: i64) {
        if let Some(s) = self.schede.get_mut(foto) {
            s.spostata = di;
            s.quando = orologio::scritta(s.secondi.map(|t| t + di));
        }
    }

    /// Puts `foto` somewhere without waiting for the next update.
    pub fn metti(&mut self, foto: &Path, luogo: [f64; 2]) {
        if let Some(s) = self.schede.get_mut(foto) {
            s.luogo = Some(luogo);
            s.luogo_dato = true;
            s.dove = dove(s.luogo);
        }
    }

    /// Gives `foto` its new keywords without waiting for the next update.
    pub fn segna(&mut self, foto: &Path, parole: &[String]) {
        if let Some(s) = self.schede.get_mut(foto) {
            s.parole = parole.to_vec();
        }
    }

    /// How many photos it holds.
    #[must_use]
    pub fn quante(&self) -> usize {
        self.schede.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DevelopSettings;
    use crate::sidecar::Sidecar;

    fn jpg(p: &Path) -> bool {
        p.extension().is_some_and(|e| e == "jpg")
    }

    #[test]
    fn the_index_follows_the_files_and_answers_searches() {
        let d = std::env::temp_dir().join(format!("kroma-archivio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let sotto = d.join("Città");
        std::fs::create_dir_all(&sotto).expect("dir");
        let (a, b) = (d.join("a.jpg"), sotto.join("b.jpg"));
        for p in [&a, &b] {
            std::fs::write(p, "x").expect("write");
        }
        let parole = |foto: &Path, v: &[&str]| {
            let mut s = Sidecar::nuovo(DevelopSettings::default());
            s.parole = v.iter().map(|p| (*p).to_owned()).collect();
            sidecar::scrivi(&sidecar::percorso(foto), &s).expect("write");
        };
        parole(&a, &["Capo Nord", "mare"]);
        let radici = [d.clone()];
        let si = |_: usize, _: usize| true;
        let uno = Archivio::default()
            .aggiornato(&radici, &jpg, &si)
            .expect("whole");
        assert_eq!(uno.quante(), 2);
        assert_eq!(
            uno.cerca("citta"),
            std::slice::from_ref(&b),
            "without accents, by folder"
        );
        assert_eq!(uno.cerca("MARE capo"), std::slice::from_ref(&a));
        assert_eq!(uno.cerca("#\"capo nord\""), std::slice::from_ref(&a));
        assert!(uno.cerca("#capo").is_empty(), "a whole keyword");
        assert_eq!(uno.cerca("").len(), 2);

        // Saved and read again it is the same; only what changed is read.
        let f = d.join("indice.json");
        uno.salva(&f).expect("save");
        let letto = Archivio::carica(&f);
        let lette = std::sync::atomic::AtomicUsize::new(9);
        let conta = |_: usize, n: usize| {
            lette.store(n, std::sync::atomic::Ordering::SeqCst);
            true
        };
        let due = letto.aggiornato(&radici, &jpg, &conta).expect("whole");
        assert_eq!(lette.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(due.schede, uno.schede);

        parole(&b, &["Mare"]);
        std::fs::remove_file(&a).expect("remove");
        let tre = due.aggiornato(&radici, &jpg, &conta).expect("whole");
        assert_eq!(lette.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(tre.parole(), [("Mare".to_owned(), 1)]);
        assert!(tre.aggiornato(&radici, &jpg, &|_, _| false).is_none());

        // Damaged: made again.
        std::fs::write(&f, "{").expect("write");
        assert_eq!(Archivio::carica(&f).quante(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keywords_come_from_the_photos_close_by() {
        let mut a = Archivio::default();
        for (p, quando, parole) in [
            ("/x/1.jpg", "2024-07-13 18:20", &["Mare", "Tramonto"][..]),
            ("/y/2.jpg", "2024-07-13 09:00", &["Colazione"]),
            ("/y/3.jpg", "2021-01-01 10:00", &["Neve"]),
            ("/z/4.jpg", "2020-01-01 10:00", &["mare", "Barca"]),
            ("/x/5.jpg", "2024-07-13 18:40", &[]),
        ] {
            a.schede.insert(
                p.into(),
                Scheda {
                    quando: quando.to_owned(),
                    parole: parole.iter().map(|p| (*p).to_owned()).collect(),
                    ..Scheda::default()
                },
            );
        }
        let f = Path::new("/x/5.jpg");
        assert_eq!(a.suggerite(f, &[], 9), ["Mare", "Tramonto", "Colazione"]);
        assert_eq!(
            a.suggerite(f, &["MARE".to_owned()], 9),
            ["Tramonto", "Colazione", "Barca"]
        );
    }
}
