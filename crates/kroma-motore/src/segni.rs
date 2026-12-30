//! A photo's marks (stars, reject, colour label, keywords) shared with other editors through
//! XMP: read from the `.xmp` beside the photo, or from inside a JPEG, and written back into the
//! `.xmp` without touching anything else it holds.

use crate::DevelopSettings;
use crate::sidecar::{self, Bandiera, ErroreSidecar, Sidecar};
use lightcraft_engine::sidecar::{SidecarNaming, find_sidecar, sidecar_path};
use lightcraft_meta::{MergeRules, Metadata, XmpData, merge_xmp, parse_xmp, write_xmp};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Our colour labels and the names Lightroom gives them.
const ETICHETTE: &[(&str, &str)] = &[
    ("red", "Red"),
    ("yellow", "Yellow"),
    ("green", "Green"),
    ("blue", "Blue"),
    ("purple", "Purple"),
];

/// Files that hold their own XMP and share their name with a raw: their `.xmp`, if any, carries
/// the whole file name, and `IMG_1.xmp` is the raw's.
pub(crate) fn e_sviluppata(foto: &Path) -> bool {
    foto.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        [
            "jpg", "jpeg", "png", "tif", "tiff", "heic", "heif", "avif", "jxl", "webp",
        ]
        .iter()
        .any(|x| x.eq_ignore_ascii_case(e))
    })
}

/// The `.xmp` that describes `foto`, if there is one.
#[must_use]
pub fn xmp_di(foto: &Path) -> Option<PathBuf> {
    // The `.xmp` is the photo's: other editors know nothing of its virtual copies.
    if crate::copie::e_copia(foto) {
        return None;
    }
    let nome = foto.to_string_lossy();
    if e_sviluppata(foto) {
        let p = sidecar_path(&nome, SidecarNaming::Full);
        return p.is_file().then_some(p);
    }
    find_sidecar(&nome, SidecarNaming::Stem)
}

/// The marks a photo's XMP states. `None` and empty: it does not say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marchi {
    /// 0 to 5; −1 rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stelle: Option<i8>,
    /// Lightroom's flag: 1 picked, −1 rejected, 0 neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scelta: Option<i8>,
    /// The colour label as its editor names it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etichetta: String,
    /// Keywords.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parole: Vec<String>,
    /// Title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub titolo: String,
    /// Caption.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub didascalia: String,
    /// Where it was taken: latitude and longitude in millionths of a degree. Only what an `.xmp`
    /// states; the camera's own place is not a mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luogo: Option<[i32; 2]>,
}

/// A place as [`Marchi::luogo`] keeps it.
fn milionesimi(q: [f64; 2]) -> [i32; 2] {
    #[allow(clippy::cast_possible_truncation, reason = "at most 180 millions")]
    q.map(|v| (v * 1e6).round() as i32)
}

impl Marchi {
    fn da_xmp(d: &XmpData) -> Self {
        let scelta = d
            .properties
            .get("xmpDM:pick")
            .and_then(|v| v.first()?.trim().parse().ok());
        Self {
            scelta,
            luogo: d
                .metadata
                .gps
                .map(|g| milionesimi([g.latitude, g.longitude])),
            ..Self::da_metadati(&d.metadata)
        }
    }

    fn da_metadati(m: &Metadata) -> Self {
        Self {
            stelle: m.rating,
            scelta: None,
            etichetta: m.label.clone().unwrap_or_default().trim().to_owned(),
            parole: pulite(m.keywords.iter().map(String::as_str)),
            titolo: m.title.as_deref().unwrap_or_default().trim().to_owned(),
            didascalia: m.caption.as_deref().unwrap_or_default().trim().to_owned(),
            luogo: None,
        }
    }

    /// What Kroma writes of `s`.
    fn di(s: &Sidecar) -> Self {
        Self {
            stelle: Some(if s.bandiera == Bandiera::Scartata {
                -1
            } else {
                i8::try_from(s.valutazione.min(5)).unwrap_or(0)
            }),
            scelta: Some(match s.bandiera {
                Bandiera::Nessuna => 0,
                Bandiera::Scelta => 1,
                Bandiera::Scartata => -1,
            }),
            etichetta: ETICHETTE
                .iter()
                .find(|(id, _)| *id == s.etichetta)
                .map_or_else(String::new, |(_, n)| (*n).to_owned()),
            parole: s.parole.clone(),
            titolo: s.titolo.trim().to_owned(),
            didascalia: s.didascalia.trim().to_owned(),
            luogo: s.luogo.map(milionesimi),
        }
    }

    fn bandiera(&self) -> Option<Bandiera> {
        match (self.scelta, self.stelle) {
            (Some(1), _) => Some(Bandiera::Scelta),
            (Some(-1), _) | (None, Some(-1)) => Some(Bandiera::Scartata),
            (Some(_), _) => Some(Bandiera::Nessuna),
            (None, _) => None,
        }
    }
}

/// Our name of a colour label, or "".
fn etichetta_nostra(nome: &str) -> String {
    ETICHETTE
        .iter()
        .find(|(_, n)| n.eq_ignore_ascii_case(nome))
        .map_or_else(String::new, |(id, _)| (*id).to_owned())
}

/// Gives `s` the marks `ora` that another editor changed since `prima`, the ones it took away
/// too. With no `prima`, only what `ora` states.
fn adotta(s: &mut Sidecar, prima: Option<&Marchi>, ora: &Marchi) {
    let vuoti = Marchi::default();
    let p = prima.unwrap_or(&vuoti);
    if ora.bandiera() != p.bandiera() {
        s.bandiera = ora.bandiera().unwrap_or_default();
    }
    // A rejected photo does not say how many stars it has.
    if ora.stelle != p.stelle && ora.stelle != Some(-1) && p.stelle != Some(-1) {
        s.valutazione = ora.stelle.unwrap_or(0).clamp(0, 5).unsigned_abs();
    }
    if ora.etichetta != p.etichetta {
        let nostra = etichetta_nostra(&ora.etichetta);
        if !nostra.is_empty() || prima.is_some() {
            s.etichetta = nostra;
        }
    }
    if ora.parole != p.parole {
        s.parole.clone_from(&ora.parole);
    }
    if ora.titolo != p.titolo {
        s.titolo.clone_from(&ora.titolo);
    }
    if ora.didascalia != p.didascalia {
        s.didascalia.clone_from(&ora.didascalia);
    }
    // One given here before Kroma wrote places in the `.xmp` stays.
    if ora.luogo != p.luogo && !(p.luogo.is_none() && s.luogo.is_some()) {
        s.luogo = ora.luogo.map(|q| q.map(|v| f64::from(v) / 1e6));
    }
}

/// Keywords trimmed, without empty ones or repeats (whatever the case).
pub fn pulite<'a>(parole: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for p in parole.map(str::trim).filter(|p| !p.is_empty()) {
        if !v.iter().any(|x| x.to_lowercase() == p.to_lowercase()) {
            v.push(p.to_owned());
        }
    }
    v
}

fn quando(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The marks other editors read and wrote for `foto`, and the file they are in: its `.xmp`, or
/// the photo itself when it carries them (a JPEG).
fn marchi_di(foto: &Path) -> Option<(PathBuf, Marchi)> {
    if let Some(x) = xmp_di(foto) {
        let t = std::fs::read_to_string(&x).ok()?;
        let d = parse_xmp(t.trim_start_matches('\u{feff}')).ok()?;
        return Some((x, Marchi::da_xmp(&d)));
    }
    if !e_sviluppata(foto) {
        return None;
    }
    let b = testa(foto, 256 << 10)?;
    let dentro = lightcraft_meta::embedded(&b)
        .xmp
        .and_then(|t| parse_xmp(t.trim_start_matches('\u{feff}')).ok());
    let m = match dentro {
        Some(d) => Marchi {
            luogo: None,
            ..Marchi::da_xmp(&d)
        },
        None => Marchi::da_metadati(&lightcraft_meta::extract(&b)),
    };
    Some((foto.to_path_buf(), m))
}

/// What is saved about `foto`: its `.kroma` file, with the marks another editor changed in its
/// XMP since Kroma last saw it; without a `.kroma` file, the marks another editor gave it.
pub fn leggi(foto: &Path) -> Result<Option<Sidecar>, ErroreSidecar> {
    let percorso = sidecar::percorso(foto);
    let nostro = sidecar::leggi(&percorso)?;
    let Some((da, ora)) = marchi_di(foto) else {
        return Ok(nostro);
    };
    let vuoto = Sidecar::nuovo(DevelopSettings::default());
    let mut s = nostro.clone().unwrap_or_else(|| vuoto.clone());
    // Never compared before: the newer of the two files is right.
    if s.xmp.is_some() || nostro.is_none() || quando(&da) > quando(&percorso) {
        let prima = s.xmp.take();
        adotta(&mut s, prima.as_ref(), &ora);
    }
    // Marks nobody made are no file.
    if nostro.is_none() && s == vuoto {
        return Ok(None);
    }
    s.xmp = Some(ora);
    Ok(Some(s))
}

/// The first `n` bytes of a file.
pub(crate) fn testa(p: &Path, n: u64) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    std::fs::File::open(crate::copie::vero(p))
        .ok()?
        .take(n)
        .read_to_end(&mut b)
        .ok()?;
    Some(b)
}

/// Writes the marks of `s` into the `.xmp` of `foto`, keeping everything else in it, and notes
/// them in `s`. Nothing is written when it already says the same, or when there is none and
/// there are no marks. `true` when the file changed.
pub fn scrivi_xmp(foto: &Path, s: &mut Sidecar) -> Result<bool, String> {
    if crate::copie::e_copia(foto) {
        return Ok(false);
    }
    let esistente = xmp_di(foto);
    let prima = match &esistente {
        Some(p) => Some(std::fs::read_to_string(p).map_err(|e| e.to_string())?),
        None => None,
    };
    let (vecchi, gerarchia) = match &prima {
        Some(t) => {
            let d = parse_xmp(t.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
            let g = d.metadata.hierarchical_keywords.clone();
            (Marchi::da_xmp(&d), g)
        }
        None => (Marchi::default(), Vec::new()),
    };
    let nuovi = Marchi::di(s);
    // A label with a name of someone's own is not ours to remove.
    let altrui = !vecchi.etichetta.is_empty() && etichetta_nostra(&vecchi.etichetta).is_empty();
    let uguali = vecchi.stelle.unwrap_or(0) == nuovi.stelle.unwrap_or(0)
        && vecchi.bandiera().unwrap_or_default() == s.bandiera
        && (vecchi.etichetta == nuovi.etichetta || (altrui && nuovi.etichetta.is_empty()))
        && vecchi.parole == nuovi.parole
        && vecchi.titolo == nuovi.titolo
        && vecchi.didascalia == nuovi.didascalia
        && vecchi.luogo == nuovi.luogo;
    if uguali {
        if prima.is_some() {
            s.xmp = Some(vecchi);
        }
        return Ok(false);
    }
    let nuovo = write_xmp(
        &Metadata {
            rating: nuovi.stelle,
            label: Some(nuovi.etichetta.clone()).filter(|e| !e.is_empty()),
            keywords: nuovi.parole.clone(),
            title: Some(nuovi.titolo.clone()).filter(|t| !t.is_empty()),
            caption: Some(nuovi.didascalia.clone()).filter(|t| !t.is_empty()),
            gps: s.luogo.map(|[latitude, longitude]| lightcraft_meta::Gps {
                latitude,
                longitude,
                altitude: None,
            }),
            hierarchical_keywords: gerarchia
                .into_iter()
                .filter(|g| {
                    g.rsplit('|')
                        .next()
                        .is_some_and(|f| s.parole.iter().any(|p| p.eq_ignore_ascii_case(f)))
                })
                .collect(),
            ..Metadata::default()
        },
        None,
    );
    let nuovo = con_bandiera(&nuovo, s.bandiera);
    let testo = match &prima {
        None => nuovo,
        Some(t) => {
            let mut nostri = vec![
                "xmp:Rating",
                "xmpDM:pick",
                "xmpDM:good",
                "dc:subject",
                "dc:title",
                "dc:description",
                "lr:hierarchicalSubject",
            ];
            if !nuovi.etichetta.is_empty() || !altrui {
                nostri.push("xmp:Label");
            }
            if vecchi.luogo != nuovi.luogo {
                // (the height was the other place's)
                nostri.extend([
                    "exif:GPSLatitude",
                    "exif:GPSLongitude",
                    "exif:GPSAltitude",
                    "exif:GPSAltitudeRef",
                ]);
            }
            merge_xmp(
                t.trim_start_matches('\u{feff}'),
                &nuovo,
                MergeRules {
                    owned: &nostri,
                    owned_if_present: &[],
                },
            )
            .map_err(|e| e.to_string())?
        }
    };
    let dove = esistente.unwrap_or_else(|| {
        let naming = if e_sviluppata(foto) {
            SidecarNaming::Full
        } else {
            SidecarNaming::Stem
        };
        sidecar_path(&foto.to_string_lossy(), naming)
    });
    let mut tmp = dove.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, testo).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dove).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    // As they will be read again.
    s.xmp = marchi_di(foto).map(|(_, m)| m);
    Ok(true)
}

/// `xmp` with the flag as Lightroom Classic writes it: `xmpDM:pick`, and `xmpDM:good` when there
/// is one.
fn con_bandiera(xmp: &str, b: Bandiera) -> String {
    let righe = match b {
        Bandiera::Nessuna => "<xmpDM:pick>0</xmpDM:pick>",
        Bandiera::Scelta => "<xmpDM:pick>1</xmpDM:pick>\n   <xmpDM:good>true</xmpDM:good>",
        Bandiera::Scartata => "<xmpDM:pick>-1</xmpDM:pick>\n   <xmpDM:good>false</xmpDM:good>",
    };
    xmp.replacen(
        "<rdf:Description rdf:about=\"\"",
        "<rdf:Description rdf:about=\"\"\n    xmlns:xmpDM=\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\"",
        1,
    )
    .replacen("   <xmp:Rating>", &format!("   {righe}\n   <xmp:Rating>"), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LR: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:lr="http://ns.adobe.com/lightroom/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" xmp:Rating="4" xmp:Label="Red" crs:Exposure2012="+0.70">
<dc:subject><rdf:Bag><rdf:li>mare</rdf:li><rdf:li>Lucia</rdf:li></rdf:Bag></dc:subject>
<lr:hierarchicalSubject><rdf:Bag><rdf:li>Luoghi|mare</rdf:li><rdf:li>Persone|Lucia</rdf:li></rdf:Bag></lr:hierarchicalSubject>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#;

    #[test]
    fn marks_go_to_and_from_lightroom() {
        let d = std::env::temp_dir().join(format!("kroma-segni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        let foto = d.join("IMG_1.CR2");
        let xmp = d.join("IMG_1.xmp");
        std::fs::write(&foto, "raw").expect("write");
        std::fs::write(d.join("IMG_1.JPG"), "jpg").expect("write");
        assert!(leggi(&foto).expect("read").is_none());

        std::fs::write(&xmp, LR).expect("write");
        let mut s = leggi(&foto).expect("read").expect("marks");
        assert_eq!((s.valutazione, s.etichetta.as_str()), (4, "red"));
        assert_eq!(s.parole, ["mare", "Lucia"]);
        assert!(
            leggi(&d.join("IMG_1.JPG")).expect("read").is_none(),
            "the raw's marks are not the JPEG's"
        );
        assert!(
            !scrivi_xmp(&foto, &mut s).expect("same"),
            "nothing to write"
        );

        // Changed in Kroma: the rest of the file stays.
        let mut n = s.clone();
        n.valutazione = 2;
        n.etichetta = "blue".into();
        n.parole = vec!["mare".into(), "estate".into()];
        assert!(scrivi_xmp(&foto, &mut n).expect("write"));
        let t = std::fs::read_to_string(&xmp).expect("read");
        let m = parse_xmp(&t).expect("xmp");
        assert_eq!(m.metadata.rating, Some(2));
        assert_eq!(m.metadata.label.as_deref(), Some("Blue"));
        assert_eq!(m.metadata.keywords, ["mare", "estate"]);
        assert_eq!(m.metadata.hierarchical_keywords, ["Luoghi|mare"]);
        assert_eq!(m.properties["crs:Exposure2012"], ["+0.70"], "edits kept");

        // Rejected keeps the stars in the .kroma file, and -1 in the .xmp.
        n.bandiera = Bandiera::Scartata;
        assert!(scrivi_xmp(&foto, &mut n).expect("write"));
        sidecar::scrivi(&sidecar::percorso(&foto), &n).expect("write");
        let r = leggi(&foto).expect("read").expect("marks");
        assert_eq!((r.valutazione, r.bandiera), (2, Bandiera::Scartata));

        // Lightroom takes the label and the keywords away and picks the photo: so does Kroma,
        // and what changed only here stays.
        let mut nostro = r.clone();
        nostro.valutazione = 5;
        sidecar::scrivi(&sidecar::percorso(&foto), &nostro).expect("write");
        let t = std::fs::read_to_string(&xmp).expect("read");
        assert!(t.contains("<xmpDM:pick>-1</xmpDM:pick>"), "{t}");
        let vuoto = write_xmp(&Metadata::default(), None);
        let t = merge_xmp(
            &t.replace("pick>-1<", "pick>1<"),
            &vuoto,
            MergeRules {
                owned: &["xmp:Label", "dc:subject", "xmp:Rating"],
                owned_if_present: &[],
            },
        )
        .expect("merge");
        std::fs::write(&xmp, t).expect("write");
        let r = leggi(&foto).expect("read").expect("marks");
        assert_eq!(r.bandiera, Bandiera::Scelta);
        assert!(r.etichetta.is_empty() && r.parole.is_empty(), "{r:?}");
        assert_eq!(r.valutazione, 5);

        // A photo with no marks gets no file; with marks, a new one.
        let altra = d.join("IMG_2.CR2");
        let mut v = Sidecar::nuovo(DevelopSettings::default());
        assert!(!scrivi_xmp(&altra, &mut v).expect("nothing"));
        assert!(!d.join("IMG_2.xmp").exists());
        v.parole = vec!["neve".into()];
        assert!(scrivi_xmp(&altra, &mut v).expect("write"));
        assert_eq!(
            leggi(&altra).expect("read").expect("marks").parole,
            ["neve"]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_place_goes_both_ways() {
        let d = std::env::temp_dir().join(format!("kroma-luoghi-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (foto, xmp) = (d.join("a.CR2"), d.join("a.xmp"));
        let mut s = Sidecar::nuovo(DevelopSettings::default());
        s.luogo = Some([41.890_21, -12.492_231]);
        assert!(scrivi_xmp(&foto, &mut s).unwrap());
        sidecar::scrivi(&sidecar::percorso(&foto), &s).unwrap();
        assert!(!scrivi_xmp(&foto, &mut s).unwrap(), "already there");
        assert_eq!(leggi(&foto).unwrap().unwrap().luogo, s.luogo);
        // Moved by another editor.
        let t = std::fs::read_to_string(&xmp).unwrap();
        let da = &t[t.find("41,").unwrap()..][..12];
        std::fs::write(&xmp, t.replace(da, "45,30.000000")).unwrap();
        let mut r = leggi(&foto).unwrap().unwrap();
        assert_eq!(r.luogo, Some([45.5, -12.492_231]));
        // Taken away here.
        r.luogo = None;
        assert!(scrivi_xmp(&foto, &mut r).unwrap());
        assert!(!std::fs::read_to_string(&xmp).unwrap().contains("GPSL"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keywords_are_cleaned() {
        assert_eq!(
            pulite([" mare", "Mare", "", "neve "].into_iter()),
            ["mare", "neve"]
        );
    }

    #[test]
    fn title_and_caption_both_ways() {
        let d = std::env::temp_dir().join(format!("kroma-titoli-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let foto = d.join("a.CR2");
        let mut s = Sidecar::nuovo(DevelopSettings::default());
        s.titolo = "Alba sul lago".into();
        s.didascalia = "Con la <nebbia> & il sole".into();
        assert!(scrivi_xmp(&foto, &mut s).unwrap());
        let r = leggi(&foto).unwrap().unwrap();
        assert_eq!(
            (r.titolo, r.didascalia),
            (s.titolo.clone(), s.didascalia.clone())
        );
        // Taken away here, taken away there.
        sidecar::scrivi(&sidecar::percorso(&foto), &s).unwrap();
        s.titolo.clear();
        assert!(scrivi_xmp(&foto, &mut s).unwrap());
        let t = std::fs::read_to_string(d.join("a.xmp")).unwrap();
        assert!(!t.contains("Alba") && t.contains("nebbia"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
