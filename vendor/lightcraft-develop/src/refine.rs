//! Kroma: finer controls than LightCraft's own. See `KROMA.md`.

use serde::{Deserialize, Serialize};

fn part(v: f64, min: f64, max: f64) -> f32 {
    if v.is_finite() { (v.clamp(min, max) / 100.0) as f32 } else { 0.0 }
}

/// What goes with the detail of the whole photo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refine {
    /// Colour patterns on fabrics and fences taken away, 0..100.
    pub moire: f64,
    /// How much sharpening is kept from drawing light and dark lines along edges, 0..100.
    pub halo_guard: f64,
}

impl Refine {
    /// Whether nothing was touched.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Its values as they are rendered, 0..1.
    pub fn sane(&self) -> [f32; 2] {
        [part(self.moire, 0.0, 100.0), part(self.halo_guard, 0.0, 100.0)]
    }
}

/// The dynamic range, in three zones each on its own: above 0 a zone opens and shows its detail,
/// below it closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zones {
    /// -100..100 each.
    pub shadows: f64,
    pub midtones: f64,
    pub highlights: f64,
}

impl Zones {
    /// Whether nothing was touched.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Its values as they are rendered, -1..1.
    pub fn sane(&self) -> [f32; 3] {
        [self.shadows, self.midtones, self.highlights].map(|v| part(v, -100.0, 100.0))
    }
}

/// The photo's colours brought closer to a few that go together.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Harmony {
    /// 0..100.
    pub amount: f64,
    /// Which colours: an index in [`Harmony::SCHEMES`].
    pub scheme: f64,
    /// The main one, as an Oklab hue in degrees.
    pub hue: f64,
}

impl Default for Harmony {
    fn default() -> Self {
        Self { amount: 0.0, scheme: 0.0, hue: 50.0 }
    }
}

impl Harmony {
    /// How far each colour of a harmony is from the main one, in degrees: complementary, analogous,
    /// split complementary, triad, square. A shorter one repeats its first.
    pub const SCHEMES: [[f32; 4]; 5] =
        [[0.0, 180.0, 0.0, 180.0], [-30.0, 0.0, 30.0, 0.0], [0.0, 150.0, 210.0, 0.0], [0.0, 120.0, 240.0, 0.0], [0.0, 90.0, 180.0, 270.0]];

    /// Whether nothing was touched.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Its colours, in radians, and its amount, 0..1.
    pub fn axes(&self) -> ([f32; 4], f32) {
        let scheme = if self.scheme.is_finite() { self.scheme.round().clamp(0.0, 4.0) as usize } else { 0 };
        let hue = if self.hue.is_finite() { self.hue.rem_euclid(360.0) as f32 } else { 0.0 };
        let axes = Self::SCHEMES.get(scheme).copied().unwrap_or_default();
        (axes.map(|a| (a + hue).to_radians()), part(self.amount, 0.0, 100.0))
    }
}
