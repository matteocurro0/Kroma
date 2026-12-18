//! Unlimited undo and redo: every finished gesture is one step holding the whole settings
//! (they are small), so undoing never has to replay anything.

use crate::DevelopSettings;

/// The steps of one photo's editing.
#[derive(Clone, Debug)]
pub struct Cronologia {
    passi: Vec<DevelopSettings>,
    indice: usize,
}

impl Cronologia {
    /// A history starting at `iniziale`.
    #[must_use]
    pub fn nuova(iniziale: DevelopSettings) -> Self {
        Self {
            passi: vec![iniziale],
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
        if s == self.attuale() {
            return false;
        }
        self.passi.truncate(self.indice + 1);
        self.passi.push(s.clone());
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
