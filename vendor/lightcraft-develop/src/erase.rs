//! Kroma: things erased from the photo. See `KROMA.md`.

use lightcraft_geom::Point;
use serde::{Deserialize, Serialize};

/// Something erased, and filled with what a model imagines behind it. Everything is normalized on
/// the photo as the camera turned it: uncropped, before lens and perspective corrections and
/// before the user's turns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Erase {
    /// What was painted.
    pub strokes: Vec<EraseStroke>,
    /// The object that was touched, whole and closer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seg: Vec<crate::SegMask>,
    /// Which of the possible fillings.
    pub variant: u32,
}

/// A painted line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EraseStroke {
    pub points: Vec<Point>,
    /// Its radius, as a fraction of the long edge.
    pub size: f64,
}
