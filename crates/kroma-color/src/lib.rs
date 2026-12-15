//! Colour science for Kroma: RGB working and output spaces, conversion matrices and
//! transfer functions.
//!
//! The pipeline works in scene-referred, linear Rec.2020 (as LightCraft does): wide enough
//! for every camera's useful gamut and every output space Kroma exports to.
//! Output spaces convert from it at the very end.
//!
//! Everything here is plain `f32` maths with no allocation, so the same functions can be
//! mirrored 1:1 in WGSL and checked against each other.

/// A 3×3 matrix, row-major: `out = M · in`.
pub type Mat3 = [[f32; 3]; 3];

/// Multiplies a matrix by an RGB/XYZ triple.
#[must_use]
pub fn mul(m: &Mat3, v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Multiplies two matrices: `a · b`.
#[must_use]
pub fn mat_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

/// An RGB colour space defined by its linear-RGB → CIE XYZ (D65) matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RgbSpace {
    /// ITU-R BT.709 / sRGB primaries. Default for web export.
    Rec709,
    /// ITU-R BT.2020 primaries. Kroma's internal working space.
    Rec2020,
    /// Display P3 (P3 primaries, D65 white).
    DisplayP3,
    /// Adobe RGB (1998).
    AdobeRgb,
}

impl RgbSpace {
    /// Linear RGB → XYZ (D65) matrix, from the published primaries (4-digit precision
    /// in the standards; these are the commonly derived full-precision values).
    #[must_use]
    pub const fn to_xyz(self) -> Mat3 {
        match self {
            Self::Rec709 => [
                [0.412_390_8, 0.357_584_33, 0.180_480_8],
                [0.212_639, 0.715_168_65, 0.072_192_32],
                [0.019_330_818, 0.119_194_78, 0.950_532_14],
            ],
            Self::Rec2020 => [
                [0.636_958_05, 0.144_616_9, 0.168_880_98],
                [0.262_700_2, 0.677_998_07, 0.059_301_72],
                [0.0, 0.028_072_694, 1.060_985_1],
            ],
            Self::DisplayP3 => [
                [0.486_570_95, 0.265_667_7, 0.198_217_29],
                [0.228_974_56, 0.691_738_5, 0.079_286_91],
                [0.0, 0.045_113_38, 1.043_944_4],
            ],
            Self::AdobeRgb => [
                [0.576_669_04, 0.185_558_24, 0.188_228_65],
                [0.297_344_97, 0.627_363_57, 0.075_291_43],
                [0.027_031_36, 0.070_688_85, 0.991_337_54],
            ],
        }
    }

    /// The Y row of [`Self::to_xyz`]: the weights that give relative luminance.
    #[must_use]
    pub const fn luminance_weights(self) -> [f32; 3] {
        self.to_xyz()[1]
    }
}

/// Inverts a 3×3 matrix. Returns `None` if it is singular.
#[must_use]
pub fn invert(m: &Mat3) -> Option<Mat3> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let co = [e * i - f * h, -(d * i - f * g), d * h - e * g];
    let det = a * co[0] + b * co[1] + c * co[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    Some([
        [co[0] * inv, -(b * i - c * h) * inv, (b * f - c * e) * inv],
        [co[1] * inv, (a * i - c * g) * inv, -(a * f - c * d) * inv],
        [co[2] * inv, -(a * h - b * g) * inv, (a * e - b * d) * inv],
    ])
}

/// Matrix converting linear RGB in `from` to linear RGB in `to` (both D65, no adaptation).
#[must_use]
pub fn conversion(from: RgbSpace, to: RgbSpace) -> Mat3 {
    let xyz_to = invert(&to.to_xyz()).expect("standard RGB spaces are invertible");
    mat_mul(&xyz_to, &from.to_xyz())
}

/// Transfer functions (encoding linear light for storage or display).
pub mod transfer {
    /// sRGB / Display P3 encoding (IEC 61966-2-1), linear → encoded.
    #[must_use]
    pub fn srgb_encode(x: f32) -> f32 {
        if x <= 0.003_130_8 {
            x * 12.92
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        }
    }

    /// sRGB / Display P3 decoding, encoded → linear.
    #[must_use]
    pub fn srgb_decode(x: f32) -> f32 {
        if x <= 0.040_45 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }

    /// Adobe RGB (1998) encoding: pure gamma 563/256 ≈ 2.199.
    #[must_use]
    pub fn adobe_rgb_encode(x: f32) -> f32 {
        x.max(0.0).powf(256.0 / 563.0)
    }

    /// Adobe RGB (1998) decoding.
    #[must_use]
    pub fn adobe_rgb_decode(x: f32) -> f32 {
        x.max(0.0).powf(563.0 / 256.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < eps)
    }

    #[test]
    fn white_maps_to_d65_in_every_space() {
        // D65 white in XYZ, Y = 1.
        let d65 = [0.950_47, 1.0, 1.088_83];
        for s in [
            RgbSpace::Rec709,
            RgbSpace::Rec2020,
            RgbSpace::DisplayP3,
            RgbSpace::AdobeRgb,
        ] {
            assert!(close(mul(&s.to_xyz(), [1.0, 1.0, 1.0]), d65, 2e-3), "{s:?}");
        }
    }

    #[test]
    fn luminance_weights_sum_to_one() {
        for s in [
            RgbSpace::Rec709,
            RgbSpace::Rec2020,
            RgbSpace::DisplayP3,
            RgbSpace::AdobeRgb,
        ] {
            let sum: f32 = s.luminance_weights().iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "{s:?}: {sum}");
        }
    }

    #[test]
    fn conversion_round_trips() {
        let m = conversion(RgbSpace::Rec709, RgbSpace::Rec2020);
        let back = conversion(RgbSpace::Rec2020, RgbSpace::Rec709);
        let c = [0.8, 0.2, 0.05];
        assert!(close(mul(&back, mul(&m, c)), c, 1e-5));
    }

    #[test]
    fn neutral_stays_neutral_across_spaces() {
        let m = conversion(RgbSpace::Rec2020, RgbSpace::DisplayP3);
        assert!(close(mul(&m, [0.18, 0.18, 0.18]), [0.18, 0.18, 0.18], 1e-4));
    }

    #[test]
    fn srgb_transfer_round_trips_and_is_continuous() {
        for i in 0..=1000 {
            let x = i as f32 / 1000.0;
            let y = transfer::srgb_decode(transfer::srgb_encode(x));
            assert!((x - y).abs() < 1e-5, "{x} -> {y}");
        }
        let lo = 0.003_130_8 * 12.92;
        let hi = 1.055 * 0.003_130_8_f32.powf(1.0 / 2.4) - 0.055;
        assert!((lo - hi).abs() < 1e-5);
    }
}
