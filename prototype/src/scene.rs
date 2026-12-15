//! Synthetic scene-referred test image (linear Rec.709), standing in for a decoded RAW.
//!
//! Contains: a sky gradient with a very bright sun (values far above 1.0, to exercise
//! highlight recovery), a 6x4 grid of colour patches, a log-spaced grey ramp covering
//! about 12 stops, and fine detail to make scaling artefacts visible.

/// Linear RGBA pixels as f16 bits, row-major, ready for an `Rgba16Float` texture.
pub fn generate(width: u32, height: u32) -> Vec<u16> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    let w = width as f32;
    let h = height as f32;

    // Roughly ColorChecker-like patch colours, linear, approximate.
    const PATCHES: [[f32; 3]; 24] = [
        [0.17, 0.08, 0.05],
        [0.55, 0.29, 0.22],
        [0.11, 0.19, 0.34],
        [0.10, 0.15, 0.05],
        [0.24, 0.22, 0.45],
        [0.13, 0.52, 0.41],
        [0.68, 0.20, 0.03],
        [0.06, 0.10, 0.39],
        [0.54, 0.08, 0.12],
        [0.10, 0.04, 0.14],
        [0.33, 0.50, 0.05],
        [0.74, 0.36, 0.02],
        [0.02, 0.05, 0.29],
        [0.05, 0.30, 0.06],
        [0.44, 0.03, 0.04],
        [0.82, 0.59, 0.01],
        [0.50, 0.08, 0.30],
        [0.00, 0.23, 0.38],
        [0.88, 0.88, 0.85],
        [0.58, 0.59, 0.59],
        [0.36, 0.36, 0.36],
        [0.19, 0.19, 0.19],
        [0.09, 0.09, 0.09],
        [0.03, 0.03, 0.03],
    ];

    let sun = (0.78 * w, 0.16 * h);
    let sun_r = 0.05 * h;

    for y in 0..height {
        let fy = y as f32 / h;
        for x in 0..width {
            let fx = x as f32 / w;
            let rgb: [f32; 3] = if fy < 0.38 {
                // Sky: deep blue at top to bright haze at horizon, plus the sun.
                let t = fy / 0.38;
                let mut c = [0.05 + 0.9 * t, 0.12 + 1.0 * t, 0.45 + 0.9 * t];
                let dx = x as f32 - sun.0;
                let dy = y as f32 - sun.1;
                let d = (dx * dx + dy * dy).sqrt();
                let glow = 3.0 * (-d / (sun_r * 2.5)).exp();
                let core = if d < sun_r { 40.0 } else { 0.0 };
                for (i, k) in [1.0f32, 0.92, 0.75].iter().enumerate() {
                    c[i] += (glow + core) * k;
                }
                c
            } else if fy < 0.80 {
                // Colour patches on a dark grey card.
                let gx = ((fx - 0.05) / 0.90 * 6.0).floor();
                let gy = (((fy - 0.40) / 0.38) * 4.0).floor();
                let inside_x = (fx - 0.05) / 0.90 * 6.0 - gx;
                let inside_y = ((fy - 0.40) / 0.38) * 4.0 - gy;
                let margin = 0.08;
                if (0.0..6.0).contains(&gx)
                    && (0.0..4.0).contains(&gy)
                    && inside_x > margin
                    && inside_x < 1.0 - margin
                    && inside_y > margin
                    && inside_y < 1.0 - margin
                {
                    PATCHES[(gy as usize) * 6 + gx as usize]
                } else {
                    [0.025, 0.025, 0.025]
                }
            } else if fy < 0.90 {
                // Grey ramp: 2^-10 .. 2^2 (12 stops), log spaced left to right.
                let v = (2.0f32).powf(-10.0 + 12.0 * fx);
                [v, v, v]
            } else {
                // Fine detail: 1px checker modulated by a horizontal gradient.
                let check = ((x / 2 + y / 2) % 2) as f32;
                let v = 0.02 + 0.3 * fx * (0.6 + 0.4 * check);
                [v * 1.05, v, v * 0.95]
            };
            out.push(half::f16::from_f32(rgb[0]).to_bits());
            out.push(half::f16::from_f32(rgb[1]).to_bits());
            out.push(half::f16::from_f32(rgb[2]).to_bits());
            out.push(half::f16::from_f32(1.0).to_bits());
        }
    }
    out
}
