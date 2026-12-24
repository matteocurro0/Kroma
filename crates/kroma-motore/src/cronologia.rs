//! Unlimited undo and redo: every finished gesture is one step holding the whole settings
//! (they are small), so undoing never has to replay anything.

use crate::DevelopSettings;

/// The steps of one photo's editing.
#[derive(Clone, Debug)]
pub struct Cronologia {
    passi: Vec<DevelopSettings>,
    /// What made each step, when it was not a control (a preset's name…); "" otherwise.
    note: Vec<String>,
    indice: usize,
}

impl Cronologia {
    /// A history starting at `iniziale`.
    #[must_use]
    pub fn nuova(iniziale: DevelopSettings) -> Self {
        Self {
            passi: vec![iniziale],
            note: vec![String::new()],
            indice: 0,
        }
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
}
