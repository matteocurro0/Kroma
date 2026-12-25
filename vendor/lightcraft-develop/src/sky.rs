//! Kroma: another sky. See `KROMA.md`.

use serde::{Deserialize, Serialize};

/// The sky put in place of the photo's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sky {
    /// Its name: one of Kroma's (`@...`), or one of the user's; empty for the photo's own.
    pub image: String,
    /// Up or down, -100..100.
    pub shift: f64,
    /// Larger than it needs to be, 0..100.
    pub scale: f64,
    /// How much of its light the scene takes, 0..100.
    pub light: f64,
    /// Haze towards the horizon, 0..100.
    pub haze: f64,
    pub flip: bool,
}

impl Default for Sky {
    fn default() -> Self {
        Self { image: String::new(), shift: 0.0, scale: 0.0, light: 50.0, haze: 20.0, flip: false }
    }
}

impl Sky {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
