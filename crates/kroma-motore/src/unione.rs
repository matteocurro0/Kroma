//! Two edits of the same photo made apart, put together.
//!
//! Each device starts from what they last agreed on. What only one of them changed is taken from
//! it; masks, spots, layers and keywords added on both are all kept; the steps of both are in
//! the history, one device's after the other's. When both changed the same setting in two ways,
//! the main computer's value shows and the other one is kept beside it in the photo's file
//! ([`Conflitto`]), until the user says which one stays.

use crate::DevelopSettings;
use crate::cronologia::Cronologia;
use crate::sidecar::Sidecar;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The note of the history step that puts two edits together.
pub const NOTA: &str = "@unione";

/// Settings changed in two ways on two devices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Conflitto {
    /// The device whose values the photo has now.
    pub qui: String,
    /// The device with the other values.
    pub altro: String,
    /// What differs.
    pub campi: Vec<Campo>,
}

/// One setting changed in two ways.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Campo {
    /// Its place in the photo's file, a JSON pointer.
    pub posto: String,
    /// The other device's value; none when it took the thing away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub altro: Option<Value>,
}

/// Values that only make sense whole: half of one device's crop and half of the other's is a
/// crop nobody made.
const INTERI: [&str; 11] = [
    "/impostazioni/crop",
    "/impostazioni/wb",
    "/impostazioni/profile",
    "/impostazioni/geometry",
    "/impostazioni/sky",
    "/impostazioni/harmony",
    "/impostazioni/lens_blur",
    "/impostazioni/lensBlur",
    "/impostazioni/negative",
    "/luogo",
    "/conflitto",
];

/// Lists of separate things. The other lists (a curve's points) are one value.
const ELENCHI: [&str; 13] = [
    "/impostazioni/masks",
    "/impostazioni/spots",
    "/impostazioni/erase",
    "/impostazioni/red_eye",
    "/impostazioni/redEye",
    "/impostazioni/layers",
    "/impostazioni/point_colors",
    "/impostazioni/pointColors",
    "/impostazioni/disabled_sections",
    "/impostazioni/disabledSections",
    "/parole",
    "/versioni",
    "/persone",
];

/// What belongs to one device, or is put together in another way.
const FUORI: [&str; 3] = ["cronologia", "xmp", "kroma"];

/// Puts together `base` as changed in `a` and in `b`; where both changed the same, `a` stays and
/// `b`'s value goes in `campi`. `None`: the thing is not there.
fn tre_vie(
    base: Option<&Value>,
    a: Option<&Value>,
    b: Option<&Value>,
    dove: &str,
    campi: &mut Vec<Campo>,
) -> Option<Value> {
    if a == b || base == b {
        return a.cloned();
    }
    if base == a {
        return b.cloned();
    }
    let intero = INTERI.contains(&dove);
    match (a, b) {
        (Some(Value::Object(oa)), Some(Value::Object(ob))) if !intero => {
            let vuoto = Map::new();
            let o = base.and_then(Value::as_object).unwrap_or(&vuoto);
            let mut fuori = Map::new();
            let nuove = ob.keys().filter(|k| !oa.contains_key(*k));
            for k in oa.keys().chain(nuove) {
                let qui = format!("{dove}/{}", k.replace('~', "~0").replace('/', "~1"));
                if let Some(v) = tre_vie(o.get(k), oa.get(k), ob.get(k), &qui, campi) {
                    fuori.insert(k.clone(), v);
                }
            }
            return Some(Value::Object(fuori));
        }
        (Some(Value::Array(la)), Some(Value::Array(lb))) if ELENCHI.contains(&dove) => {
            let vuoto = Vec::new();
            let l = base.and_then(Value::as_array).unwrap_or(&vuoto);
            return Some(Value::Array(elenco(l, la, lb, dove, campi)));
        }
        _ => {}
    }
    campi.push(Campo {
        posto: dove.to_owned(),
        altro: b.cloned(),
    });
    a.cloned()
}

fn elenco(l: &[Value], a: &[Value], b: &[Value], dove: &str, campi: &mut Vec<Campo>) -> Vec<Value> {
    let id = |v: &Value| v.get("id").and_then(Value::as_u64);
    if [l, a, b].iter().all(|l| l.iter().all(|v| id(v).is_some())) && dove.ends_with("masks") {
        let di = |l: &[Value], i: u64| l.iter().find(|v| id(v) == Some(i)).cloned();
        let mut fuori: Vec<Value> = Vec::new();
        let mut massimo = l.iter().chain(a).chain(b).filter_map(id).max().unwrap_or(0);
        let mut nuove = Vec::new();
        for va in a {
            let i = id(va).unwrap_or(0);
            let (vl, vb) = (di(l, i), di(b, i));
            let qui = format!("{dove}/{}", fuori.len());
            // Made apart, with the same number by chance: both stay.
            if vl.is_none()
                && let Some(mut altra) = vb.clone().filter(|v| v != va)
            {
                massimo += 1;
                altra["id"] = massimo.into();
                nuove.push(altra);
                fuori.push(va.clone());
                continue;
            }
            if let Some(v) = tre_vie(vl.as_ref(), Some(va), vb.as_ref(), &qui, campi) {
                fuori.push(v);
            }
        }
        for vb in b {
            let i = id(vb).unwrap_or(0);
            // Taken away in `a`: it stays away unless `b` worked on it since.
            if di(a, i).is_none() && di(l, i).as_ref() != Some(vb) {
                nuove.push(vb.clone());
            }
        }
        fuori.extend(nuove);
        return fuori;
    }
    // The same things in the same places: each one's own settings.
    let tratti = dove.ends_with("layers") || dove.ends_with("olors");
    if tratti && l.len() == a.len() && l.len() == b.len() {
        return (0..a.len())
            .filter_map(|i| {
                let qui = format!("{dove}/{i}");
                tre_vie(l.get(i), a.get(i), b.get(i), &qui, campi)
            })
            .collect();
    }
    // `a`'s, without what `b` took away, and with what `b` added.
    let mut fuori: Vec<Value> = a
        .iter()
        .filter(|v| b.contains(v) || !l.contains(v))
        .cloned()
        .collect();
    for v in b {
        if !l.contains(v) && !fuori.contains(v) {
            fuori.push(v.clone());
        }
    }
    fuori
}

fn valore(s: &Sidecar) -> Option<Value> {
    let mut v = serde_json::to_value(s).ok()?;
    let o = v.as_object_mut()?;
    for k in FUORI {
        o.remove(k);
    }
    Some(v)
}

/// Whether two files say the same of the photo; what each device keeps for itself is left out.
#[must_use]
pub fn uguali(a: &Sidecar, b: &Sidecar) -> bool {
    valore(a) == valore(b)
}

/// Puts `la` (the other device's file) into `qui` (the main computer's), both made from `base`,
/// the last one they agreed on. `nomi` are the two devices'.
#[must_use]
pub fn unisci(base: Option<&Sidecar>, qui: &Sidecar, la: &Sidecar, nomi: [&str; 2]) -> Sidecar {
    let vuota = Sidecar::nuovo(DevelopSettings::default());
    let base = base.unwrap_or(&vuota);
    let (Some(vb), Some(va), Some(vl)) = (valore(base), valore(qui), valore(la)) else {
        return qui.clone();
    };
    let insieme = |la: &Value| {
        let mut campi = Vec::new();
        let v = tre_vie(Some(&vb), Some(&va), Some(la), "", &mut campi);
        (v, campi)
    };
    let (Some(mut v), campi) = insieme(&vl) else {
        return qui.clone();
    };
    v["kroma"] = qui.kroma.max(la.kroma).into();
    let Ok(mut fuori) = serde_json::from_value::<Sidecar>(v) else {
        return qui.clone();
    };
    fuori.xmp.clone_from(&qui.xmp);
    if !campi.is_empty() {
        let c = fuori.conflitto.get_or_insert_with(|| Conflitto {
            qui: nomi[0].to_owned(),
            altro: nomi[1].to_owned(),
            campi: Vec::new(),
        });
        for n in campi.into_iter().filter(|c| c.posto != "/conflitto") {
            c.campi.retain(|v| v.posto != n.posto);
            c.campi.push(n);
        }
    }

    // The history: the main computer's, then the steps the other device made since.
    let mut c = Cronologia::ripresa(qui.cronologia.as_ref(), &qui.impostazioni);
    let sua = Cronologia::ripresa(la.cronologia.as_ref(), &la.impostazioni);
    let vecchia = Cronologia::ripresa(base.cronologia.as_ref(), &base.impostazioni);
    let comuni = sua
        .passi()
        .zip(vecchia.passi())
        .take_while(|(a, b)| a == b)
        .count()
        .min(vecchia.indice() + 1);
    let passi = sua.indice() + 1;
    for (s, nota) in sua.passi().take(passi).skip(comuni) {
        let mut parziale = vl.clone();
        let Ok(i) = serde_json::to_value(s) else {
            break;
        };
        parziale["impostazioni"] = i;
        if let (Some(mut v), _) = insieme(&parziale)
            && let Ok(s) = serde_json::from_value::<DevelopSettings>(v["impostazioni"].take())
        {
            c.registra_con(&s, nota.to_owned());
        }
    }
    c.registra_con(&fuori.impostazioni, NOTA.into());
    fuori.cronologia = c.salvata();
    fuori
}

/// Ends the photo's conflict: for each of its fields, `altri` says whether the other device's
/// value is taken.
pub fn risolvi(s: &mut Sidecar, altri: &[bool]) {
    let Some(c) = s.conflitto.take() else { return };
    let scelti = |i: usize| altri.get(i).copied().unwrap_or(false);
    if !(0..c.campi.len()).any(scelti) {
        return;
    }
    let Ok(mut v) = serde_json::to_value(&*s) else {
        return;
    };
    // From the last one: taking a thing out of a list moves those after it.
    for (_, campo) in c.campi.iter().enumerate().rev().filter(|(i, _)| scelti(*i)) {
        metti(&mut v, campo);
    }
    let Ok(mut n) = serde_json::from_value::<Sidecar>(v) else {
        return;
    };
    let mut storia = Cronologia::ripresa(s.cronologia.as_ref(), &s.impostazioni);
    storia.registra_con(&n.impostazioni, NOTA.into());
    n.cronologia = storia.salvata();
    *s = n;
}

fn metti(v: &mut Value, c: &Campo) -> Option<()> {
    let (padre, nome) = c.posto.rsplit_once('/')?;
    let nome = nome.replace("~1", "/").replace("~0", "~");
    match (v.pointer_mut(padre)?, &c.altro) {
        (Value::Object(o), Some(n)) => {
            o.insert(nome, n.clone());
        }
        (Value::Object(o), None) => {
            o.remove(&nome);
        }
        (Value::Array(l), n) => {
            let i: usize = nome.parse().ok()?;
            match n {
                Some(n) => *l.get_mut(i)? = n.clone(),
                None if i < l.len() => {
                    l.remove(i);
                }
                None => {}
            }
        }
        _ => {}
    }
    Some(())
}

/// The settings with the other device's values, to look at before choosing.
#[must_use]
pub fn con_gli_altri(s: &Sidecar, altri: &[bool]) -> DevelopSettings {
    let mut s = s.clone();
    risolvi(&mut s, altri);
    s.impostazioni
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::maschere::Mask;

    const NOMI: [&str; 2] = ["PC", "Phone"];

    fn passo(s: &mut Sidecar, f: impl FnOnce(&mut DevelopSettings)) {
        let mut c = Cronologia::ripresa(s.cronologia.as_ref(), &s.impostazioni);
        f(&mut s.impostazioni);
        c.registra(&s.impostazioni);
        s.cronologia = c.salvata();
    }

    fn base() -> Sidecar {
        let mut s = Sidecar::nuovo(DevelopSettings::default());
        passo(&mut s, |i| i.light.contrast = 10.0);
        s
    }

    #[test]
    fn different_settings_are_all_kept() {
        let b = base();
        let (mut qui, mut la) = (b.clone(), b.clone());
        passo(&mut qui, |i| i.light.exposure = 1.0);
        qui.parole = vec!["mare".into()];
        passo(&mut la, |i| i.light.shadows = 40.0);
        passo(&mut la, |i| i.effects.clarity = 20.0);
        la.valutazione = 4;
        la.parole = vec!["sole".into()];
        let u = unisci(Some(&b), &qui, &la, NOMI);
        assert!(u.conflitto.is_none());
        assert_eq!(u.impostazioni.light.exposure, 1.0);
        assert_eq!(u.impostazioni.light.shadows, 40.0);
        assert_eq!(u.impostazioni.effects.clarity, 20.0);
        assert_eq!(u.impostazioni.light.contrast, 10.0);
        assert_eq!(u.valutazione, 4);
        assert_eq!(u.parole, ["mare", "sole"]);
        // Undoing goes back through the steps of both.
        let mut c = Cronologia::ripresa(u.cronologia.as_ref(), &u.impostazioni);
        assert_eq!(c.passi().len(), 5);
        assert_eq!(c.annulla().expect("step").effects.clarity, 0.0);
        let s = c.annulla().expect("step").clone();
        assert_eq!((s.light.shadows, s.light.exposure), (0.0, 1.0));
    }

    #[test]
    fn the_same_setting_changed_twice_waits_for_the_user() {
        let b = base();
        let (mut qui, mut la) = (b.clone(), b.clone());
        passo(&mut qui, |i| i.light.exposure = 1.0);
        passo(&mut la, |i| {
            i.light.exposure = -1.0;
            i.light.whites = 5.0;
        });
        let u = unisci(Some(&b), &qui, &la, NOMI);
        assert_eq!(u.impostazioni.light.exposure, 1.0);
        assert_eq!(u.impostazioni.light.whites, 5.0);
        let c = u.conflitto.clone().expect("conflict");
        assert_eq!((c.qui.as_str(), c.altro.as_str()), ("PC", "Phone"));
        assert_eq!(c.campi.len(), 1);
        assert_eq!(c.campi[0].posto, "/impostazioni/light/exposure");
        assert_eq!(con_gli_altri(&u, &[true]).light.exposure, -1.0);
        let (mut mia, mut sua) = (u.clone(), u.clone());
        risolvi(&mut mia, &[false]);
        risolvi(&mut sua, &[true]);
        assert_eq!(mia.impostazioni, u.impostazioni);
        assert_eq!(sua.impostazioni.light.exposure, -1.0);
        assert_eq!(sua.impostazioni.light.whites, 5.0);
        assert!(mia.conflitto.is_none() && sua.conflitto.is_none());
        // Solved on one device, it is solved on the other.
        let v = unisci(Some(&u), &u, &sua, NOMI);
        assert!(v.conflitto.is_none());
        assert_eq!(v.impostazioni.light.exposure, -1.0);
        // The same change on both is no conflict.
        assert!(unisci(Some(&b), &qui, &qui, NOMI).conflitto.is_none());
    }

    #[test]
    fn a_crop_is_never_half_of_each() {
        let b = base();
        let (mut qui, mut la) = (b.clone(), b.clone());
        passo(&mut qui, |i| i.crop.geometry.angle = 2.0);
        passo(&mut la, |i| i.crop.geometry.rect.x0 = 0.2);
        let u = unisci(Some(&b), &qui, &la, NOMI);
        assert_eq!(u.impostazioni.crop, qui.impostazioni.crop);
        assert_eq!(u.conflitto.as_ref().expect("conflict").campi.len(), 1);
        assert_eq!(con_gli_altri(&u, &[true]).crop, la.impostazioni.crop);
    }

    #[test]
    fn masks_made_apart_both_stay() {
        let mut b = base();
        let nuova = |id, nome: &str| Mask {
            id,
            name: nome.into(),
            ..Mask::default()
        };
        passo(&mut b, |i| i.masks.push(nuova(1, "cielo")));
        let (mut qui, mut la) = (b.clone(), b.clone());
        passo(&mut qui, |i| {
            i.masks[0].adjust.exposure = 0.5;
            i.masks.push(nuova(2, "viso"));
        });
        passo(&mut la, |i| {
            i.masks[0].adjust.contrast = 9.0;
            i.masks.push(nuova(2, "mare"));
        });
        let u = unisci(Some(&b), &qui, &la, NOMI);
        assert!(u.conflitto.is_none(), "{:?}", u.conflitto);
        let m = &u.impostazioni.masks;
        assert_eq!(
            m.iter()
                .map(|m| (m.id, m.name.as_str()))
                .collect::<Vec<_>>(),
            [(1, "cielo"), (2, "viso"), (3, "mare")]
        );
        assert_eq!((m[0].adjust.exposure, m[0].adjust.contrast), (0.5, 9.0));
        // Taken away on one device and not touched on the other: gone.
        let mut via = b.clone();
        passo(&mut via, |i| i.masks.clear());
        let u = unisci(Some(&b), &via, &b, NOMI);
        assert!(u.impostazioni.masks.is_empty());
        // Taken away here, worked on there: the work stays.
        let u = unisci(Some(&b), &via, &la, NOMI);
        assert_eq!(u.impostazioni.masks.len(), 2);
    }

    #[test]
    fn a_first_meeting_has_no_base() {
        let (mut qui, mut la) = (base(), base());
        passo(&mut qui, |i| i.light.blacks = 3.0);
        passo(&mut la, |i| i.light.whites = 4.0);
        let u = unisci(None, &qui, &la, NOMI);
        let l = &u.impostazioni.light;
        assert_eq!((l.blacks, l.whites, l.contrast), (3.0, 4.0, 10.0));
        assert!(uguali(&u, &u.clone()) && !uguali(&u, &qui));
    }
}
