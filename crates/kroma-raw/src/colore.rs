//! Camera colour: from the camera's own RGB to linear Rec.709 / sRGB primaries (D65).
//!
//! The camera matrix (DNG `ColorMatrix`, XYZ → camera) comes from the file when it has one
//! (DNG), else from the table of camera matrices ([`trova`]). The conversion follows the
//! usual DNG-reader approach: `camera ← Rec.709` is the camera matrix times the standard
//! `XYZ ← Rec.709` matrix, each row normalised to sum to one, so that a white-balanced
//! neutral (1, 1, 1) in camera space stays (1, 1, 1); its inverse takes white-balanced camera
//! RGB to linear Rec.709.

use crate::matrici_tabella::{ALIASES, CAMERAS};

/// A 3×3 matrix, row-major.
pub type Mat3 = [[f64; 3]; 3];

/// A table row: one camera's matrices under two illuminants (Exif LightSource codes).
pub(crate) struct Camera {
    pub make: &'static str,
    pub model: &'static str,
    pub illuminant: [u16; 2],
    pub color_matrix: [Mat3; 2],
    // Kept with the data; the forward matrices are for a later, fuller DNG colour model.
    #[allow(dead_code)]
    pub forward_matrix: [Mat3; 2],
}

/// Builds a matrix (the table's constructor).
pub(crate) const fn m(rows: [[f64; 3]; 3]) -> Mat3 {
    rows
}

/// Cameras sharing a sensor with a row of the table (from LightCraft's spectral.rs).
const STESSO_SENSORE: &[(&str, &str, &str)] = &[
    ("Fujifilm", "X-T30", "X-T3"),
    ("Fujifilm", "X-T30 II", "X-T3"),
    ("Fujifilm", "X-Pro3", "X-T3"),
    ("Fujifilm", "X100V", "X-T3"),
    ("Fujifilm", "X-S10", "X-T4"),
    ("Fujifilm", "X-E4", "X-T3"),
    ("Fujifilm", "X-S20", "X-T4"),
    ("Fujifilm", "X-M5", "X-T3"),
    ("Fujifilm", "GFX100S II", "GFX 100"),
];

/// XYZ (D65) ← linear Rec.709 / sRGB.
const XYZ_DA_709: Mat3 = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175_0],
    [0.019_333_9, 0.119_192_0, 0.950_304_1],
];

/// Model name compared without case, the brand, a leading "EOS" or a trailing "DIGITAL"
/// (Exif "Canon EOS 400D DIGITAL" is the table's "EOS 400D").
fn chiave(marca: &str, modello: &str) -> String {
    let mut parole: Vec<String> = modello.split_whitespace().map(str::to_uppercase).collect();
    if parole.first().is_some_and(|w| *w == marca) {
        parole.remove(0);
    }
    if parole.first().is_some_and(|w| w == "EOS") {
        parole.remove(0);
    }
    if parole.len() > 1 && parole.last().is_some_and(|w| w == "DIGITAL") {
        parole.pop();
    }
    parole.join(" ")
}

/// First word of a make, upper case ("NIKON CORPORATION" → "NIKON").
fn marca(make: &str) -> String {
    make.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_uppercase()
}

/// The table's camera for a file's Exif make and model, directly or through an alias.
pub(crate) fn trova(make: Option<&str>, modello: &str) -> Option<&'static Camera> {
    let make = make.map(marca).filter(|b| !b.is_empty());
    let uguale = |riga_make: &str, riga_modello: &str| {
        let m = marca(riga_make);
        let voluto = chiave(&m, modello);
        make.as_ref().is_none_or(|x| *x == m)
            && !voluto.is_empty()
            && chiave(&m, riga_modello) == voluto
    };
    match ALIASES
        .iter()
        .chain(STESSO_SENSORE)
        .find(|(m, alias, _)| uguale(m, alias))
    {
        Some((m, _, target)) => CAMERAS
            .iter()
            .find(|c| marca(c.make) == marca(m) && c.model == *target),
        None => CAMERAS.iter().find(|c| uguale(c.make, c.model)),
    }
}

/// The D65 matrix of a table row (the illuminant closest to daylight).
pub(crate) fn matrice_d65(c: &Camera) -> Mat3 {
    let i = c.illuminant.iter().position(|&l| l == 21).unwrap_or(1);
    c.color_matrix[i.min(1)]
}

pub(crate) fn moltiplica(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut r = [[0.0; 3]; 3];
    for (i, riga) in r.iter_mut().enumerate() {
        for (j, v) in riga.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

pub(crate) fn applica(a: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i][0] * v[0] + a[i][1] * v[1] + a[i][2] * v[2])
}

pub(crate) fn inversa(a: &Mat3) -> Option<Mat3> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let c =
        |r1: usize, c1: usize, r2: usize, c2: usize| a[r1][c1] * a[r2][c2] - a[r1][c2] * a[r2][c1];
    Some([
        [
            c(1, 1, 2, 2) / det,
            -c(0, 1, 2, 2) / det,
            c(0, 1, 1, 2) / det,
        ],
        [
            -c(1, 0, 2, 2) / det,
            c(0, 0, 2, 2) / det,
            -c(0, 0, 1, 2) / det,
        ],
        [
            c(1, 0, 2, 1) / det,
            -c(0, 0, 2, 1) / det,
            c(0, 0, 1, 1) / det,
        ],
    ])
}

/// Linear Rec.709 ← white-balanced camera RGB, from an XYZ → camera matrix.
pub(crate) fn camera_a_709(xyz_a_camera: &Mat3) -> Option<Mat3> {
    let mut camera_da_709 = moltiplica(xyz_a_camera, &XYZ_DA_709);
    for riga in &mut camera_da_709 {
        let somma: f64 = riga.iter().sum();
        if somma.abs() < 1e-9 {
            return None;
        }
        for v in riga.iter_mut() {
            *v /= somma;
        }
    }
    inversa(&camera_da_709)
}

/// White-balance multipliers (green = 1) that make D65 neutral, from an XYZ → camera matrix.
pub(crate) fn moltiplicatori_d65(xyz_a_camera: &Mat3) -> [f64; 3] {
    let neutro = applica(xyz_a_camera, [0.950_47, 1.0, 1.088_83]);
    let g = neutro[1];
    neutro.map(|v| if v > 1e-9 { g / v } else { 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_names_find_the_200d_and_its_aliases() {
        let a = trova(Some("Canon"), "Canon EOS 200D").expect("200D");
        assert_eq!(a.model, "EOS 200D");
        assert_eq!(
            trova(Some("Canon"), "Canon EOS Rebel SL2").map(|c| c.model),
            Some("EOS 200D")
        );
        assert_eq!(
            trova(Some("Canon"), "Canon EOS Kiss X9").map(|c| c.model),
            Some("EOS 200D")
        );
        assert!(trova(Some("Canon"), "Canon EOS 9999X").is_none());
    }

    #[test]
    fn neutral_stays_neutral() {
        let c = trova(Some("Canon"), "Canon EOS 200D").expect("200D");
        let m = camera_a_709(&matrice_d65(c)).expect("invertible");
        let w = applica(&m, [1.0, 1.0, 1.0]);
        for v in w {
            assert!((v - 1.0).abs() < 1e-6, "neutral became {w:?}");
        }
    }

    #[test]
    fn inverse_is_an_inverse() {
        let i = moltiplica(&XYZ_DA_709, &inversa(&XYZ_DA_709).expect("inv"));
        for (r, riga) in i.iter().enumerate() {
            for (c, v) in riga.iter().enumerate() {
                assert!((v - f64::from(u8::from(r == c))).abs() < 1e-9);
            }
        }
    }
}
