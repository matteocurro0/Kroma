//! A photo's marks (stars, reject, colour label, keywords) shared with other editors through
//! XMP: read from the `.xmp` beside the photo, or from inside a JPEG, and written back into the
//! `.xmp` without touching anything else it holds.

use crate::DevelopSettings;
use crate::sidecar::{self, Bandiera, ErroreSidecar, Sidecar};
use lightcraft_engine::sidecar::{SidecarNaming, find_sidecar, sidecar_path};
use lightcraft_meta::{MergeRules, Metadata, merge_xmp, parse_xmp, write_xmp};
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
fn e_sviluppata(foto: &Path) -> bool {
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
    let nome = foto.to_string_lossy();
    if e_sviluppata(foto) {
        let p = sidecar_path(&nome, SidecarNaming::Full);
        return p.is_file().then_some(p);
    }
    find_sidecar(&nome, SidecarNaming::Stem)
}

/// Gives `s` the marks `m` states; what it does not say stays.
pub fn adotta(s: &mut Sidecar, m: &Metadata) {
    match m.rating {
        Some(-1) => s.bandiera = Bandiera::Scartata,
        Some(n) => {
            s.valutazione = n.clamp(0, 5).unsigned_abs();
            if s.bandiera == Bandiera::Scartata {
                s.bandiera = Bandiera::Nessuna;
            }
        }
        None => {}
    }
    if let Some((id, _)) = m.label.as_deref().and_then(|l| {
        ETICHETTE
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(l.trim()))
    }) {
        s.etichetta = (*id).into();
    }
    if !m.keywords.is_empty() {
        s.parole = pulite(m.keywords.iter().map(String::as_str));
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

/// What is saved about `foto`: its `.kroma` file, with the marks of its `.xmp` when that is the
/// newer one; without a `.kroma` file, the marks another editor gave it.
pub fn leggi(foto: &Path) -> Result<Option<Sidecar>, ErroreSidecar> {
    let percorso = sidecar::percorso(foto);
    let nostro = sidecar::leggi(&percorso)?;
    let xmp = xmp_di(foto).filter(|x| nostro.is_none() || quando(x) > quando(&percorso));
    let meta = match (&xmp, &nostro) {
        (Some(x), _) => std::fs::read_to_string(x)
            .ok()
            .and_then(|t| parse_xmp(t.trim_start_matches('\u{feff}')).ok())
            .map(|d| d.metadata),
        // A JPEG carries its marks itself, near its start.
        (None, None) if e_sviluppata(foto) => testa(foto, 256 << 10)
            .filter(|b| b.starts_with(&[0xff, 0xd8]))
            .map(|b| lightcraft_meta::extract(&b)),
        _ => None,
    };
    let Some(meta) = meta else {
        return Ok(nostro);
    };
    let vuoto = Sidecar::nuovo(DevelopSettings::default());
    let mut s = nostro.clone().unwrap_or_else(|| vuoto.clone());
    adotta(&mut s, &meta);
    // Marks nobody made are no file.
    Ok(if nostro.is_none() && s == vuoto {
        None
    } else {
        Some(s)
    })
}

/// The first `n` bytes of a file.
pub(crate) fn testa(p: &Path, n: u64) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    std::fs::File::open(p)
        .ok()?
        .take(n)
        .read_to_end(&mut b)
        .ok()?;
    Some(b)
}

/// Writes the marks of `s` into the `.xmp` of `foto`, keeping everything else in it. Nothing is
/// written when it already says the same, or when there is none and there are no marks. `true`
/// when the file changed.
pub fn scrivi_xmp(foto: &Path, s: &Sidecar) -> Result<bool, String> {
    let esistente = xmp_di(foto);
    let prima = match &esistente {
        Some(p) => Some(std::fs::read_to_string(p).map_err(|e| e.to_string())?),
        None => None,
    };
    let vecchi = match &prima {
        Some(t) => {
            parse_xmp(t.trim_start_matches('\u{feff}'))
                .map_err(|e| e.to_string())?
                .metadata
        }
        None => Metadata::default(),
    };
    let voto = if s.bandiera == Bandiera::Scartata {
        -1
    } else {
        i8::try_from(s.valutazione.min(5)).unwrap_or(0)
    };
    let etichetta = ETICHETTE
        .iter()
        .find(|(id, _)| *id == s.etichetta)
        .map(|(_, n)| (*n).to_owned());
    // A label with a name of someone's own is not ours to remove.
    let altrui = vecchi
        .label
        .as_deref()
        .is_some_and(|l| !ETICHETTE.iter().any(|(_, n)| n.eq_ignore_ascii_case(l)));
    let gerarchia: Vec<String> = vecchi
        .hierarchical_keywords
        .iter()
        .filter(|g| {
            g.rsplit('|')
                .next()
                .is_some_and(|f| s.parole.iter().any(|p| p.eq_ignore_ascii_case(f)))
        })
        .cloned()
        .collect();
    let uguali = vecchi.rating.unwrap_or(0) == voto
        && (vecchi.label == etichetta || (altrui && etichetta.is_none()))
        && vecchi.keywords == s.parole;
    if uguali {
        return Ok(false);
    }
    let nuovo = write_xmp(
        &Metadata {
            rating: Some(voto),
            label: etichetta.clone(),
            keywords: s.parole.clone(),
            hierarchical_keywords: gerarchia,
            ..Metadata::default()
        },
        None,
    );
    let testo = match &prima {
        None => nuovo,
        Some(t) => {
            let mut nostri = vec!["xmp:Rating", "dc:subject", "lr:hierarchicalSubject"];
            if etichetta.is_some() || !altrui {
                nostri.push("xmp:Label");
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
    Ok(true)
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
        let s = leggi(&foto).expect("read").expect("marks");
        assert_eq!((s.valutazione, s.etichetta.as_str()), (4, "red"));
        assert_eq!(s.parole, ["mare", "Lucia"]);
        assert!(
            leggi(&d.join("IMG_1.JPG")).expect("read").is_none(),
            "the raw's marks are not the JPEG's"
        );
        assert!(!scrivi_xmp(&foto, &s).expect("same"), "nothing to write");

        // Changed in Kroma: the rest of the file stays.
        let mut n = s.clone();
        n.valutazione = 2;
        n.etichetta = "blue".into();
        n.parole = vec!["mare".into(), "estate".into()];
        assert!(scrivi_xmp(&foto, &n).expect("write"));
        let t = std::fs::read_to_string(&xmp).expect("read");
        let m = parse_xmp(&t).expect("xmp");
        assert_eq!(m.metadata.rating, Some(2));
        assert_eq!(m.metadata.label.as_deref(), Some("Blue"));
        assert_eq!(m.metadata.keywords, ["mare", "estate"]);
        assert_eq!(m.metadata.hierarchical_keywords, ["Luoghi|mare"]);
        assert_eq!(m.properties["crs:Exposure2012"], ["+0.70"], "edits kept");

        // Rejected keeps the stars in the .kroma file, and -1 in the .xmp.
        n.bandiera = Bandiera::Scartata;
        assert!(scrivi_xmp(&foto, &n).expect("write"));
        sidecar::scrivi(&sidecar::percorso(&foto), &n).expect("write");
        let r = leggi(&foto).expect("read").expect("marks");
        assert_eq!((r.valutazione, r.bandiera), (2, Bandiera::Scartata));

        // A photo with no marks gets no file; with marks, a new one.
        let altra = d.join("IMG_2.CR2");
        let mut v = Sidecar::nuovo(DevelopSettings::default());
        assert!(!scrivi_xmp(&altra, &v).expect("nothing"));
        assert!(!d.join("IMG_2.xmp").exists());
        v.parole = vec!["neve".into()];
        assert!(scrivi_xmp(&altra, &v).expect("write"));
        assert_eq!(
            leggi(&altra).expect("read").expect("marks").parole,
            ["neve"]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keywords_are_cleaned() {
        assert_eq!(
            pulite([" mare", "Mare", "", "neve "].into_iter()),
            ["mare", "neve"]
        );
    }
}
