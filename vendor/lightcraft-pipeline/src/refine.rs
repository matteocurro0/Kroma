//! Kroma: moiré of the whole photo, sharpening without halos, dynamic range in three zones, colour
//! harmony. `finish.wgsl` of `lightcraft-gpu` does the same: keep them in step.

use lightcraft_color::perceptual::{oklab_from_2020, oklab_to_2020};
use lightcraft_raster::Plane;
use std::f32::consts::PI;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The settings above as the per-pixel stage takes them.
#[derive(Clone, Copy, Debug, Default)]
pub struct RefineParams {
    pub moire: f32,
    pub halo_guard: f32,
    /// Shadows, midtones, highlights.
    pub zones: [f32; 3],
    /// The hues of the harmony (radians) and its amount.
    pub axes: [f32; 4],
    pub harmony: f32,
}

impl RefineParams {
    pub fn new(s: &lightcraft_develop::DevelopSettings) -> Self {
        let [moire, halo_guard] = s.refine.sane();
        let (axes, harmony) = s.harmony.axes();
        Self { moire, halo_guard, zones: s.zones.sane(), axes, harmony }
    }
}

/// How much of the photo-wide Moiré a pixel takes: its colour `c` differs from the one around it,
/// `around`, by little on a pattern and by much on the edge of a coloured thing, which stays.
pub fn moire_weight(c: [f32; 3], around: [f32; 3]) -> f32 {
    let far = (0..3).map(|k| (c[k] - around[k]).abs()).fold(0.0, f32::max);
    1.0 - smooth(0.15, 0.45, far)
}

/// Sharpening's change `delta` of the log luminance at (`x`, `y`), kept by `guard` within what the
/// neighbours already reach: an edge gets steeper, with no lighter or darker line along it.
pub fn guard_halo(l: &Plane, x: usize, y: usize, delta: f32, guard: f32) -> f32 {
    let (x1, y1) = ((x + 1).min(l.width - 1), (y + 1).min(l.height - 1));
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for v in y.saturating_sub(1)..=y1 {
        for u in x.saturating_sub(1)..=x1 {
            let n = l.data[v * l.width + u];
            lo = lo.min(n);
            hi = hi.max(n);
        }
    }
    let here = l.data[y * l.width + x];
    let kept = (here + delta).clamp(lo, hi) - here;
    delta + (kept - delta) * guard
}

/// The change of log luminance the three zones ask for, where the light around the pixel is
/// `around` (stops from grey) and the pixel is `detail` stops from it.
pub fn zones_delta(zones: [f32; 3], around: f32, detail: f32) -> f32 {
    let low = 1.0 - smooth(-5.0, -0.5, around);
    let high = smooth(-0.5, 3.5, around);
    let mid = 1.0 - low - high;
    let detail = 0.7 * detail.clamp(-2.5, 2.5);
    zones[0] * low * (0.9 + detail) + zones[1] * mid * (0.25 * (around + 0.5) + detail) + zones[2] * high * (detail - 0.9)
}

/// `d` (display linear, Rec.2020) with its hue drawn to the nearest of `axes` by `amount`, and a
/// little of the colours that are far from all of them taken away.
pub fn harmonize(d: [f32; 3], axes: &[f32; 4], amount: f32) -> [f32; 3] {
    let lab = oklab_from_2020(d);
    let c = lab[1].hypot(lab[2]);
    if c < 1e-5 {
        return d;
    }
    let h = lab[2].atan2(lab[1]);
    let (mut sum, mut turn, mut near) = (0.0, 0.0, 0.0);
    for a in axes {
        let far = a - h;
        let far = far - 2.0 * PI * (far / (2.0 * PI) + 0.5).floor();
        // How close it is, 1 to 0; at 0 it draws nothing, so there is no jump on the far side.
        let close = 0.5 + 0.5 * far.cos();
        let w = (12.0 * (close - 1.0)).exp();
        sum += w;
        turn += w * close * far;
        near += w * close;
    }
    let h = h + 0.85 * amount * turn / sum;
    let c = c * (1.0 - 0.5 * amount * (1.0 - near / sum));
    oklab_to_2020([lab[0], c * h.cos(), c * h.sin()])
}
