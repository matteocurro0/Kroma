//! Kroma: light in the air of the photo. See `KROMA.md`.

use serde::{Deserialize, Serialize};

/// Light added to the scene, in linear light, as a filter on the lens or the air would.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Atmosphere {
    /// How much of the light spreads around where it is, 0..100.
    pub glow: f64,
    /// How far it spreads, 0..100.
    pub glow_size: f64,
    /// The warm, low light of the first and last hour, 0..100.
    pub golden: f64,
    /// Rays from the sun, 0..100.
    pub rays: f64,
    /// How far they reach, 0..100.
    pub rays_length: f64,
    /// Where the sun is, normalized on the uncropped, upright photo; it can be outside it.
    pub sun_x: f64,
    pub sun_y: f64,
    /// Stars on the lights, as a closed diaphragm draws them, 0..100.
    pub stars: f64,
    /// How long their points are, 0..100.
    pub stars_size: f64,
    /// How many points, an even number, 4..18.
    pub stars_points: f64,
    /// How they are turned, degrees, 0..90.
    pub stars_turn: f64,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self { glow: 0.0, glow_size: 50.0, golden: 0.0, rays: 0.0, rays_length: 50.0, sun_x: 0.5, sun_y: 0.15, stars: 0.0, stars_size: 50.0, stars_points: 8.0, stars_turn: 15.0 }
    }
}

impl Atmosphere {
    /// Whether nothing was touched.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether it changes the photo.
    pub fn renders(&self) -> bool {
        self.glow > 0.0 || self.golden > 0.0 || self.rays > 0.0 || self.stars > 0.0
    }

    /// Its values as they are rendered: within their limits, numbers only.
    pub fn sane(&self) -> [f32; 11] {
        let q = |v: f64, d: f64, a: f64, b: f64| if v.is_finite() { v.clamp(a, b) as f32 } else { d as f32 };
        [
            q(self.glow, 0.0, 0.0, 100.0) / 100.0,
            q(self.glow_size, 50.0, 0.0, 100.0) / 100.0,
            q(self.golden, 0.0, 0.0, 100.0) / 100.0,
            q(self.rays, 0.0, 0.0, 100.0) / 100.0,
            q(self.rays_length, 50.0, 0.0, 100.0) / 100.0,
            q(self.sun_x, 0.5, -1.0, 2.0),
            q(self.sun_y, 0.15, -1.0, 2.0),
            q(self.stars, 0.0, 0.0, 100.0) / 100.0,
            q(self.stars_size, 50.0, 0.0, 100.0) / 100.0,
            (q(self.stars_points, 8.0, 4.0, 18.0) / 2.0).round(),
            q(self.stars_turn, 15.0, 0.0, 90.0).to_radians(),
        ]
    }
}
