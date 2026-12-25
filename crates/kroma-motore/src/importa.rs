//! Presets from other editors: Lightroom's `.xmp` and `.lrtemplate`, photos that carry their
//! edits ("DNG presets"), Luminar looks, LightCraft's own files, and zips or folders of these.
//! What a preset asks for and Kroma has no counterpart for is told, never dropped in silence.

use crate::preset::Preset;
use lightcraft_engine::preset_import::{group_from_dir, read_presets};
use lightcraft_engine::presets::expand_preset_paths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The extensions of the files presets are read from.
pub const ESTENSIONI: &[&str] = &[
    "xmp",
    "lrtemplate",
    "zip",
    "dng",
    "lmp",
    "mplumpack",
    "lcpreset",
];

/// Lightroom's basic profiles and the ones that stand in for them.
const PROFILI: &[(&str, &str)] = &[
    ("adobe color", "lc.color"),
    ("adobe neutral", "lc.neutral"),
    ("adobe vivid", "lc.vivid"),
    ("adobe landscape", "lc.landscape"),
    ("adobe portrait", "lc.portrait"),
    ("adobe monochrome", "lc.mono"),
];

/// What came out of an import.
#[derive(Clone, Debug, Default)]
pub struct Importati {
    /// The presets read.
    pub preset: Vec<Preset>,
    /// Settings without a counterpart, each with the names of the presets that use it.
    pub mancanti: BTreeMap<String, Vec<String>>,
    /// Files that could not be read, and why.
    pub falliti: Vec<(String, String)>,
}

/// Whether `path` may hold presets, by its extension.
#[must_use]
pub fn e_preset(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ESTENSIONI.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Reads the presets of `percorsi`, files and folders (with what is inside them).
#[must_use]
pub fn leggi(percorsi: &[PathBuf]) -> Importati {
    let mut esito = Importati::default();
    for radice in percorsi {
        let testo = radice.to_string_lossy().into_owned();
        for file in expand_preset_paths(&[testo]) {
            let path = Path::new(&file);
            let nome = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            // The group: the folder's name inside what was chosen, else of what was chosen.
            let gruppo = path
                .parent()
                .filter(|_| radice.is_dir())
                .and_then(|p| group_from_dir(&p.to_string_lossy()));
            let letti = std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|b| read_presets(&nome, &b, gruppo));
            match letti {
                Ok(v) => {
                    for i in v {
                        aggiungi(&mut esito, i.preset, i.unmapped);
                    }
                }
                // A photo's own sidecar in the folder is no preset, nor worth a complaint.
                Err(_) if radice.is_dir() && sidecar_di_foto(path) => {}
                Err(e) => esito.falliti.push((nome, e)),
            }
        }
    }
    esito
}

/// Whether the `.xmp` at `path` stands beside a photo of the same name.
fn sidecar_di_foto(path: &Path) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    path.file_stem().is_some_and(|s| {
        std::fs::read_dir(dir).is_ok_and(|d| {
            d.filter_map(Result::ok).any(|e| {
                let p = e.path();
                p != path && p.file_stem() == Some(s) && !e_preset(&p)
            })
        })
    })
}

fn aggiungi(esito: &mut Importati, mut p: Preset, mancanti: Vec<String>) {
    let mut mancanti = mancanti;
    // A creative profile by name: one of ours if it is Lightroom's basic one, else it is missing.
    if let Some(o) = p.settings.as_object_mut()
        && let Some(look) = o.get("profile").and_then(|v| v.get("look")).cloned()
    {
        o.remove("profile");
        // Told by its name below, or not missing at all.
        mancanti.retain(|m| m != "Look");
        let nome = look.get("name").and_then(|n| n.as_str()).unwrap_or("?");
        match PROFILI.iter().find(|(n, _)| n.eq_ignore_ascii_case(nome)) {
            Some((_, id)) => {
                let quanto = look.get("amount").cloned().unwrap_or_else(|| 100.into());
                o.insert(
                    "profile".into(),
                    serde_json::json!({"id": id, "amount": quanto}),
                );
            }
            None => match crate::miei_profili::elenco()
                .iter()
                .find(|p| p.nome.eq_ignore_ascii_case(nome))
            {
                // A profile of the user's by that name.
                Some(p) => {
                    let quanto = look.get("amount").cloned().unwrap_or_else(|| 100.into());
                    o.insert(
                        "profile".into(),
                        serde_json::json!({"id": p.id, "amount": quanto}),
                    );
                }
                None => mancanti.push(format!("Look: {nome}")),
            },
        }
    }
    for m in mancanti {
        let nomi = esito.mancanti.entry(m).or_default();
        if !nomi.contains(&p.name) {
            nomi.push(p.name.clone());
        }
    }
    // Read again, the newer one stands.
    esito.preset.retain(|x| x.id != p.id);
    p.builtin = false;
    esito.preset.push(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    const XMP: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" crs:PresetType="Normal" crs:UUID="UUID"
 crs:Exposure2012="+0.50" crs:Highlights2012="-40" crs:Shadows2012="+35" crs:Vibrance="+20"
 crs:ColorGradeMidtoneHue="210" crs:ColorGradeMidtoneSat="12" crs:CameraProfile="Camera Faithful">
<crs:Name><rdf:Alt><rdf:li xml:lang="x-default">NOME</rdf:li></rdf:Alt></crs:Name>
<crs:Look><rdf:Description crs:Name="PROFILO" crs:Amount="0.8"/></crs:Look>
</rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    fn lightroom_presets_come_in_and_what_is_missing_is_told() {
        let d = std::env::temp_dir().join(format!("kroma-importa-{}", std::process::id()));
        let dentro = d.join("Viaggi");
        std::fs::create_dir_all(&dentro).expect("dir");
        let scrivi = |f: &str, nome: &str, profilo: &str| {
            std::fs::write(
                dentro.join(f),
                XMP.replace("UUID=\"UUID\"", &format!("UUID=\"{nome}\""))
                    .replace("NOME", nome)
                    .replace("PROFILO", profilo),
            )
            .expect("write");
        };
        scrivi("a.xmp", "Mare", "Adobe Vivid");
        scrivi("b.xmp", "Neve", "Vintage 04");
        std::fs::write(dentro.join("rotto.xmp"), "not xmp").expect("write");
        // A photo's own sidecar.
        std::fs::write(dentro.join("IMG.CR2"), "x").expect("write");
        std::fs::write(dentro.join("IMG.xmp"), "x").expect("write");

        let e = leggi(std::slice::from_ref(&d));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(e.preset.len(), 2, "{e:?}");
        let mare = e.preset.iter().find(|p| p.name == "Mare").expect("Mare");
        assert_eq!(mare.group, "Viaggi");
        let s = mare.apply(&crate::DevelopSettings::default(), 1.0);
        assert_eq!(s.light.exposure, 0.5);
        assert_eq!(s.light.highlights, -40.0);
        assert_eq!(s.light.shadows, 35.0);
        assert_eq!(s.color.vibrance, 20.0);
        assert_eq!(s.grading.midtones.hue, 210.0);
        assert_eq!(s.profile.id, "lc.vivid");
        assert_eq!(e.mancanti["Look: Vintage 04"], ["Neve"]);
        assert!(!e.mancanti.contains_key("Look"));
        assert_eq!(e.mancanti["CameraProfile"].len(), 2);
        assert_eq!(e.falliti.len(), 1, "{:?}", e.falliti);
        assert_eq!(e.falliti[0].0, "rotto.xmp");
    }
}
