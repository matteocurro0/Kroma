//! Unlimited undo and redo: every finished gesture is one step holding the whole settings
//! (they are small), so undoing never has to replay anything.

use crate::DevelopSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How many steps a file keeps, and how many bytes they may take: the oldest go first.
const PASSI: usize = 1000;
const PESO: usize = 400_000;

/// A step as the `.kroma` file keeps it: only what changed from the one before (the first one,
/// from the default settings).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PassoSalvato {
    /// What made it, when it was not a control.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nota: String,
    /// `[place]` was taken away, `[place, value]` was set. A place is a JSON pointer.
    pub cambi: Vec<Vec<Value>>,
}

/// A history as the `.kroma` file keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Salvata {
    /// The step shown.
    pub indice: usize,
    /// The steps, from the oldest.
    pub passi: Vec<PassoSalvato>,
}

/// Writes in `fuori` what turns `a` into `b`.
fn confronta(a: &Value, b: &Value, dove: &str, fuori: &mut Vec<Vec<Value>>) {
    match (a, b) {
        _ if a == b => {}
        (Value::Object(a), Value::Object(b)) => {
            let posto = |k: &str| format!("{dove}/{}", k.replace('~', "~0").replace('/', "~1"));
            for k in a.keys().filter(|k| !b.contains_key(*k)) {
                fuori.push(vec![posto(k).into()]);
            }
            for (k, v) in b {
                match a.get(k) {
                    Some(prima) => confronta(prima, v, &posto(k), fuori),
                    None => fuori.push(vec![posto(k).into(), v.clone()]),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for i in (b.len()..a.len()).rev() {
                fuori.push(vec![format!("{dove}/{i}").into()]);
            }
            for (i, v) in b.iter().enumerate() {
                let posto = format!("{dove}/{i}");
                match a.get(i) {
                    Some(prima) => confronta(prima, v, &posto, fuori),
                    None => fuori.push(vec![posto.into(), v.clone()]),
                }
            }
        }
        _ => fuori.push(vec![dove.into(), b.clone()]),
    }
}

/// The lists drawn on the photo itself: another photo has its own.
const DELLA_FOTO: [&str; 3] = ["/masks", "/spots", "/erase"];

/// What changed from `prima` to `dopo` on one photo, made on another one with settings `su`:
/// what did not change stays its own. Lists change whole; masks and spots only when `su` had
/// the same ones as `prima`.
#[must_use]
pub fn trasferisci(
    prima: &DevelopSettings,
    dopo: &DevelopSettings,
    su: &DevelopSettings,
) -> DevelopSettings {
    fn copia(prima: &Value, dopo: &Value, su: &mut Value, dove: &str) {
        match (prima, dopo) {
            _ if prima == dopo => {}
            (Value::Object(a), Value::Object(b)) if su.is_object() => {
                let Some(o) = su.as_object_mut() else { return };
                for k in a.keys().filter(|k| !b.contains_key(*k)) {
                    if !DELLA_FOTO.contains(&dove) || o.get(k) == a.get(k) {
                        o.remove(k);
                    }
                }
                for (k, v) in b {
                    let dove = format!("{dove}/{k}");
                    match (a.get(k), o.get_mut(k)) {
                        (Some(prima), Some(s)) => copia(prima, v, s, &dove),
                        (None, Some(s)) if DELLA_FOTO.contains(&dove.as_str()) && s != v => {}
                        _ => {
                            o.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            _ if DELLA_FOTO.contains(&dove) && su != prima => {}
            _ => *su = dopo.clone(),
        }
    }
    // The masks apart: what they were found as differs from photo to photo, and is not a change.
    let resto = |s: &DevelopSettings| {
        let mut s = s.clone();
        s.masks.clear();
        serde_json::to_value(s)
    };
    let (Ok(a), Ok(b), Ok(mut s)) = (resto(prima), resto(dopo), resto(su)) else {
        return su.clone();
    };
    copia(&a, &b, &mut s, "");
    let Ok(mut r) = serde_json::from_value::<DevelopSettings>(s) else {
        return su.clone();
    };
    r.masks.clone_from(&su.masks);
    // The lines are each photo's own: worked out again when it is developed.
    if r.geometry.upright != su.geometry.upright {
        r.geometry.upright_transform = None;
    }
    if prima.masks != dopo.masks && senza_griglie(&prima.masks) == senza_griglie(&su.masks) {
        r.masks.clone_from(&dopo.masks);
        // A part that did not change keeps what was found on its own photo.
        let sue = || su.masks.iter().flat_map(|m| &m.components);
        let vecchie = || prima.masks.iter().flat_map(|m| &m.components);
        for c in r.masks.iter_mut().flat_map(|m| &mut m.components) {
            if let Some((_, sua)) = vecchie().zip(sue()).find(|(v, _)| v.shape == c.shape) {
                c.shape.clone_from(&sua.shape);
            }
        }
    }
    r
}

/// The masks without the grids of what was found.
fn senza_griglie(m: &[crate::develop::Mask]) -> Vec<crate::develop::Mask> {
    use crate::develop::MaskShape::{Object, Prompt};
    let mut m = m.to_vec();
    for c in m.iter_mut().flat_map(|m| &mut m.components) {
        if let Prompt { seg, detail, .. } | Object { seg, detail, .. } = &mut c.shape {
            *seg = None;
            detail.clear();
        }
    }
    m
}

/// Makes one change of a [`PassoSalvato`]; `None` when it does not fit `v`.
fn applica(v: &mut Value, cambio: &[Value]) -> Option<()> {
    let dove = cambio.first()?.as_str()?;
    if dove.is_empty() {
        *v = cambio.get(1)?.clone();
        return Some(());
    }
    let (padre, nome) = dove.rsplit_once('/')?;
    let nome = nome.replace("~1", "/").replace("~0", "~");
    match (v.pointer_mut(padre)?, cambio.get(1)) {
        (Value::Object(o), Some(n)) => {
            o.insert(nome, n.clone());
        }
        (Value::Object(o), None) => {
            o.remove(&nome)?;
        }
        (Value::Array(l), n) => {
            let i: usize = nome.parse().ok()?;
            match n {
                Some(n) if i == l.len() => l.push(n.clone()),
                Some(n) => *l.get_mut(i)? = n.clone(),
                None if i < l.len() => {
                    l.remove(i);
                }
                None => return None,
            }
        }
        _ => return None,
    }
    Some(())
}

/// The step that leads from `a` to `b`.
fn passo(a: &DevelopSettings, b: &DevelopSettings, nota: &str) -> PassoSalvato {
    let mut cambi = Vec::new();
    if let (Ok(a), Ok(b)) = (serde_json::to_value(a), serde_json::to_value(b)) {
        confronta(&a, &b, "", &mut cambi);
    }
    PassoSalvato {
        nota: nota.to_owned(),
        cambi,
    }
}

/// The steps of one photo's editing.
#[derive(Clone, Debug)]
pub struct Cronologia {
    passi: Vec<DevelopSettings>,
    /// What made each step, when it was not a control (a preset's name…); "" otherwise.
    note: Vec<String>,
    /// The same steps as the file keeps them.
    salvati: Vec<PassoSalvato>,
    indice: usize,
}

impl Cronologia {
    /// A history starting at `iniziale`.
    #[must_use]
    pub fn nuova(iniziale: DevelopSettings) -> Self {
        Self {
            salvati: vec![passo(&DevelopSettings::default(), &iniziale, "")],
            passi: vec![iniziale],
            note: vec![String::new()],
            indice: 0,
        }
    }

    /// The history of a photo opened again: the steps its file kept, ending at `attuale`. When
    /// the settings were changed elsewhere since (or the steps are damaged), that is a step too.
    #[must_use]
    pub fn ripresa(salvata: Option<&Salvata>, attuale: &DevelopSettings) -> Self {
        let letta = salvata.and_then(|s| {
            let mut v = serde_json::to_value(DevelopSettings::default()).ok()?;
            let mut passi = Vec::with_capacity(s.passi.len());
            for p in &s.passi {
                for c in &p.cambi {
                    applica(&mut v, c)?;
                }
                passi.push(serde_json::from_value(v.clone()).ok()?);
            }
            (s.indice < passi.len()).then(|| Self {
                note: s.passi.iter().map(|p| p.nota.clone()).collect(),
                salvati: s.passi.clone(),
                passi,
                indice: s.indice,
            })
        });
        let mut c = letta.unwrap_or_else(|| Self::nuova(attuale.clone()));
        c.registra(attuale);
        c
    }

    /// The history as the file keeps it: the newest steps, as many as fit. `None` when there is
    /// nothing to go back to.
    #[must_use]
    pub fn salvata(&self) -> Option<Salvata> {
        if self.passi.len() < 2 {
            return None;
        }
        let mut peso = 0;
        let mut da = self.salvati.len();
        while da > 0 && self.salvati.len() - da < PASSI {
            peso += serde_json::to_string(&self.salvati[da - 1]).map_or(0, |t| t.len());
            // The step shown is always kept.
            if peso > PESO && da <= self.indice {
                break;
            }
            da -= 1;
        }
        let da = da.min(self.indice);
        let mut passi = self.salvati[da..].to_vec();
        if da > 0 {
            passi[0] = passo(&DevelopSettings::default(), &self.passi[da], &self.note[da]);
        }
        Some(Salvata {
            indice: self.indice - da,
            passi,
        })
    }

    /// The settings at the current step.
    #[must_use]
    pub fn attuale(&self) -> &DevelopSettings {
        &self.passi[self.indice]
    }

    /// Records `s` as a new step if it differs from the current one; the steps that could be
    /// redone are dropped. `true` when a step was added.
    pub fn registra(&mut self, s: &DevelopSettings) -> bool {
        self.registra_con(s, String::new())
    }

    /// [`Cronologia::registra`], with what made the step.
    pub fn registra_con(&mut self, s: &DevelopSettings, nota: String) -> bool {
        if s == self.attuale() {
            return false;
        }
        let nuovo = passo(self.attuale(), s, &nota);
        self.salvati.truncate(self.indice + 1);
        self.salvati.push(nuovo);
        self.passi.truncate(self.indice + 1);
        self.passi.push(s.clone());
        self.note.truncate(self.indice + 1);
        self.note.push(nota);
        self.indice += 1;
        true
    }

    /// Goes back one step.
    pub fn annulla(&mut self) -> Option<&DevelopSettings> {
        if self.indice == 0 {
            return None;
        }
        self.indice -= 1;
        Some(self.attuale())
    }

    /// Goes forward one step.
    pub fn ripristina(&mut self) -> Option<&DevelopSettings> {
        if self.indice + 1 >= self.passi.len() {
            return None;
        }
        self.indice += 1;
        Some(self.attuale())
    }

    /// Every step, from the photo as it was opened, with what made it.
    pub fn passi(&self) -> impl ExactSizeIterator<Item = (&DevelopSettings, &str)> {
        self.passi.iter().zip(self.note.iter().map(String::as_str))
    }

    /// The step shown.
    #[must_use]
    pub fn indice(&self) -> usize {
        self.indice
    }

    /// Goes to step `i`; the others stay.
    pub fn vai(&mut self, i: usize) -> Option<&DevelopSettings> {
        if i >= self.passi.len() || i == self.indice {
            return None;
        }
        self.indice = i;
        Some(self.attuale())
    }

    /// Whether [`Cronologia::annulla`] would do something.
    #[must_use]
    pub fn puo_annullare(&self) -> bool {
        self.indice > 0
    }

    /// Whether [`Cronologia::ripristina`] would do something.
    #[must_use]
    pub fn puo_ripristinare(&self) -> bool {
        self.indice + 1 < self.passi.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_branching() {
        let base = DevelopSettings::default();
        let mut c = Cronologia::nuova(base.clone());
        assert!(!c.puo_annullare() && !c.puo_ripristinare());
        let mut a = base.clone();
        a.light.exposure = 1.0;
        let mut b = a.clone();
        b.light.contrast = 20.0;
        assert!(c.registra(&a) && c.registra(&b));
        assert!(!c.registra(&b), "same settings are not a step");
        assert_eq!(c.vai(0), Some(&base));
        assert_eq!(c.vai(0), None, "already there");
        assert_eq!(c.vai(3), None);
        assert_eq!(c.vai(2), Some(&b), "the later steps are still there");
        assert_eq!(c.annulla(), Some(&a));
        assert_eq!(c.annulla(), Some(&base));
        assert_eq!(c.annulla(), None);
        assert_eq!(c.ripristina(), Some(&a));
        // A new edit after undoing drops the redo branch.
        let mut d = a.clone();
        d.light.shadows = 30.0;
        assert!(c.registra(&d));
        assert!(!c.puo_ripristinare());
        assert_eq!(c.annulla(), Some(&a));
    }

    #[test]
    fn a_history_survives_the_file() {
        use crate::sidecar::Sidecar;
        let mut c = Cronologia::nuova(DevelopSettings::default());
        assert!(c.salvata().is_none());
        let mut s = DevelopSettings::default();
        for k in 1..6 {
            s.light.exposure = f64::from(k) * 0.13;
            c.registra(&s);
        }
        s.curve.master = [0.0, 0.3, 1.0]
            .map(|x| lightcraft_geom::Point { x, y: x * 0.9 })
            .to_vec();
        c.registra_con(&s, "Un preset".into());
        s.curve.master.remove(1);
        c.registra(&s);
        c.vai(4);
        let mut f = Sidecar::nuovo(c.attuale().clone());
        f.cronologia = c.salvata();
        let t = serde_json::to_string(&f).expect("json");
        let f: Sidecar = serde_json::from_str(&t).expect("json");
        let mut r = Cronologia::ripresa(f.cronologia.as_ref(), &f.impostazioni);
        assert_eq!(r.indice(), 4);
        assert_eq!(r.passi, c.passi);
        assert_eq!(r.note, c.note);
        assert_eq!(r.vai(7), Some(&s), "redo is there too");

        // Changed elsewhere meanwhile: a step more, the old ones are kept.
        let mut fuori = s.clone();
        fuori.light.contrast = 9.0;
        let r = Cronologia::ripresa(c.salvata().as_ref(), &fuori);
        assert_eq!((r.indice(), r.attuale()), (5, &fuori));
        // Damaged steps are no reason to lose the edit.
        let mut rotta = c.salvata().expect("steps");
        rotta.passi[2].cambi = vec![vec!["/non/esiste".into(), 1.into()]];
        assert_eq!(Cronologia::ripresa(Some(&rotta), &fuori).passi.len(), 1);
    }

    #[test]
    fn a_change_goes_to_another_photo_alone() {
        let prima = DevelopSettings::default();
        let mut dopo = prima.clone();
        dopo.light.exposure = 0.7;
        dopo.curve.master = [0.0, 0.4, 1.0]
            .map(|x| lightcraft_geom::Point { x, y: x })
            .to_vec();
        dopo.spots
            .push(serde_json::from_str("{}").unwrap_or_default());
        let mut su = prima.clone();
        su.light.contrast = 12.0;
        su.light.exposure = -1.0;
        let r = trasferisci(&prima, &dopo, &su);
        assert_eq!((r.light.exposure, r.light.contrast), (0.7, 12.0));
        assert_eq!(r.curve, dopo.curve);
        assert_eq!(r.spots.len(), 1);
        // Spots of its own are not replaced.
        su.spots = vec![dopo.spots[0].clone(), dopo.spots[0].clone()];
        assert_eq!(trasferisci(&prima, &dopo, &su).spots.len(), 2);
    }

    #[test]
    fn a_found_mask_keeps_its_own_grid_on_each_photo() {
        use crate::develop::{MaskShape, SegMask};
        let trovata = |v: f32| MaskShape::Prompt {
            text: "sky".into(),
            seg: Some(SegMask::from_logits(8, &[v; 64])),
            detail: Vec::new(),
            edge: 0.0,
        };
        let con = |v| {
            let mut s = DevelopSettings::default();
            crate::maschere::aggiungi(&mut s, trovata(v));
            s
        };
        let (prima, su) = (con(5.0), con(-5.0));
        let mut dopo = prima.clone();
        dopo.masks[0].adjust.exposure = 1.0;
        let r = trasferisci(&prima, &dopo, &su);
        assert_eq!(r.masks[0].adjust.exposure, 1.0);
        assert_eq!(r.masks[0].components, su.masks[0].components);
        // New on the first photo: still to be found on the other.
        let r = trasferisci(
            &DevelopSettings::default(),
            &dopo,
            &DevelopSettings::default(),
        );
        assert!(crate::intelligenti::da_ritrovare(
            &r,
            &DevelopSettings::default()
        ));
        assert!(!crate::intelligenti::da_ritrovare(&r, &dopo));
    }

    #[test]
    fn a_long_history_keeps_its_newest_steps() {
        let mut c = Cronologia::nuova(DevelopSettings::default());
        let mut s = DevelopSettings::default();
        for k in 0..1500 {
            s.light.exposure = f64::from(k % 7) * 0.1 + 0.05;
            s.light.contrast = f64::from(k % 90);
            c.registra(&s);
        }
        let salvata = c.salvata().expect("steps");
        assert_eq!(salvata.passi.len(), PASSI);
        let r = Cronologia::ripresa(Some(&salvata), &s);
        assert_eq!((r.passi.len(), r.attuale()), (PASSI, &s));
    }
}
