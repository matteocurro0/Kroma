//! Kroma: pictures laid over the photo. See `KROMA.md`.

use serde::{Deserialize, Serialize};

/// How a layer mixes with what is under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blend {
    #[default]
    Normal,
    Screen,
    Multiply,
    Overlay,
    SoftLight,
    Add,
}

/// A picture over the photo. Its place is on the photo as it is turned, uncropped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    /// Its name: one of Kroma's (`@...`), or one of the user's.
    pub image: String,
    pub blend: Blend,
    /// 0..100.
    pub opacity: f64,
    /// Where its middle is, 0..1 of the photo.
    pub x: f64,
    pub y: f64,
    /// 100 just covers the photo.
    pub size: f64,
    /// Degrees, clockwise.
    pub angle: f64,
    pub flip: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Self { image: String::new(), blend: Blend::Normal, opacity: 100.0, x: 0.5, y: 0.5, size: 100.0, angle: 0.0, flip: false }
    }
}
